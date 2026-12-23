// SPDX-License-Identifier: MPL-2.0
//! Stand-ins for tests: threads, agents and folders set up without a process.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{mpsc, oneshot};

use super::{Entry, Session, random_hex};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::{
    Answer, ApprovalSpec, Probe, QuestionReply, QuestionSpec, SessionCmd, Step, TurnEnd,
};
use crate::host::store::now_ms;

/// A thread's info with only its agent set (tests).
pub(crate) fn test_info(agent: AgentId) -> ThreadInfo {
    ThreadInfo {
        id: "0".repeat(32),
        agent,
        folder_id: "f000000000001".into(),
        folder_label: "work".into(),
        title: "t".into(),
        state: State::Done,
        mode: Mode::Ask,
        origin: Origin::launcher(),
        created_ms: 0,
        updated_ms: 0,
        last_seq: 0,
        pending: 0,
        summary: None,
        error: None,
        native_id: None,
        step: None,
        plan: None,
        state_since_ms: 0,
        subdir: None,
        continued: false,
        model: None,
        effort: None,
        answered_model: None,
        queued: Vec::new(),
        queue_held: false,
        context: None,
        mcp: None,
        asking: 0,
        pinned: false,
        archived: false,
        unread: false,
        snoozed_until_ms: None,
        turns: 0,
        forked_from: None,
        found: false,
        readonly: None,
        undo: None,
        branch: None,
        worktree: None,
        changed: None,
        wrote: None,
        ports: Vec::new(),
        runs: Vec::new(),
    }
}

/// A stored thread's entry (tests).
pub(crate) fn test_entry(info: ThreadInfo) -> Entry {
    let next_seq = info.last_seq + 1;
    Entry::new(info, next_seq, None)
}

impl Host {
    /// A running thread with a session whose commands land in the receiver.
    pub(crate) fn test_thread(&self, agent: AgentId) -> (String, u64, mpsc::UnboundedReceiver<SessionCmd>) {
        let mut reg = self.lock_reg();
        let id = random_hex(16);
        let generation = reg.next_generation;
        reg.next_generation += 1;
        let now = now_ms();
        let info = ThreadInfo {
            id: id.clone(),
            agent,
            folder_id: "f000000000001".into(),
            folder_label: "work".into(),
            title: "t".into(),
            state: State::Working,
            mode: Mode::Ask,
            origin: Origin::launcher(),
            created_ms: now,
            updated_ms: now,
            last_seq: 0,
            pending: 0,
            summary: None,
            error: None,
            native_id: None,
            step: None,
            plan: None,
            state_since_ms: 0,
            subdir: None,
            continued: false,
            model: None,
            effort: None,
            answered_model: None,
            queued: Vec::new(),
            queue_held: false,
            context: None,
            mcp: None,
            asking: 0,
            pinned: false,
            archived: false,
            unread: false,
            snoozed_until_ms: None,
            turns: 0,
            forked_from: None,
            found: false,
            readonly: None,
            undo: None,
            branch: None,
            worktree: None,
            changed: None,
            wrote: None,
            ports: Vec::new(),
            runs: Vec::new(),
        };
        let (tx, rx) = mpsc::unbounded_channel();
        let mut entry = Entry::new(info, 1, Some(PathBuf::from("/tmp")));
        entry.advance_turn();
        entry.session = Some(Session { generation, cmds: tx, bridge_token: None });
        // Its row first: its items belong to it.
        self.store.save_thread(&entry.info, entry.cols());
        reg.threads.insert(id.clone(), entry);
        (id, generation, rx)
    }

    pub(crate) fn test_ask(
        self: &Arc<Self>,
        thread_id: &str,
        generation: u64,
        spec: ApprovalSpec,
    ) -> oneshot::Receiver<Answer> {
        let (tx, rx) = oneshot::channel();
        let mut reg = self.lock_reg();
        self.request_approval(&mut reg, thread_id, generation, spec, tx, None);
        rx
    }

    pub(crate) fn test_pending(&self, thread_id: &str) -> Vec<Approval> {
        self.lock_reg().pending_list(thread_id)
    }

    pub(crate) fn test_finish(self: &Arc<Self>, thread_id: &str, end: TurnEnd) {
        let mut reg = self.lock_reg();
        self.finish_turn(&mut reg, thread_id, end);
    }

    pub(crate) fn test_state(&self, thread_id: &str) -> ThreadInfo {
        self.lock_reg().threads[thread_id].info.clone()
    }

    /// As if the thread's agent reported `step`.
    pub(crate) fn test_step(self: &Arc<Self>, thread_id: &str, step: Step) {
        let mut reg = self.lock_reg();
        self.apply_step(&mut reg, thread_id, step);
    }

    /// Lists `path` as the folder test threads are in.
    pub(crate) fn test_folder(&self, path: &Path) {
        let mut reg = self.lock_reg();
        reg.folders.push(Folder {
            id: "f000000000001".into(),
            label: "work".into(),
            path: path.to_string_lossy().into_owned(),
            exists: true,
            added_ms: 0,
            used_ms: 0,
            repo: false,
            mcp: true,
            mcp_seen: Vec::new(),
            checkpoints: true,
            follow_remote: false,
            scripts: Vec::new(),
            phone_scripts: false,
            last_modes: Vec::new(),
        });
    }

    /// Probes that report these agents (for the next minute).
    pub(crate) async fn test_agents(&self, claude: AgentInfo, codex: AgentInfo) {
        let mut cache = self.probes.lock().await;
        let probe = |mut info: AgentInfo| {
            if info.modes.is_empty() {
                info.modes = crate::host::catalog::modes(&info);
            }
            Probe { info, bin: Some(PathBuf::from("/bin/false")), commands: Vec::new() }
        };
        cache.claude = Some(probe(claude));
        cache.codex = Some(probe(codex));
        cache.at = Some(Instant::now());
    }

    /// Runs `f` on the thread's entry.
    pub(crate) fn test_entry<R>(&self, thread_id: &str, f: impl FnOnce(&mut Entry) -> R) -> R {
        f(self.lock_reg().threads.get_mut(thread_id).expect("a thread"))
    }

    /// As if the thread's agent asked `spec`.
    pub(crate) fn test_question(
        self: &Arc<Self>,
        thread_id: &str,
        generation: u64,
        spec: QuestionSpec,
    ) -> oneshot::Receiver<QuestionReply> {
        let (tx, rx) = oneshot::channel();
        let mut reg = self.lock_reg();
        self.request_question(&mut reg, thread_id, generation, spec, tx, None);
        rx
    }

    /// Every item of the thread, as a client with `items2` reads it.
    pub(crate) async fn test_items(&self, thread_id: &str) -> Vec<Item> {
        let read = ThreadReadParams {
            thread_id: thread_id.to_owned(),
            limit: Some(MAX_READ_LIMIT),
            ..Default::default()
        };
        self.thread_read(read, crate::host::Caps { items2: true, items3: true }).await.unwrap().items
    }
}
