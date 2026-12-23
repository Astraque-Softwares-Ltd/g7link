// SPDX-License-Identifier: MPL-2.0
//! A thread's queue: messages that wait for the running turn to end.

use std::sync::Arc;

use super::{Message, check_text};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::{SessionCmd, UserInput};
use crate::host::threads::{Registry, emit_item, emit_state, err, random_hex};

impl Host {
    /// Adds a message to the thread's queue.
    pub(super) fn enqueue(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        text: String,
        origin: &Origin,
        images: Vec<ImageRef>,
    ) -> Result<ThreadSendResult, RpcError> {
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        if entry.info.queued.len() >= MAX_QUEUED {
            return Err(err(ErrorCode::Limit, "Up to 5 messages can wait. Send or remove one first."));
        }
        let mut id = random_hex(QUEUED_ID_LEN / 2);
        while entry.info.queued.iter().any(|q| q.id == id) {
            id = random_hex(QUEUED_ID_LEN / 2);
        }
        let queued =
            Queued { id, text, origin: origin.clone(), images, created_ms: crate::host::store::now_ms() };
        entry.info.queued.push(queued.clone());
        emit_state(self, entry);
        Ok(ThreadSendResult { queued: Some(queued), duplicate: false })
    }

    /// The turn ended done: the oldest queued message starts the next one,
    /// unless the queue is held or a steer may still start a turn.
    pub(crate) fn dispatch_queue_later(self: &Arc<Self>, thread_id: &str) {
        let host = self.clone();
        let thread = thread_id.to_owned();
        tokio::spawn(async move { host.dispatch_queue(&thread).await });
    }

    async fn dispatch_queue(self: &Arc<Self>, thread_id: &str) {
        let (agent, first) = {
            let reg = self.lock_reg();
            let Some(entry) = reg.threads.get(thread_id) else { return };
            if entry.info.state.is_running() || entry.info.queue_held || !entry.steering.is_empty() {
                return;
            }
            let Some(first) = entry.info.queued.first().cloned() else { return };
            (entry.info.agent, first)
        };
        let probe = self.agent_info(agent).await;
        let blocks = self.agent_images(agent, thread_id, &first.images).await;
        let mut guard = self.lock_reg();
        let reg = &mut *guard;
        let cwd = {
            let Some(entry) = reg.threads.get(thread_id) else { return };
            if entry.info.state.is_running()
                || entry.info.queue_held
                || !entry.steering.is_empty()
                || entry.info.queued.first().map(|q| &q.id) != Some(&first.id)
            {
                return;
            }
            reg.work_dir(entry).filter(|p| p.is_dir())
        };
        let (total, per) = reg.running();
        let busy = self.busy_message(agent, total, &per).is_some();
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let ready = entry.alive() || (probe.bin.is_some() && probe.info.ready());
        let (Some(cwd), true, false, Ok(blocks)) = (cwd, ready, busy, blocks) else {
            // It can't go now: it waits for the user.
            entry.info.queue_held = true;
            emit_state(self, entry);
            return;
        };
        entry.info.queued.remove(0);
        entry.cwd = Some(cwd);
        let message = Message {
            text: first.text,
            origin: first.origin,
            via: Some(Via::Queue),
            images: first.images,
            blocks,
        };
        let _ = self.begin_turn(reg, thread_id, message, probe.bin.as_deref());
    }

