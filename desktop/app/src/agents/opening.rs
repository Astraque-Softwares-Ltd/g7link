// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening, reading and closing a thread or session, and what is done with
//! one: delete it, continue it, open it in a terminal.

use g7_agents::{
    api::{
        self, AgentId, ErrorCode, Origin, SessionContinueParams, SessionReadParams, SessionSource,
        ThreadInfo, ThreadReadParams,
    },
    client::Client,
};

use super::*;
use crate::{core_host, i18n::tr};

pub fn open_thread(id: String) {
    open(OpenKind::Thread, id);
}

pub fn open_session(id: String) {
    open(OpenKind::Session, id);
}

pub(super) fn open(kind: OpenKind, id: String) {
    open_at(kind, id, None);
}

/// Opens a thread or session; a search hit opens a thread at message
/// `focus`, read first when it isn't among the items shown.
pub(super) fn open_at(kind: OpenKind, id: String, focus: Option<u64>) {
    let (generation, was_session, client) = {
        let mut s = lock();
        if s.open_is(kind, &id) {
            let client = s.client.clone();
            let Some(open) = s.open.as_mut() else { return };
            if let Some(seq) = focus {
                open.focus = Some(seq);
                open.focus_n += 1;
                let missing = history_page::focus_missing(open);
                let generation = open.generation;
                drop(s);
                if let (Some(seq), Some(client)) = (missing, client) {
                    core_host::spawn(history_page::read_to(client, generation, id, seq));
                }
                changed();
            }
            return;
        }
        let generation = s.next_gen();
        let mut view = OpenView::new(generation, kind, id.clone());
        if kind == OpenKind::Thread {
            view.questions = s.questions.get(&id).cloned().unwrap_or_default();
        }
        if let Some(seq) = focus {
            view.focus = Some(seq);
            view.focus_n = 1;
        }
        // The diff, the rewind dialog and a pull request's view belong to
        // what was open.
        s.diff = None;
        s.rewind = None;
        if s.review.open {
            let (cap, seq) = (s.review.cap, s.review.seq);
            s.review = review::Review { cap, seq, ..Default::default() };
        }
        let was = s.open.replace(view);
        // A phone's photo that came for it while it was closed.
        photo::unpark(&mut s, generation);
        (generation, was.is_some_and(|o| o.kind == OpenKind::Session), s.client.clone())
    };
    reset_rows(bridge(), generation);
    changed();
    sync_viewing();
    if kind == OpenKind::Thread {
        let shown = lock().source.shown;
        source::read_status(shown);
        scripts::thread_opened();
    }
    // Without a host it's read once one is reached.
    if let Some(client) = client {
        core_host::spawn(load(client, generation, kind, id, was_session));
    }
}

/// Reads the open view's newest items (and watches a session's).
pub(super) async fn load(client: Client, generation: u64, kind: OpenKind, id: String, unwatch: bool) {
    let read = match kind {
        OpenKind::Thread => {
            if unwatch {
                let _ = client.session_watch(None).await;
            }
            if lock().control {
                core_host::spawn(read_draft(client.clone(), generation, id.clone()));
            }
            let params =
                ThreadReadParams { thread_id: id.clone(), limit: Some(READ_PAGE), ..Default::default() };
            let read = client.thread_read(params).await;
            if read.is_ok() && lock().undo {
                core_host::spawn(history_page::read_turns(client.clone(), generation, id.clone()));
            }
            read.map(|page| {
                bridge().remember(&page.thread);
                (page.items, page.more_before, page.pending, Some(page.questions))
            })
        }
        OpenKind::Preview => {
            if unwatch {
                let _ = client.session_watch(None).await;
            }
            client
                .session_preview(id.clone(), Some(api::MAX_PREVIEW_LIMIT))
                .await
                .map(|items| (items, false, Vec::new(), None))
        }
        OpenKind::Session => {
            if let Err(e) = client.session_watch(Some(id.clone())).await
                && e.code() == Some(ErrorCode::Limit)
            {
                crate::bridge::app::show_message(tr!(
                    "Agents",
                    "Too many sessions are being followed. New lines show when you open it again."
                ));
            }
            let params =
                SessionReadParams { session_id: id.clone(), before_seq: None, limit: Some(READ_PAGE) };
            let read = client.session_read(params).await;
            read.map(|page| {
                upsert_session(&mut lock().sessions, page.session);
                (page.items, page.more_before, Vec::new(), None)
            })
        }
    };
    {
        let mut s = lock();
        if s.open.as_ref().is_none_or(|o| o.generation != generation) {
            return;
        }
        // The host's list is the whole truth: questions asked before this PC
        // connected appear, and ones that ended meanwhile go.
        if let Ok((_, _, _, Some(questions))) = &read {
            if questions.is_empty() {
                s.questions.remove(&id);
            } else {
                s.questions.insert(id.clone(), questions.clone());
            }
        }
        let Some(open) = s.open.as_mut() else { return };
        open.loading = false;
        match read {
            Ok((items, more, asks, questions)) => {
                for item in &items {
                    open.apply(Entry::from_item(item));
                }
                open.more |= more;
                open.asks = asks;
                if let Some(questions) = questions {
                    open.questions = questions;
                }
                open.guard_requests(now_ms());
                let focus = history_page::focus_missing(open);
                if let Some(seq) = focus {
                    drop(s);
                    core_host::spawn(history_page::read_to(client.clone(), generation, id.clone(), seq));
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "the open thread wasn't read");
                drop(s);
                crate::bridge::app::show_message(request_error(&e, Request::Read));
            }
        }
    }
    rerender();
    changed();
}

