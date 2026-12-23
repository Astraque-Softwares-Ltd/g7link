// SPDX-License-Identifier: MPL-2.0
//! Sending while a thread runs (§Q3.4): a message steers the running turn
//! or waits in the thread's queue; a turn that ends done starts the next
//! queued message, one that fails or is stopped holds the queue until the
//! user acts. Also the settings a thread takes between turns (model,
//! effort, mode) and implementing a proposed plan.
//!
//! A queued message is one a person wrote and sent; nothing else enters
//! the queue, and nothing in it is sent after a usage limit until the user
//! says so.

mod queue;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::api::*;
use crate::host::agents::{SessionCmd, UserInput};
use crate::host::catalog;
use crate::host::threads::{Registry, emit_item, emit_state, err};
use crate::host::{Host, sessions};

/// A thread's settings as a start, send or configure asks to change them:
/// `None` unchanged, `Some(None)` back to the CLI's default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
    pub mode: Option<Mode>,
}

/// Checks what a client asks a thread to run with (§Q7): a model the agent
/// lists unless `custom` (and then a safe single argument), an effort word
/// the host knows and the model takes, a mode the agent offers (anyone may
/// choose any of them), and Claude's `auto` only with a model that takes it.
/// `current_model`, `current_mode`: the thread's now (for a change of the
/// other alone).
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_settings(
    info: &AgentInfo,
    current_model: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    custom: bool,
    mode: Option<Mode>,
    current_mode: Option<Mode>,
) -> Result<Wanted, RpcError> {
    let agent = info.id.display_name();
    let model = match model {
        None => None,
        Some("") => Some(None),
        Some(id) if !is_valid_model_id(id) => {
            return Err(err(ErrorCode::BadRequest, "That isn't a model name."));
        }
        Some(id) if info.model(id).is_none() && !custom => {
            return Err(err(ErrorCode::BadRequest, format!("{agent} doesn't list that model.")));
        }
        Some(id) => Some(Some(id.to_owned())),
    };
    let resulting = match &model {
        Some(m) => m.as_deref(),
        None => current_model,
    };
    // The model the effort is for: the chosen one, else the CLI's default.
    let listed = match resulting {
        Some(id) => info.model(id),
        None => info.default_model(),
    };
    let effort = match effort {
        None => None,
        Some("") => Some(None),
        Some(word) => {
            let Some(word) = catalog::effort_word(word) else {
                return Err(err(ErrorCode::BadRequest, "That isn't an effort level."));
            };
            if let Some(listed) = listed
                && !listed.efforts.iter().any(|e| e == word)
            {
                return Err(err(ErrorCode::BadRequest, "This model doesn't take that effort level."));
            }
            Some(Some(word.to_owned()))
        }
    };
    if let Some(mode) = mode
        && !info.offers(mode)
    {
        let message = match (mode, info.id) {
            (Mode::Plan, AgentId::Codex) => "Plan isn't available with this version of Codex.".to_owned(),
            (Mode::Plan, AgentId::Claude) => format!("{agent} can't plan here."),
            (Mode::Auto, AgentId::Claude) => "None of Claude's models here can run in Auto.".to_owned(),
            _ => format!("{agent} doesn't offer that mode."),
        };
        return Err(err(ErrorCode::Unavailable, message));
    }
    // Claude's Auto is per model: a listed model that says it can't, as the
    // thread would run after this change.
    if info.id == AgentId::Claude
        && (mode.is_some() || model.is_some())
        && mode.or(current_mode) == Some(Mode::Auto)
        && listed.is_some_and(|m| !m.auto)
    {
        return Err(err(ErrorCode::BadRequest, "Auto isn't available with this model."));
    }
    Ok(Wanted { model, effort, mode })
}

