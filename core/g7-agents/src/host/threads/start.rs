// SPDX-License-Identifier: MPL-2.0
//! Starting threads and their agent processes, and threads made from a session started elsewhere.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::mpsc;

use super::entry::{notice_item, title_of};
use super::{
    Continued, Entry, Prepared, Registry, Session, UNFINISHED_OUTPUT, emit_item, emit_state, err, notify,
    random_hex, thread_dir,
};
use crate::api::*;
use crate::host::agents::{self, AgentProcess, LaunchSettings, Probe, TurnEnd, UserInput, code};
use crate::host::notify::Note;
use crate::host::store::now_ms;
use crate::host::{Host, claude, codex, env, fork};

impl Host {
    pub(crate) fn unavailable(probe: &Probe) -> RpcError {
        let info = &probe.info;
        let message = if !info.installed {
            format!("{} isn't installed.", info.name)
        } else if let Some(problem) = &info.problem {
            problem.clone()
        } else {
            format!("{} isn't signed in. Run \"{}\" in a terminal.", info.name, info.login_hint)
        };
        err(ErrorCode::Unavailable, message)
    }

    /// `thread.start`. `owner`: whose pending images it may use.
    pub async fn thread_start(
        self: &Arc<Self>,
        p: ThreadStartParams,
        owner: &str,
    ) -> Result<ThreadInfo, RpcError> {
        self.thread_start_as(p, owner, None).await
    }