    /// `queue.edit`.
    pub fn queue_edit(self: &Arc<Self>, p: QueueEditParams) -> Result<(), RpcError> {
        check_text(&p.text)?;
        if p.by.as_ref().is_some_and(|b| !b.is_valid()) {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let mut reg = self.lock_reg();
        let entry =
            reg.threads.get_mut(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        let queued = entry
            .info
            .queued
            .iter_mut()
            .find(|q| q.id == p.id)
            .ok_or_else(|| err(ErrorCode::NotFound, "That message was already sent."))?;
        queued.text = p.text;
        if let Some(by) = p.by {
            queued.origin = by;
        }
        emit_state(self, entry);
        Ok(())
    }

    /// `queue.remove`.
    pub fn queue_remove(self: &Arc<Self>, p: QueueItemParams) -> Result<(), RpcError> {
        let mut reg = self.lock_reg();
        let entry =
            reg.threads.get_mut(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        let before = entry.info.queued.len();
        entry.info.queued.retain(|q| q.id != p.id);
        if entry.info.queued.len() == before {
            return Err(err(ErrorCode::NotFound, "That message was already sent."));
        }
        if entry.info.queued.is_empty() {
            entry.info.queue_held = false;
        }
        emit_state(self, entry);
        Ok(())
    }

    /// `queue.send_now`: steers with it while the thread works (when the
    /// agent can), else starts a turn with it.
    pub async fn queue_send_now(self: &Arc<Self>, p: QueueItemParams) -> Result<(), RpcError> {
        let (agent, queued, state) = {
            let reg = self.lock_reg();
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            let queued = entry
                .info
                .queued
                .iter()
                .find(|q| q.id == p.id)
                .cloned()
                .ok_or_else(|| err(ErrorCode::NotFound, "That message was already sent."))?;
            (entry.info.agent, queued, entry.info.state)
        };
        if state == State::Waiting {
            return Err(err(ErrorCode::Busy, "Answer the request first."));
        }
        let probe = self.agent_info(agent).await;
        if state == State::Working && !probe.info.can(Can::Steer) {
            return Err(err(ErrorCode::Busy, format!("It's sent when {} finishes.", agent.display_name())));
        }
        let blocks = self.agent_images(agent, &p.thread_id, &queued.images).await?;
        let mut guard = self.lock_reg();
        let reg = &mut *guard;
        let (total, per) = reg.running();
        let busy = self.busy_message(agent, total, &per);
        let (state, cwd) = {
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            if !entry.info.queued.iter().any(|q| q.id == p.id) {
                return Err(err(ErrorCode::NotFound, "That message was already sent."));
            }
            let cwd = reg.work_dir(entry).filter(|p| p.is_dir());
            (entry.info.state, cwd)
        };
        match state {
            State::Waiting => Err(err(ErrorCode::Busy, "Answer the request first.")),
            State::Working => {
                let Some(entry) = reg.threads.get_mut(&p.thread_id) else {
                    return Err(err(ErrorCode::NotFound, "No such thread."));
                };
                if !entry.alive() {
                    return Err(err(
                        ErrorCode::Busy,
                        format!("It's sent when {} finishes.", agent.display_name()),
                    ));
                }
                entry.info.queued.retain(|q| q.id != p.id);
                let user = entry.message_item(&queued.text, &queued.origin, Some(Via::Steer), queued.images);
                let input = UserInput { id: user.id.clone(), text: queued.text, images: blocks };
                if let Some(session) = &entry.session {
                    let _ = session.cmds.send(SessionCmd::Steer(input));
                }
                emit_item(self, &p.thread_id, &user);
                entry.steering.push(user);
                emit_state(self, entry);
                Ok(())
            }
            _ => {
                if let Some(message) = busy {
                    return Err(err(ErrorCode::Busy, message));
                }
                let Some(cwd) = cwd else {
                    return Err(err(ErrorCode::Denied, "The folder was removed or is gone."));
                };
                let Some(entry) = reg.threads.get_mut(&p.thread_id) else {
                    return Err(err(ErrorCode::NotFound, "No such thread."));
                };
                if !entry.alive() && (probe.bin.is_none() || !probe.info.ready()) {
                    return Err(Self::unavailable(&probe));
                }
                entry.info.queued.retain(|q| q.id != p.id);
                if entry.info.queued.is_empty() {
                    entry.info.queue_held = false;
                }
                entry.cwd = Some(cwd);
                let message = Message {
                    text: queued.text,
                    origin: queued.origin,
                    via: Some(Via::Queue),
                    images: queued.images,
                    blocks,
                };
                self.begin_turn(reg, &p.thread_id, message, probe.bin.as_deref())
            }
        }
    }
}