impl Wanted {
    /// Applies these to a thread; whether anything changed. An effort the
    /// new model doesn't take is dropped with the model change.
    pub(crate) fn apply(&self, info: &mut ThreadInfo, agent: &AgentInfo) -> bool {
        let before = (info.model.clone(), info.effort.clone(), info.mode);
        if let Some(model) = &self.model {
            info.model = model.clone();
            if self.effort.is_none()
                && let Some(effort) = &info.effort
            {
                let listed = match info.model.as_deref() {
                    Some(id) => agent.model(id),
                    None => agent.default_model(),
                };
                if listed.is_some_and(|m| !m.efforts.contains(effort)) {
                    info.effort = None;
                }
            }
        }
        if let Some(effort) = &self.effort {
            info.effort = effort.clone();
        }
        if let Some(mode) = self.mode {
            info.mode = mode;
        }
        before != (info.model.clone(), info.effort.clone(), info.mode)
    }
}

/// Whether the thread's model (or the CLI's default) reads images; true
/// when the list doesn't say.
fn model_takes_images(agent: &AgentInfo, model: Option<&str>) -> bool {
    let listed = match model {
        Some(id) => agent.model(id),
        None => agent.default_model(),
    };
    listed.is_none_or(|m| m.images)
}

/// The text of a message: 1 to [`MAX_PROMPT`] bytes.
fn check_text(text: &str) -> Result<(), RpcError> {
    if text.is_empty() || text.len() > MAX_PROMPT {
        return Err(err(ErrorCode::BadRequest, "The text must be 1 to 16384 bytes."));
    }
    Ok(())
}

/// A message that starts a turn.
pub(crate) struct Message {
    pub text: String,
    pub origin: Origin,
    pub via: Option<Via>,
    pub images: Vec<ImageRef>,
    /// The images as the agent takes them.
    pub blocks: Vec<Value>,
}

impl Host {
    /// The agent's probe info (from the cache unless stale).
    pub(crate) async fn agent_info(&self, agent: AgentId) -> crate::host::agents::Probe {
        self.probe(false).await[agent as usize].clone()
    }