/// Closes what the page shows: the host stops counting it as on screen.
pub fn close() {
    let (was, client, had_review) = {
        let mut s = lock();
        s.diff = None;
        s.rewind = None;
        let had_review = s.review.open;
        if had_review {
            let (cap, seq) = (s.review.cap, s.review.seq);
            s.review = review::Review { cap, seq, ..Default::default() };
        }
        (s.open.take(), s.client.clone(), had_review)
    };
    if had_review {
        changed();
    }
    let Some(was) = was else { return };
    reset_rows(bridge(), 0);
    changed();
    sync_viewing();
    let Some(client) = client else { return };
    if was.kind != OpenKind::Session || core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        // A session opened meanwhile watches itself.
        if lock().open.is_some() {
            return;
        }
        let _ = client.session_watch(None).await;
    });
}

/// Reads the 50 items before the oldest one shown.
pub fn load_earlier() {
    let (generation, kind, id, before, client) = {
        let mut s = lock();
        let client = s.client.clone();
        let Some(open) = s.open.as_mut().filter(|o| o.more && !o.loading) else { return };
        let Some(before) = open.entries.first().map(|e| e.item.seq) else { return };
        open.loading = true;
        (open.generation, open.kind, open.id.clone(), before, client)
    };
    changed();
    let Some(client) = client else { return };
    core_host::spawn(async move {
        let read = match kind {
            OpenKind::Thread => {
                let params = ThreadReadParams {
                    thread_id: id,
                    before_seq: Some(before),
                    limit: Some(READ_PAGE),
                    ..Default::default()
                };
                client.thread_read(params).await.map(|page| (page.items, page.more_before))
            }
            OpenKind::Session => {
                let params =
                    SessionReadParams { session_id: id, before_seq: Some(before), limit: Some(READ_PAGE) };
                client.session_read(params).await.map(|page| (page.items, page.more_before))
            }
            // A preview is read whole at once.
            OpenKind::Preview => Ok((Vec::new(), false)),
        };
        {
            let mut s = lock();
            let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
            open.loading = false;
            if let Ok((items, more)) = read {
                open.more = more;
                for item in &items {
                    open.apply(Entry::from_item(item));
                }
            }
        }
        rerender();
        changed();
    });
}

/// Deletes a thread (and closes it when it's open).
/// Deletes a thread (`remove_worktree`: its worktree too, when it has one
/// and nothing in it is uncommitted; else the worktree stays, in Setup).
pub fn delete_thread(id: String, remove_worktree: bool) {
    let deleted = id.clone();
    page_request(
        Request::Delete,
        move |client| async move {
            if !remove_worktree {
                return client.thread_delete(id).await.map(|()| None);
            }
            let params = api::ThreadDeleteParams { thread_id: id, remove_worktree };
            client.thread_delete_with(params).await.map(|r| r.worktree_left)
        },
        move |left: Option<String>| {
            if left.is_some() {
                crate::bridge::app::show_message(tr!(
                    "Agents",
                    "The thread was deleted. Its worktree has changes, so it stays in Setup."
                ));
            }
            let open = lock().open_is(OpenKind::Thread, &deleted);
            lock().threads.remove(&deleted);
            if open {
                close();
            }
            lists_changed();
        },
    );
}

/// Makes a session started outside G7 a thread here, and opens it.
pub fn continue_session(id: String) {
    let (source, agent, mode) = {
        let s = lock();
        let (source, agent) = s
            .sessions
            .iter()
            .find(|x| x.id == id)
            .map_or((SessionSource::Other, AgentId::Claude), |x| (x.source, x.agent));
        (source, agent, continue_mode(&s, &id))
    };
    page_request(
        Request::Continue(source, agent),
        move |client| async move {
            let params = SessionContinueParams { session_id: id, mode, origin: Origin::launcher() };
            client.session_continue(params).await
        },
        |info: ThreadInfo| {
            bridge().remember(&info);
            lists_changed();
            open_thread(info.id);
        },
    );
}

/// Adds the folder a session runs in (after the user confirmed it), then
/// continues the session.
pub fn add_folder_and_continue(path: String, session_id: String) {
    lock().user_started = true;
    core_host::spawn(async move {
        if added_folder(path).await.is_some() {
            continue_session(session_id);
        }
    });
}

/// Opens the open thread in a terminal with the agent's own resume command.
pub fn open_in_terminal() {
    let Some(id) = open_id(OpenKind::Thread) else { return };
    page_request(
        Request::Read,
        move |client| async move { client.thread_terminal_command(id).await },
        |command: api::TerminalCommandResult| terminal::open(command.argv, command.cwd),
    );
}