    /// `thread.start`, in a worktree made for it when `prepared` says so.
    pub(crate) async fn thread_start_as(
        self: &Arc<Self>,
        p: ThreadStartParams,
        owner: &str,
        prepared: Option<Prepared>,
    ) -> Result<ThreadInfo, RpcError> {
        if p.prompt.is_empty() || p.prompt.len() > MAX_PROMPT {
            return Err(err(ErrorCode::BadRequest, "The prompt must be 1 to 16384 bytes."));
        }
        if !p.origin.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        if !is_valid_folder_id(&p.folder_id) {
            return Err(err(ErrorCode::NotFound, "No such folder."));
        }
        if p.images.len() > MAX_IMAGES {
            return Err(err(ErrorCode::BadRequest, "Up to 4 images go with a message."));
        }
        if p.key.as_deref().is_some_and(|key| !is_valid_send_key(key)) {
            return Err(err(ErrorCode::BadRequest, "Bad message key."));
        }
        let probe = self.probe(false).await[p.agent as usize].clone();
        let Some(bin) = probe.bin.clone().filter(|_| probe.info.ready()) else {
            return Err(Self::unavailable(&probe));
        };
        let wanted = crate::host::dispatch::check_settings(
            &probe.info,
            None,
            p.model.as_deref(),
            p.effort.as_deref(),
            p.custom_model,
            Some(p.mode),
            None,
        )?;
        let model = wanted.model.clone().flatten();
        if !p.images.is_empty()
            && model
                .as_deref()
                .or(probe.info.default_model().map(|m| m.id.as_str()))
                .and_then(|m| probe.info.model(m))
                .is_some_and(|m| !m.images)
        {
            return Err(err(
                ErrorCode::BadRequest,
                format!("{} can't take images with this model.", p.agent.display_name()),
            ));
        }
        // The id first: the images move into the thread before it exists.
        let id = {
            let reg = self.lock_reg();
            match &prepared {
                Some(prepared) if reg.threads.contains_key(&prepared.id) => {
                    return Err(err(ErrorCode::Internal, "Try again."));
                }
                Some(prepared) => prepared.id.clone(),
                None => {
                    let mut id = random_hex(16);
                    while reg.threads.contains_key(&id) {
                        id = random_hex(16);
                    }
                    id
                }
            }
        };
        let images = self.claim_images(&p.images, owner, &id).await?;
        let blocks = self.agent_images(p.agent, &id, &images).await?;
        let mut reg = self.lock_reg();
        if let Some(message) = reg.login_blocked.get(&p.agent) {
            return Err(err(ErrorCode::Unavailable, message));
        }
        let Some(folder) = reg.folders.iter().find(|f| f.id == p.folder_id).cloned() else {
            return Err(err(ErrorCode::NotFound, "No such folder."));
        };
        let cwd = prepared.as_ref().map_or_else(|| PathBuf::from(&folder.path), |w| w.dir.clone());
        if !cwd.is_dir() {
            return Err(err(ErrorCode::Denied, "The folder is gone."));
        }
        let (total, per) = reg.running();
        if let Some(message) = self.busy_message(p.agent, total, &per) {
            return Err(err(ErrorCode::Busy, message));
        }
        if reg.threads.contains_key(&id) {
            return Err(err(ErrorCode::Internal, "Try again."));
        }
        let now = now_ms();
        let info = ThreadInfo {
            id: id.clone(),
            agent: p.agent,
            folder_id: folder.id.clone(),
            folder_label: folder.label.clone(),
            title: title_of(&p.prompt),
            state: State::Working,
            mode: p.mode,
            origin: p.origin.clone(),
            created_ms: now,
            updated_ms: now,
            last_seq: 0,
            pending: 0,
            summary: None,
            error: None,
            native_id: None,
            step: None,
            plan: None,
            state_since_ms: now,
            subdir: None,
            continued: false,
            model,
            effort: wanted.effort.flatten(),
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
            worktree: prepared.as_ref().map(|w| w.worktree.clone()),
            changed: None,
            wrote: None,
            ports: Vec::new(),
            runs: Vec::new(),
        };
        let mut entry = Entry::new(info, 1, Some(cwd));
        entry.worktree_dir = prepared.map(|w| w.dir);
        entry.advance_turn();
        let user = entry.message_item(&p.prompt, &p.origin, None, images);
        emit_state(self, &mut entry);
        emit_item(self, &id, &user);
        reg.threads.insert(id.clone(), entry);
        self.remember_mode(&mut reg, &folder.id, p.agent, p.mode);
        let input = UserInput { id: user.id.clone(), text: p.prompt.clone(), images: blocks };
        // A restore point first, then the message (§U5.3).
        let placed = self.place_for(&reg, &id);
        let pre = reg.threads.get_mut(&id).and_then(|entry| self.open_turn(entry, user.seq, Some(placed)));
        match pre {
            Some(pre) => self.deliver_after(&id, pre, input, Some(bin.clone())),
            None => self.start_session(&mut reg, &id, input, &bin),
        }
        if p.origin.kind == OriginKind::Phone {
            notify(self, Note::PhoneStarted { thread: reg.threads[&id].info.clone(), continued: false });
        }
        for old in reg.prunable() {
            self.remove_thread(&mut reg, &old);
        }
        let info =
            reg.threads.get(&id).map(|e| e.info.clone()).ok_or_else(|| err(ErrorCode::Internal, "lost"))?;
        drop(reg);
        // G7's own review message isn't the person's to recall.
        if p.purpose.is_none() {
            self.remember_prompt(&p.prompt, &p.origin);
        }
        self.draft_sent(&format!("new:{}", p.folder_id), &p.origin);
        // The folder is now the most recently used one.
        self.hub.broadcast(&Event::FoldersChanged(FoldersListResult { folders: self.folders_list() }));
        Ok(info)
    }

    /// The settings a new process of this thread starts with.
    fn launch_settings(&self, reg: &Registry, entry: &Entry) -> LaunchSettings {
        let mcp = reg.folders.iter().find(|f| f.id == entry.info.folder_id).is_none_or(|f| f.mcp);
        let defaults = self
            .probes
            .try_lock()
            .ok()
            .and_then(|cache| cache.shown.as_ref()?.iter().find(|a| a.id == entry.info.agent).cloned())
            .and_then(|a| a.default_model().map(|m| (m.id.clone(), m.default_effort.clone())));
        LaunchSettings {
            mode: entry.info.mode,
            model: entry.info.model.clone(),
            effort: entry.info.effort.clone(),
            mcp,
            default_model: defaults.as_ref().map(|d| d.0.clone()),
            default_effort: defaults.and_then(|d| d.1),
        }
    }