    /// Moves a message's pending images into the thread; their refs.
    pub(crate) async fn claim_images(
        &self,
        ids: &[String],
        owner: &str,
        thread_id: &str,
    ) -> Result<Vec<ImageRef>, RpcError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if ids.len() > MAX_IMAGES {
            return Err(err(ErrorCode::BadRequest, "Up to 4 images go with a message."));
        }
        let Some(images) = &self.images else {
            return Err(err(ErrorCode::Unavailable, "Images aren't available here."));
        };
        let claimed =
            images.claim(ids, Some(owner), thread_id).await.map_err(|e| err(e.code(), e.message()))?;
        Ok(claimed
            .into_iter()
            .map(|i| ImageRef { id: i.id, name: i.name, bytes: i.bytes, w: i.w, h: i.h })
            .collect())
    }

    /// A message's images (already in the thread) as `agent` takes them.
    pub(crate) async fn agent_images(
        &self,
        agent: AgentId,
        thread_id: &str,
        images: &[ImageRef],
    ) -> Result<Vec<Value>, RpcError> {
        if images.is_empty() {
            return Ok(Vec::new());
        }
        let Some(store) = &self.images else {
            return Err(err(ErrorCode::Unavailable, "Images aren't available here."));
        };
        let ids: Vec<String> = images.iter().map(|i| i.id.clone()).collect();
        let blocks = match agent {
            AgentId::Claude => store.claude_blocks(thread_id, &ids).await,
            AgentId::Codex => store.codex_inputs(thread_id, &ids),
        };
        blocks.map_err(|e| err(e.code(), e.message()))
    }

    /// Starts a turn of an idle thread with `message`: the user item, then
    /// the message to the live process, else a new one (`bin`).
    pub(crate) fn begin_turn(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        message: Message,
        bin: Option<&Path>,
    ) -> Result<(), RpcError> {
        let placed = self.place_for(reg, thread_id);
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        entry.turn = Default::default();
        entry.advance_turn();
        entry.set_state(State::Working);
        entry.info.error = None;
        entry.steering.clear();
        let user = entry.message_item(&message.text, &message.origin, message.via, message.images);
        emit_state(self, entry);
        emit_item(self, thread_id, &user);
        let input = UserInput { id: user.id, text: message.text, images: message.blocks };
        // A restore point first, then the message (§U5.3).
        match self.open_turn(entry, user.seq, Some(placed)) {
            Some(pre) => self.deliver_after(thread_id, pre, input, bin.map(Path::to_path_buf)),
            None => self.deliver_input(reg, thread_id, input, bin),
        }
        Ok(())
    }

    /// Gives the running turn's message to the live process, else to a new
    /// one (`bin`); the turn fails when there is neither.
    pub(crate) fn deliver_input(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        input: UserInput,
        bin: Option<&Path>,
    ) {
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let delivered = entry.alive()
            && entry.session.as_ref().is_some_and(|s| s.cmds.send(SessionCmd::Send(input.clone())).is_ok());
        if delivered {
            return;
        }
        entry.close_session(&mut reg.bridges);
        let Some(bin) = bin else {
            self.finish_turn(
                reg,
                thread_id,
                crate::host::agents::TurnEnd::failed(
                    crate::host::agents::code::START_FAILED,
                    "The agent isn't available.",
                ),
            );
            return;
        };
        self.start_session(reg, thread_id, input, bin);
    }

    /// `thread.send` (§Q3.4). `owner`: whose pending images it may use. A
    /// thread sent to goes back on the main list.
    pub async fn thread_send(
        self: &Arc<Self>,
        p: ThreadSendParams,
        owner: &str,
    ) -> Result<ThreadSendResult, RpcError> {
        let thread_id = p.thread_id.clone();
        let key = p.key.clone();
        if let Some(key) = &key {
            if !is_valid_send_key(key) {
                return Err(err(ErrorCode::BadRequest, "Bad message key."));
            }
            if !self.lock_reg().threads.contains_key(&thread_id) {
                return Err(err(ErrorCode::NotFound, "No such thread."));
            }
            // Taken once: a retry after a lost reply sends nothing.
            let (thread, key) = (thread_id.clone(), key.clone());
            let now = crate::host::store::now_ms();
            let taken = self.store.db(move |db| db.take_send_key(&thread, &key, now)).await;
            match taken {
                Ok(true) => {}
                Ok(false) => return Ok(ThreadSendResult { queued: None, duplicate: true }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(err(ErrorCode::NotFound, "No such thread."));
                }
                Err(_) => return Err(err(ErrorCode::Internal, "Couldn't keep the message's key.")),
            }
        }
        let result = self.send_message(p, owner).await;
        match result {
            Ok(result) => {
                self.sent_to(&thread_id);
                Ok(result)
            }
            Err(e) => {
                // Nothing was sent: the key is free for the retry.
                if let Some(key) = key {
                    let thread = thread_id.clone();
                    self.store
                        .db_later("give a message key back", move |db| db.release_send_key(&thread, &key));
                }
                Err(e)
            }
        }
    }

    /// `thread.start`, and whether its key had started a thread already
    /// (then that thread, and nothing started).
    pub async fn thread_start_keyed(
        self: &Arc<Self>,
        p: ThreadStartParams,
        owner: &str,
    ) -> Result<(ThreadInfo, bool), RpcError> {
        let Some(key) = p.key.clone() else { return Ok((self.thread_start(p, owner).await?, false)) };
        if !is_valid_send_key(&key) {
            return Err(err(ErrorCode::BadRequest, "Bad message key."));
        }
        let now = crate::host::store::now_ms();
        if let Some(info) = self.lock_reg().started_by_key(&key, now) {
            return Ok((info, true));
        }
        let info = self.thread_start(p, owner).await?;
        self.lock_reg().keep_start_key(key, &info.id, now);
        Ok((info, false))
    }

    async fn send_message(
        self: &Arc<Self>,
        p: ThreadSendParams,
        owner: &str,
    ) -> Result<ThreadSendResult, RpcError> {
        check_text(&p.text)?;
        if !p.origin.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        if p.images.len() > MAX_IMAGES {
            return Err(err(ErrorCode::BadRequest, "Up to 4 images go with a message."));
        }
        let (agent, running, model) = {
            let reg = self.lock_reg();
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            if entry.info.state == State::Waiting {
                return Err(err(ErrorCode::Busy, "Answer the request first."));
            }
            (entry.info.agent, entry.info.state.is_running(), entry.info.model.clone())
        };
        if running {
            if p.purpose.is_some() {
                return Err(crate::host::source::refusal(ErrorCode::Busy, crate::host::source::THREAD_BUSY));
            }
            if p.model.is_some() || p.effort.is_some() || p.mode.is_some() {
                return Err(err(
                    ErrorCode::BadRequest,
                    format!("Change the model, effort or mode when {} stops.", agent.display_name()),
                ));
            }
            let probe = self.agent_info(agent).await;
            if !p.images.is_empty() && !model_takes_images(&probe.info, model.as_deref()) {
                return Err(err(
                    ErrorCode::BadRequest,
                    format!("{} can't take images with this model.", agent.display_name()),
                ));
            }
            let images = self.claim_images(&p.images, owner, &p.thread_id).await?;
            let steer = p.dispatch == Some(Dispatch::Steer) && probe.info.can(Can::Steer);
            let blocks =
                if steer { self.agent_images(agent, &p.thread_id, &images).await? } else { Vec::new() };
            let mut reg = self.lock_reg();
            let still = reg.threads.get(&p.thread_id).map(|e| e.info.state);
            match still {
                None => return Err(err(ErrorCode::NotFound, "No such thread.")),
                Some(State::Waiting) => return Err(err(ErrorCode::Busy, "Answer the request first.")),
                Some(State::Working) => {
                    let result = if steer {
                        self.steer(&mut reg, &p.thread_id, p.text.clone(), &p.origin, images, blocks)
                    } else {
                        self.enqueue(&mut reg, &p.thread_id, p.text.clone(), &p.origin, images)
                    };
                    if result.is_ok() {
                        drop(reg);
                        self.remember_prompt(&p.text, &p.origin);
                        self.draft_sent(&p.thread_id, &p.origin);
                    }
                    return result;
                }
                // It stopped meanwhile: the message starts the next turn.
                Some(_) => {}
            }
        }
        self.send_idle(p, owner).await
    }

    /// `thread.send` to a thread that isn't running: the settings asked
    /// for, then a turn.
    async fn send_idle(
        self: &Arc<Self>,
        p: ThreadSendParams,
        owner: &str,
    ) -> Result<ThreadSendResult, RpcError> {
        let (agent, resume, model, mode) = {
            let reg = self.lock_reg();
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            let ours_until = entry.info.updated_ms.max(entry.process_ended_ms());
            let resume =
                entry.info.native_id.clone().filter(|_| !entry.alive() && !entry.info.state.is_running());
            (
                entry.info.agent,
                resume.map(|native| (native, ours_until)),
                entry.info.model.clone(),
                entry.info.mode,
            )
        };
        // A new process would resume the agent's session: refuse while
        // something else (a terminal, the agent's app) has it open.
        if let Some((native, ours_until)) = resume
            && let Some(source) = self.open_elsewhere(agent, &native, ours_until).await
        {
            return Err(err(ErrorCode::Busy, sessions::still_open_message(agent, source)));
        }
        let probe = self.agent_info(agent).await;
        let wanted = check_settings(
            &probe.info,
            model.as_deref(),
            p.model.as_deref(),
            p.effort.as_deref(),
            p.custom_model,
            p.mode,
            Some(mode),
        )?;
        let next_model = wanted.model.clone().unwrap_or(model);
        if !p.images.is_empty() && !model_takes_images(&probe.info, next_model.as_deref()) {
            return Err(err(
                ErrorCode::BadRequest,
                format!("{} can't take images with this model.", agent.display_name()),
            ));
        }
        let images = self.claim_images(&p.images, owner, &p.thread_id).await?;
        let blocks = self.agent_images(agent, &p.thread_id, &images).await?;
        let mut guard = self.lock_reg();
        let reg = &mut *guard;
        let (total, per) = reg.running();
        let blocked = reg.login_blocked.get(&agent).cloned();
        let cwd = {
            let Some(entry) = reg.threads.get(&p.thread_id) else {
                return Err(err(ErrorCode::NotFound, "No such thread."));
            };
            if entry.info.state.is_running() {
                return Err(err(
                    ErrorCode::Busy,
                    format!("You can reply when {} stops.", agent.display_name()),
                ));
            }
            reg.work_dir(entry).filter(|path| path.is_dir())
        };
        if let Some(message) = self.busy_message(agent, total, &per) {
            return Err(err(ErrorCode::Busy, message));
        }
        let Some(cwd) = cwd else {
            return Err(err(ErrorCode::Denied, "The folder was removed or is gone."));
        };
        let Some(entry) = reg.threads.get_mut(&p.thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        let folder_id = entry.info.folder_id.clone();
        if wanted.apply(&mut entry.info, &probe.info) {
            entry.close_session(&mut reg.bridges);
        }
        if let Some(mode) = p.mode {
            self.remember_mode(reg, &folder_id, agent, mode);
        }
        let Some(entry) = reg.threads.get_mut(&p.thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        if !entry.alive() {
            if let Some(message) = blocked {
                return Err(err(ErrorCode::Unavailable, message));
            }
            if probe.bin.is_none() || !probe.info.ready() {
                return Err(Self::unavailable(&probe));
            }
        }
        entry.cwd = Some(cwd);
        let message = Message { text: p.text.clone(), origin: p.origin.clone(), via: None, images, blocks };
        self.begin_turn(reg, &p.thread_id, message, probe.bin.as_deref())?;
        // "Ask <agent> to write it": this turn's answer fills the field (§SC5.4).
        if let Some(purpose) = p.purpose
            && let Some(entry) = reg.threads.get_mut(&p.thread_id)
        {
            entry.asked = Some((purpose, entry.turn_no()));
        }
        drop(guard);
        if p.purpose.is_none() {
            self.remember_prompt(&p.text, &p.origin);
        }
        self.draft_sent(&p.thread_id, &p.origin);
        Ok(ThreadSendResult::default())
    }

    /// Steers the running turn with a message (§Q4.5): written at once as
    /// a user item `via: steer`; the agent takes it in at its next step.
    fn steer(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        text: String,
        origin: &Origin,
        images: Vec<ImageRef>,
        blocks: Vec<Value>,
    ) -> Result<ThreadSendResult, RpcError> {
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        if !entry.alive() {
            return self.enqueue(reg, thread_id, text, origin, images);
        }
        let user = entry.message_item(&text, origin, Some(Via::Steer), images);
        let input = UserInput { id: user.id.clone(), text, images: blocks };
        if entry.session.as_ref().is_none_or(|s| s.cmds.send(SessionCmd::Steer(input.clone())).is_err()) {
            return self.enqueue(reg, thread_id, input.text, origin, user.images);
        }
        emit_item(self, thread_id, &user);
        entry.steering.push(user);
        entry.info.updated_ms = crate::host::store::now_ms();
        emit_state(self, entry);
        Ok(ThreadSendResult::default())
    }

    /// `thread.configure`: stored now, used from the next turn. A change
    /// lets the idle process go so the next turn starts one with the new
    /// settings (`--resume`).
    pub async fn thread_configure(
        self: &Arc<Self>,
        p: ThreadConfigureParams,
    ) -> Result<ThreadInfo, RpcError> {
        if p.by.as_ref().is_some_and(|b| !b.is_valid()) {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let agent = {
            let reg = self.lock_reg();
            reg.threads
                .get(&p.thread_id)
                .ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?
                .info
                .agent
        };
        let probe = self.agent_info(agent).await;
        let mut guard = self.lock_reg();
        let reg = &mut *guard;
        let entry =
            reg.threads.get_mut(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        if entry.info.state.is_running() {
            return Err(err(ErrorCode::Busy, format!("Change it when {} stops.", agent.display_name())));
        }
        let wanted = check_settings(
            &probe.info,
            entry.info.model.as_deref(),
            p.model.as_deref(),
            p.effort.as_deref(),
            p.custom_model,
            p.mode,
            Some(entry.info.mode),
        )?;
        if wanted.apply(&mut entry.info, &probe.info) {
            entry.close_session(&mut reg.bridges);
            let Some(entry) = reg.threads.get_mut(&p.thread_id) else {
                return Err(err(ErrorCode::NotFound, "No such thread."));
            };
            emit_state(self, entry);
            let (info, folder_id) = (entry.info.clone(), entry.info.folder_id.clone());
            if let Some(mode) = p.mode {
                self.remember_mode(reg, &folder_id, info.agent, mode);
            }
            return Ok(info);
        }
        Ok(entry.info.clone())
    }

    /// `plan.implement` (§Q4.3): the thread leaves plan mode, the plan is
    /// marked implemented, and "Implement the plan." starts the next turn
    /// as the user's message.
    pub async fn plan_implement(self: &Arc<Self>, p: PlanImplementParams) -> Result<(), RpcError> {
        if !p.by.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        if p.mode == Mode::Plan {
            return Err(err(ErrorCode::BadRequest, "Implement the plan in a mode that makes changes."));
        }
        let (agent, model) = {
            let reg = self.lock_reg();
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            (entry.info.agent, entry.info.model.clone())
        };
        let probe = self.agent_info(agent).await;
        check_settings(&probe.info, model.as_deref(), None, None, false, Some(p.mode), None)?;
        let mut guard = self.lock_reg();
        let reg = &mut *guard;
        let (total, per) = reg.running();
        let busy = self.busy_message(agent, total, &per);
        let cwd: Option<PathBuf> = {
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            if entry.plan.as_ref().is_none_or(|plan| plan.id != p.item_id) {
                return Err(err(ErrorCode::NotFound, "That isn't the newest plan."));
            }
            if entry.info.state.is_running() {
                return Err(err(
                    ErrorCode::Busy,
                    format!("Implement it when {} stops.", agent.display_name()),
                ));
            }
            reg.work_dir(entry).filter(|p| p.is_dir())
        };
        if let Some(message) = busy {
            return Err(err(ErrorCode::Busy, message));
        }
        let Some(cwd) = cwd else {
            return Err(err(ErrorCode::Denied, "The folder was removed or is gone."));
        };
        if probe.bin.is_none() || !probe.info.ready() {
            return Err(Self::unavailable(&probe));
        }
        let entry =
            reg.threads.get_mut(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        if let Some(mut plan) = entry.plan.take() {
            plan.plan_state = Some(PlanState::Implemented);
            plan.rev += 1;
            emit_item(self, &p.thread_id, &plan);
        }
        if entry.info.mode != p.mode {
            entry.info.mode = p.mode;
        }
        let folder_id = entry.info.folder_id.clone();
        // The process ran in plan mode: the next turn starts a new one.
        entry.close_session(&mut reg.bridges);
        self.remember_mode(reg, &folder_id, agent, p.mode);
        let Some(entry) = reg.threads.get_mut(&p.thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        entry.cwd = Some(cwd);
        let message = Message {
            text: IMPLEMENT_PLAN_TEXT.to_owned(),
            origin: p.by,
            via: None,
            images: Vec::new(),
            blocks: Vec::new(),
        };
        self.begin_turn(reg, &p.thread_id, message, probe.bin.as_deref())
    }
}

#[cfg(test)]
mod tests;

/// The control flows end to end inside one host: sessions are channels, so
/// what each thread's agent would be told is visible.
#[cfg(test)]
mod flow;
