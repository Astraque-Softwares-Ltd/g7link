// SPDX-License-Identifier: MPL-2.0
//! The thread list, one thread's items, and deleting threads.

use std::collections::BTreeMap;

use super::{Registry, err, notify};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::SessionCmd;
use crate::host::notify::Note;

impl Host {
    // ---- Threads ----

    pub fn threads_list(&self, params: ThreadsListParams) -> Vec<ThreadInfo> {
        let limit = params.limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT) as usize;
        let show = params.show.unwrap_or_default();
        let reg = self.lock_reg();
        let mut threads: Vec<ThreadInfo> = reg
            .threads
            .values()
            .filter(|e| match show {
                ThreadShow::Main => !e.info.archived && e.info.snoozed_until_ms.is_none(),
                ThreadShow::Archived => e.info.archived,
                ThreadShow::Snoozed => !e.info.archived && e.info.snoozed_until_ms.is_some(),
            })
            .filter(|e| params.before_ms.is_none_or(|before| e.info.updated_ms < before))
            .map(|e| e.info.clone())
            .collect();
        let rank = |info: &ThreadInfo| match show {
            ThreadShow::Main => crate::host::marks::main_rank(info),
            ThreadShow::Archived | ThreadShow::Snoozed => 0,
        };
        // Later pages of the main list (`before_ms`) hold the rest only:
        // what needs you, works or is pinned is all on the first.
        if params.before_ms.is_some() && show == ThreadShow::Main {
            threads.retain(|info| rank(info) == 3);
        }
        threads.sort_by(|a, b| {
            rank(a).cmp(&rank(b)).then(b.updated_ms.cmp(&a.updated_ms)).then_with(|| b.id.cmp(&a.id))
        });
        threads.truncate(limit);
        threads
    }

    /// `thread.read`, in the form a client with `caps` understands
    /// ([`Item::for_caps`], [`ThreadInfo::for_client`]).
    pub async fn thread_read(
        &self,
        p: ThreadReadParams,
        caps: crate::host::Caps,
    ) -> Result<ThreadReadResult, RpcError> {
        if !is_valid_id(&p.thread_id) {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        }
        let limit = p.limit.unwrap_or(DEFAULT_READ_LIMIT).clamp(1, MAX_READ_LIMIT) as usize;
        let (info, live, pending) = {
            let reg = self.lock_reg();
            let Some(entry) = reg.threads.get(&p.thread_id) else {
                return Err(err(ErrorCode::NotFound, "No such thread."));
            };
            let live: Vec<Item> = entry.turn.streams.values().map(|s| s.item.clone()).collect();
            (entry.info.for_client(caps.items3), live, reg.pending_list(&p.thread_id))
        };
        // One more than asked, to tell whether there is more; items rewound
        // away are never read.
        let fetch = u32::try_from(limit + 1).unwrap_or(u32::MAX);
        let (thread, after, before) = (p.thread_id.clone(), p.after_seq, p.before_seq);
        let stored = self
            .store
            .db(move |db| match after {
                Some(after) => {
                    let page = db.read_items_after(&thread, after, fetch)?;
                    let earlier = db.read_items(&thread, Some(after.saturating_add(1)), 1)?;
                    Ok((page, !earlier.is_empty()))
                }
                None => Ok((db.read_items(&thread, before, fetch)?, false)),
            })
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't read the thread."))?;
        let (stored, earlier) = stored;
        let mut items: BTreeMap<u64, Item> = stored.into_iter().map(|i| (i.seq, i)).collect();
        // The window `stored` covers: live items outside it belong to another page.
        let low = match after {
            Some(after) => after.saturating_add(1),
            None if items.len() > limit => items.keys().next().copied().unwrap_or(0),
            None => 0,
        };
        for item in live {
            if item.seq >= low && before.is_none_or(|b| item.seq < b) {
                items.insert(item.seq, item);
            }
        }
        let items: BTreeMap<u64, Item> = items
            .into_iter()
            .filter_map(|(seq, item)| Some((seq, item.for_caps(caps.items2, caps.items3)?)))
            .collect();
        let selected: Vec<Item> = match after {
            Some(_) => items.values().take(limit).cloned().collect(),
            None => {
                let mut v: Vec<Item> = items.values().rev().take(limit).cloned().collect();
                v.reverse();
                v
            }
        };
        let questions = self.questions_of(&p.thread_id);
        let base = serde_json::to_vec(&ThreadReadResult {
            thread: info.clone(),
            items: Vec::new(),
            more_before: false,
            pending: pending.clone(),
            questions: questions.clone(),
        })
        .map(|v| v.len())
        .unwrap_or(0);
        let mut budget = MAX_READ_RESULT.saturating_sub(base + 16);
        let mut kept: Vec<Item> = Vec::new();
        for item in selected.into_iter().rev() {
            let size = serde_json::to_vec(&item).map(|v| v.len() + 1).unwrap_or(0);
            if size > budget {
                break;
            }
            budget -= size;
            kept.push(item);
        }
        kept.reverse();
        let first = kept.first().map(|i| i.seq);
        let more_before = earlier
            || match first {
                Some(first) => items.range(..first).next().is_some(),
                None => !items.is_empty() && after.is_none(),
            };
        Ok(ThreadReadResult { thread: info, items: kept, more_before, pending, questions })
    }

    pub(super) fn remove_thread(&self, reg: &mut Registry, thread_id: &str) {
        let place = self.place_any(reg, thread_id);
        if let Some(entry) = reg.threads.remove(thread_id) {
            if let Some(session) = entry.session {
                let _ = session.cmds.send(SessionCmd::Close);
                if let Some(token) = session.bridge_token {
                    reg.bridges.remove(&token);
                }
            }
            // Its restore points go once its row is gone for good (§U5.6).
            let store = self.store.clone();
            let thread = thread_id.to_owned();
            tokio::spawn(async move {
                let owned = thread.clone();
                let gone = store.db(move |db| db.delete_thread(&owned).and_then(|()| db.flush())).await;
                if gone.is_ok()
                    && let (Some(place), Some(prefix)) = (place, crate::host::git::thread_refs(&thread))
                {
                    let _ = crate::host::git::delete_refs(&place, &prefix).await;
                }
            });
            self.awake.working(thread_id, false);
            // Its script runs stop with it.
            self.scripts.stop_thread(thread_id);
            if let Some(images) = self.images.clone() {
                let thread = thread_id.to_owned();
                tokio::spawn(async move { images.remove_thread(&thread).await });
            }
            self.phone_thread_gone(thread_id);
            self.hub.broadcast(&Event::ThreadRemoved(ThreadRemovedEvent { thread_id: thread_id.to_owned() }));
            notify(self, Note::Removed { thread_id: thread_id.to_owned() });
            if self.source.forget_thread(thread_id) {
                self.source.save_later();
            }
        }
    }

    pub fn thread_delete(&self, thread_id: &str) -> Result<(), RpcError> {
        let mut reg = self.lock_reg();
        let Some(entry) = reg.threads.get(thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        if entry.info.state.is_running() {
            return Err(err(ErrorCode::Busy, "Stop the thread first."));
        }
        self.remove_thread(&mut reg, thread_id);
        Ok(())
    }

    pub fn thread_terminal_command(&self, thread_id: &str) -> Result<TerminalCommandResult, RpcError> {
        let reg = self.lock_reg();
        let Some(entry) = reg.threads.get(thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        let Some(native) = entry.info.native_id.clone() else {
            return Err(err(ErrorCode::Unavailable, "The agent hasn't started this thread yet."));
        };
        let worktree = entry.info.worktree.is_some();
        let cwd = reg
            .work_dir(entry)
            .or_else(|| entry.cwd.clone().filter(|_| !worktree))
            .map(|c| c.to_string_lossy().into_owned())
            .ok_or_else(|| err(ErrorCode::Unavailable, "The folder was removed."))?;
        let argv = match entry.info.agent {
            AgentId::Claude => vec!["claude".to_owned(), "--resume".to_owned(), native],
            AgentId::Codex => vec!["codex".to_owned(), "resume".to_owned(), native],
        };
        Ok(TerminalCommandResult { argv, cwd })
    }
}