    /// Starts a process for the thread with `input` as the first message;
    /// resumes when the thread has a native id.
    pub(crate) fn start_session(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        input: UserInput,
        bin: &Path,
    ) {
        let generation = reg.next_generation;
        reg.next_generation += 1;
        let Some(settings) = reg.threads.get(thread_id).map(|e| self.launch_settings(reg, e)) else { return };
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let Some(cwd) = entry.cwd.clone() else { return };
        entry.mcp_on = settings.mcp;
        let (tx, rx) = mpsc::unbounded_channel();
        let events = self.events.clone();
        let agent = entry.info.agent;
        let child_env = env::child_env(agent, self.config.env.iter().cloned());
        let mut bridge_token = None;
        // The agent's pid, read before its process can be reaped.
        let mut pid = None;
        let forking = entry.pending_fork.is_some();
        let spawned: std::io::Result<()> = match agent {
            AgentId::Claude => {
                let (session_id, resume) = match &entry.info.native_id {
                    Some(id) if claude::is_session_id(id) => (id.clone(), true),
                    _ => (claude::new_session_id(), false),
                };
                let token = random_hex(16);
                let launch = claude::Launch {
                    bin: bin.to_owned(),
                    cwd: cwd.clone(),
                    mode: settings.mode,
                    session_id: session_id.clone(),
                    resume,
                    mcp_config: self.config.runtime_dir.join(format!("mcp-{thread_id}-{generation}.json")),
                    bridge_exe: self.config.bridge_exe.clone(),
                    socket: self.config.socket.clone(),
                    bridge_token: token.clone(),
                    env: child_env,
                    first_text: input.text.clone(),
                    // A copy's id arrives as `Step::NativeId` from its first `system/init`.
                    fork: entry.pending_fork.as_deref().map(|hint| fork::launch_fork(&self.config, hint)),
                };
                claude::spawn_session(&launch, &settings, input).map(|(process, lines, driver)| {
                    pid = process.child.id();
                    if !resume && launch.fork.is_none() {
                        entry.info.native_id = Some(session_id.clone());
                        self.store.save_thread(&entry.info, entry.cols());
                    }
                    bridge_token = Some(token);
                    let thread = thread_id.to_owned();
                    let mcp = launch.mcp_config.clone();
                    tokio::spawn(async move {
                        agents::run_session(process, lines, driver, thread, generation, rx, events).await;
                        let _ = std::fs::remove_file(mcp);
                    });
                })
            }
            AgentId::Codex => {
                let resume = entry.info.native_id.clone();
                // Claude's bridge is always there; Codex's only carries the phone tools.
                let token = self.phone_offered().then(|| random_hex(16));
                let config = token
                    .as_ref()
                    .map(|t| codex::phone_config(&self.config.bridge_exe, &self.config.socket, t));
                AgentProcess::spawn(bin, &["app-server".to_owned()], &cwd, &child_env).map(
                    |(process, lines)| {
                        pid = process.child.id();
                        // A copy is made with `thread/fork` where it would resume.
                        let driver = match entry.pending_fork.as_deref().and_then(fork::codex_fork_start) {
                            Some(start) => codex::CodexDriver::forking(cwd, settings, start, input),
                            None => codex::CodexDriver::with_settings(cwd, settings, resume, input),
                        }
                        .with_config(config);
                        bridge_token = token;
                        let thread = thread_id.to_owned();
                        tokio::spawn(agents::run_session(
                            process, lines, driver, thread, generation, rx, events,
                        ));
                    },
                )
            }
        };
        match spawned {
            Ok(()) => {
                if let Some(token) = &bridge_token {
                    reg.bridges.insert(token.clone(), (thread_id.to_owned(), generation));
                }
                if let Some(entry) = reg.threads.get_mut(thread_id) {
                    entry.session = Some(Session { generation, cmds: tx, bridge_token });
                }
                self.ports_started(thread_id, generation, pid);
            }
            Err(e) => {
                tracing::warn!("couldn't start an agent: {e}");
                // Starting a copy fails in words meant for the user ("Claude
                // no longer has that message."); the copy stays pending.
                let message = if forking {
                    e.to_string()
                } else {
                    format!("Couldn't start {}: {}", agent.display_name(), e.kind())
                };
                self.finish_turn(reg, thread_id, TurnEnd::failed(code::START_FAILED, message));
            }
        }
    }

