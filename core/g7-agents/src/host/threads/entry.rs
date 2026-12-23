// SPDX-License-Identifier: MPL-2.0
//! A thread's entry in the registry: its state, its turn, and the items made for it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use super::{Entry, Kept, Turn};
use crate::api::*;
use crate::host::agents::{SessionCmd, ToolSpec};
use crate::host::db::ThreadCols;
use crate::host::store::now_ms;

impl Entry {
    pub(super) fn new(info: ThreadInfo, next_seq: u64, cwd: Option<PathBuf>) -> Self {
        Self {
            step_announced: info.step.clone(),
            marks: crate::host::marks::Marks::of(&info),
            pending_fork: None,
            kept: Kept::default(),
            row: None,
            captures: Arc::new(tokio::sync::Mutex::new(())),
            worktree_dir: None,
            asked: None,
            info,
            next_seq: next_seq.max(1),
            cwd,
            session: None,
            turn: Turn::default(),
            turn_no: 0,
            users_before: 0,
            follow_up: None,
            allow_edits: false,
            allow_commands: HashSet::new(),
            process_ended_ms: 0,
            step_sent: None,
            step_timer: false,
            steering: Vec::new(),
            plan: None,
            mcp_on: true,
        }
    }

    /// When this thread's last agent process exited (Unix ms).
    pub(crate) fn process_ended_ms(&self) -> u64 {
        self.process_ended_ms
    }

    /// What the store keeps beside `info`.
    pub(crate) fn cols(&self) -> ThreadCols {
        ThreadCols {
            next_seq: self.next_seq,
            next_turn: self.turn_no.max(self.users_before).saturating_add(1),
            cwd: self.kept.cwd.clone(),
            archived_ms: self.info.archived.then(|| self.kept.archived_ms.unwrap_or(self.info.updated_ms)),
            read_seq: self.marks.read_seq,
            unread_mark: self.marks.unread_mark,
            found_id: self.kept.found_id.clone(),
            pending_fork: self.pending_fork.clone(),
        }
    }

    /// The turn running or last run, 0 before the first.
    pub(crate) fn turn_no(&self) -> u32 {
        self.turn_no
    }

    /// The process is running (or starting).
    pub(crate) fn alive(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.cmds.is_closed())
    }

    /// Lets the idle process go: the next turn starts a new one (with
    /// `--resume` and the thread's settings as they are then).
    pub(crate) fn close_session(&mut self, bridges: &mut HashMap<String, (String, u64)>) {
        if let Some(session) = self.session.take() {
            let _ = session.cmds.send(SessionCmd::Close);
            if let Some(token) = session.bridge_token {
                bridges.remove(&token);
            }
        }
    }

    /// Changes `state`, and `state_since_ms` with it.
    pub(crate) fn set_state(&mut self, state: State) {
        if self.info.state != state {
            self.info.state = state;
            self.info.state_since_ms = now_ms();
        }
    }

    /// What the running turn is doing: the newest tool step still running.
    pub(super) fn current_step(&self) -> Option<String> {
        if !self.info.state.is_running() {
            return None;
        }
        let (seq, item) = self.turn.tools.iter().max_by_key(|(seq, _)| **seq)?;
        self.turn
            .tool_steps
            .get(seq)
            .cloned()
            .or_else(|| item.tool.as_ref().map(|t| clean_cut(&t.title, MAX_STEP).0))
    }

    pub(super) fn alloc(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.info.last_seq = seq;
        self.info.updated_ms = now_ms();
        seq
    }

    /// Starts the next turn: items made from now on carry its number.
    pub(crate) fn advance_turn(&mut self) {
        let last = if self.turn_no == 0 { self.users_before } else { self.turn_no };
        self.turn_no = last.saturating_add(1);
        self.info.turns = self.turn_no;
    }

    /// The `turn` of items made now.
    pub(super) fn item_turn(&self) -> Option<u32> {
        (self.turn_no > 0).then_some(self.turn_no)
    }

    /// A new item of this thread: the next `seq`, now, this turn.
    pub(super) fn new_item(&mut self, id: impl FnOnce(u64) -> String, kind: ItemKind) -> Item {
        let seq = self.alloc();
        Item { turn: self.item_turn(), ..Item::new(seq, id(seq), kind, now_ms()) }
    }

    /// A `user` item: a prompt, or the words a request was denied with.
    pub(super) fn user_item(&mut self, text: &str, origin: &Origin, deny_of: Option<String>) -> Item {
        Item {
            text: Some(text.to_owned()),
            origin: Some(origin.clone()),
            deny_of,
            ..self.new_item(|seq| format!("user-{seq}"), ItemKind::User)
        }
    }

    /// A message from a person: how it reached the turn, and its images.
    pub(crate) fn message_item(
        &mut self,
        text: &str,
        origin: &Origin,
        via: Option<Via>,
        images: Vec<ImageRef>,
    ) -> Item {
        Item { via, images, ..self.user_item(text, origin, None) }
    }

    /// A notice clients act on (`Item.notice`).
    pub(crate) fn marked_notice(&mut self, text: &str, kind: NoticeKind) -> Item {
        Item { notice: Some(kind), ..self.notice(text) }
    }

    pub(crate) fn notice(&mut self, text: &str) -> Item {
        Item { text: Some(text.to_owned()), ..self.new_item(|seq| format!("notice-{seq}"), ItemKind::Notice) }
    }
}

pub(super) fn notice_item(seq: u64, text: &str, turn: Option<u32>) -> Item {
    Item {
        text: Some(text.to_owned()),
        turn,
        ..Item::new(seq, format!("notice-{seq}"), ItemKind::Notice, now_ms())
    }
}

/// A running tool step for `spec`, in no turn.
pub(crate) fn tool_item(seq: u64, key: &str, spec: &ToolSpec) -> Item {
    let (detail, was_cut) = match &spec.detail {
        Some(d) => {
            let (d, was_cut) = clean_cut(d, MAX_TOOL_DETAIL);
            (Some(d), was_cut)
        }
        None => (None, false),
    };
    let path = spec.path.as_deref().map(|p| cut_left(&clean(p), MAX_TOOL_PATH)).filter(|p| !p.is_empty());
    Item {
        truncated: was_cut,
        tool: Some(Tool {
            name: clean_cut(&spec.name, MAX_TOOL_NAME).0,
            title: clean_cut(&spec.title, MAX_TOOL_TITLE).0,
            detail,
            status: ToolStatus::Running,
            output: None,
            class: Some(spec.class),
            path,
            by_rule: false,
            review: None,
        }),
        group: spec.group.as_deref().map(|g| cut(g, MAX_ITEM_ID).to_owned()),
        ..Item::new(seq, cut(key, MAX_ITEM_ID), ItemKind::Tool, now_ms())
    }
}

pub(crate) fn title_of(prompt: &str) -> String {
    let line = prompt.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    clean_cut(line, MAX_TITLE).0
}

pub(super) fn summary_of(text: &str) -> String {
    let collapsed = collapse_whitespace(&clean(text));
    cut(&collapsed, MAX_SUMMARY).to_owned()
}

pub(super) fn clean_error(error: &ThreadError) -> ThreadError {
    ThreadError {
        code: clean_cut(&error.code, MAX_ERROR_CODE).0,
        message: clean_cut(&error.message, MAX_ERROR_MESSAGE).0,
    }
}