    // ---- Continued sessions ----

    /// Makes a thread from a session started elsewhere (`session.continue`
    /// step 6): `done`, with the session's newest items renumbered from 1, a
    /// notice, and no process. The next `thread.send` resumes the session.
    pub(crate) fn insert_continued(self: &Arc<Self>, c: Continued) -> Result<ThreadInfo, RpcError> {
        let mut reg = self.lock_reg();
        let Some(folder) = reg.folders.iter().find(|f| f.id == c.folder_id).cloned() else {
            return Err(err(ErrorCode::Denied, "The folder was removed."));
        };
        let Some(cwd) = thread_dir(Path::new(&folder.path), c.subdir.as_deref()) else {
            return Err(err(ErrorCode::Denied, "The folder is gone."));
        };
        if reg
            .threads
            .values()
            .any(|e| e.info.agent == c.agent && e.info.native_id.as_deref() == Some(c.native_id.as_str()))
        {
            return Err(err(ErrorCode::NotFound, "That session is already a thread here."));
        }
        let mut id = random_hex(16);
        while reg.threads.contains_key(&id) {
            id = random_hex(16);
        }
        let now = now_ms();
        let mut items: Vec<Item> = Vec::with_capacity(c.items.len() + 1);
        for (n, mut item) in c.items.into_iter().enumerate() {
            item.seq = n as u64 + 1;
            item.rev = 0;
            if let Some(tool) = item.tool.as_mut()
                && tool.status == ToolStatus::Running
            {
                tool.status = ToolStatus::Error;
                tool.output = Some(UNFINISHED_OUTPUT.to_owned());
            }
            items.push(item);
        }
        let notice_seq = items.len() as u64 + 1;
        let users = items.iter().filter(|i| i.kind == ItemKind::User).count();
        items.push(notice_item(notice_seq, &c.notice, None));
        let info = ThreadInfo {
            id: id.clone(),
            agent: c.agent,
            folder_id: folder.id.clone(),
            folder_label: folder.label.clone(),
            title: c.title,
            state: State::Done,
            mode: c.mode,
            origin: c.origin.clone(),
            created_ms: now,
            updated_ms: now,
            last_seq: notice_seq,
            pending: 0,
            summary: None,
            error: None,
            native_id: Some(c.native_id),
            step: None,
            plan: None,
            state_since_ms: now,
            subdir: c.subdir,
            continued: true,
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
        let mut entry = Entry::new(info, notice_seq + 1, Some(cwd));
        entry.users_before = u32::try_from(users).unwrap_or(u32::MAX);
        // The thread's row first: its items belong to it.
        emit_state(self, &mut entry);
        for item in &items {
            self.store.append_item(&id, item);
        }
        let info = entry.info.clone();
        reg.threads.insert(id.clone(), entry);
        if c.origin.kind == OriginKind::Phone {
            notify(self, Note::PhoneStarted { thread: info.clone(), continued: true });
        }
        for old in reg.prunable() {
            self.remove_thread(&mut reg, &old);
        }
        Ok(info)
    }

    /// The agent's own ids of every thread: their sessions aren't listed as
    /// started elsewhere.
    pub(crate) fn native_ids(&self) -> HashSet<String> {
        self.lock_reg().threads.values().filter_map(|e| e.info.native_id.clone()).collect()
    }
}
