// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: agents.

use g7link_core as core;

use crate::agent_catalog_records::AgentCatalog;
use crate::agent_control;
use crate::agent_enums::AgentMode;
use crate::agent_session_records::{AgentExport, AgentSession, AgentSessionPage};
use crate::agent_thread_records::{AgentPage, AgentThread};
use crate::{AgentDispatch, AgentHeld, AgentThreadShow, G7LinkError, G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- Agents (docs/protocol/agents.md) ----
    //
    // Errors: `Denied` means the PC's `agents` toggle is off for this phone
    // (the PC now shows its user a prompt); `Unsupported` that the PC has no
    // agent host, can't reach it, or the agent isn't installed or signed in;
    // `NotFound` an unknown or removed thread, folder or agent, or an ask
    // already answered. A busy PC (the thread is working, or too many run)
    // is `Internal` with a reason that starts with `BUSY`; `Busy` when it has
    // too many requests from this phone in flight.

    /// The last catalog a connected PC sent, if it has agents.
    pub fn agent_catalog(&self, id: String) -> Result<Option<AgentCatalog>> {
        let id = parse_id(&id)?;
        let can_say_why = self.node.agent_can_say_why(id);
        let can_control = self.node.agent_can_control(id);
        Ok(self.node.agent_catalog(id).map(|c| AgentCatalog::from_core(c, can_say_why, can_control)))
    }

    /// A PC's threads, newest first (at most 50), each saved on this phone
    /// as it passes. `show`: a shelf (the main list when null); `before_ms`:
    /// the next page, threads changed before then.
    #[uniffi::method(default(show = None, before_ms = None))]
    pub async fn agent_threads(
        &self,
        id: String,
        show: Option<AgentThreadShow>,
        before_ms: Option<i64>,
    ) -> Result<Vec<AgentThread>> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let threads = self
            .run(async move {
                if show.is_none() && before_ms.is_none() {
                    node.agent_threads(id).await
                } else {
                    let request = core::AgentThreadsRequest {
                        show: show.map(|s| s.wire().to_owned()),
                        before_ms: before_ms.and_then(|b| u64::try_from(b).ok()),
                    };
                    node.agent_threads_shown(id, request).await
                }
            })
            .await?;
        Ok(threads.into_iter().filter_map(AgentThread::from_core).collect())
    }

    /// Starts a thread on a PC: `agent` and `folder` are ids from its catalog.
    /// With a PC whose catalog has `can_control`: `mode` may be `Plan`;
    /// `model` an id from the agent's `models` (or one the user typed, with
    /// `custom_model`; one word, never starting with `-`); `effort` one of
    /// the model's `efforts`; `images` ids from `agent_image_send` (at most
    /// 4). Otherwise those are `Unsupported`, and nothing is sent.
    #[uniffi::method(default(model = None, effort = None, images = [], custom_model = false))]
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_start(
        &self,
        id: String,
        agent: String,
        folder: String,
        prompt: String,
        mode: AgentMode,
        model: Option<String>,
        effort: Option<String>,
        images: Vec<String>,
        custom_model: bool,
    ) -> Result<AgentThread> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let start = core::AgentStart {
            agent,
            folder,
            prompt,
            mode: mode.wire().into(),
            model,
            effort,
            images,
            custom_model,
            key: None,
        };
        let thread = self.run(async move { node.agent_start(id, start).await }).await?;
        AgentThread::from_core(thread)
            .ok_or_else(|| G7LinkError::Internal { reason: "unknown thread state".into() })
    }

    /// Sends a follow-up to a thread that isn't running. With a PC whose
    /// catalog has `can_control`, also to one that is: `dispatch` says
    /// whether it steers the running turn or waits in its queue (the
    /// thread's next state shows where it went); `images` are ids from
    /// `agent_image_send` (at most 4; `text` may then be empty). Without it
    /// those are `Unsupported`, and nothing is sent.
    ///
    /// `hold`: when the PC can't be reached, the message waits on this phone
    /// and goes once, in order, when it's back (the answer is then the held
    /// message; null: it was sent). A message with images is never held: it
    /// fails offline ("Pictures can't wait. Send when %1 is back."). At most
    /// 20 wait per PC (`QueueFull`).
    #[uniffi::method(default(dispatch = None, images = [], hold = false))]
    pub async fn agent_send(
        &self,
        id: String,
        thread: String,
        text: String,
        dispatch: Option<AgentDispatch>,
        images: Vec<String>,
        hold: bool,
    ) -> Result<Option<AgentHeld>> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let send = core::AgentSend {
            thread,
            text,
            dispatch: agent_control::dispatch_wire(dispatch),
            images,
            key: None,
        };
        let held = self.run(async move { node.agent_send_held(id, send, hold).await }).await?;
        Ok(held.map(Into::into))
    }

    /// Stops a thread's running turn.
    pub async fn agent_cancel(&self, id: String, thread: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.agent_cancel(id, thread).await?) }).await
    }

    /// A page of a thread: the newest `limit` items (at most 200; older PCs
    /// send 50), or the ones before `before` (a `seq`).
    pub async fn agent_read(
        &self,
        id: String,
        thread: String,
        before: Option<u64>,
        limit: u32,
    ) -> Result<AgentPage> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let page = self.run(async move { node.agent_read(id, thread, before, limit).await }).await?;
        AgentPage::from_core(page)
            .ok_or_else(|| G7LinkError::Internal { reason: "unknown thread state".into() })
    }

    /// A thread's newest exchanges, or the ones before `before` (a `seq`):
    /// your messages and the answers. The steps between them are left out
    /// (`AgentPage.left_out`) until `agent_read` reads them. A PC before
    /// 0.1.47 sends its newest 50 items, steps and all, with nothing left out.
    pub async fn agent_read_whole(
        &self,
        id: String,
        thread: String,
        before: Option<u64>,
    ) -> Result<AgentPage> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let page = self.run(async move { node.agent_read_whole(id, thread, before).await }).await?;
        AgentPage::from_core(page)
            .ok_or_else(|| G7LinkError::Internal { reason: "unknown thread state".into() })
    }

    /// The one thread whose text this phone shows (`None`: none). Only it
    /// gets `AgentDelta` and `AgentItemChanged`; the watch ends with the session.
    pub async fn agent_watch(&self, id: String, thread: Option<String>) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.agent_watch(id, thread).await?) }).await
    }

    /// Answers an ask, this time only. `message`, with a denial only: what
    /// the user wants the agent to do instead, 1 to 2000 bytes, to a PC
    /// whose catalog has `can_say_why` (`Unsupported` otherwise, and the ask
    /// still waits; `Protocol` with `allow` or over the limit).
    #[uniffi::method(default(message = None))]
    pub async fn agent_answer(
        &self,
        id: String,
        token: String,
        allow: bool,
        message: Option<String>,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.agent_answer(id, token, allow, message).await?) }).await
    }

    // Sessions started on a PC outside G7 Link (docs/protocol/agents.md §3).
    // `Denied`: the PC's `agents` or `agent_sessions` toggle is off for this
    // phone (it shows its user a prompt); remember it and don't retry until
    // the next catalog. `Unsupported`: the PC doesn't list sessions.

    /// A PC's sessions started outside G7 Link (at most 50), in its order.
    pub async fn agent_sessions(&self, id: String) -> Result<Vec<AgentSession>> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let sessions = self.run(async move { node.agent_sessions(id).await }).await?;
        Ok(sessions.into_iter().filter_map(AgentSession::from_core).collect())
    }

    /// A page of a session: the newest `limit` items (at most 200; older PCs
    /// send 50), or the ones before `before` (a `seq`).
    pub async fn agent_session_read(
        &self,
        id: String,
        session: String,
        before: Option<u64>,
        limit: u32,
    ) -> Result<AgentSessionPage> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let page = self.run(async move { node.agent_session_read(id, session, before, limit).await }).await?;
        AgentSessionPage::from_core(page)
            .ok_or_else(|| G7LinkError::Internal { reason: "unknown session state".into() })
    }

    /// A session's newest exchanges, or the ones before `before`, as
    /// `agent_read_whole`.
    pub async fn agent_session_read_whole(
        &self,
        id: String,
        session: String,
        before: Option<u64>,
    ) -> Result<AgentSessionPage> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let page = self.run(async move { node.agent_session_read_whole(id, session, before).await }).await?;
        AgentSessionPage::from_core(page)
            .ok_or_else(|| G7LinkError::Internal { reason: "unknown session state".into() })
    }

    /// The one session whose items this phone shows (`None`: none). Only it
    /// gets `AgentSessionItem`; the watch ends with the connection. A PC
    /// already serving two watching phones answers a third with a `BUSY`
    /// `Internal`.
    pub async fn agent_session_watch(&self, id: String, session: Option<String>) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.agent_session_watch(id, session).await?) }).await
    }

    /// "Continue here": makes the session a supervised thread started by
    /// this phone, idle until you send something. Refused while it's open
    /// anywhere (`BUSY`), or when its folder isn't an agent folder (`Denied`).
    pub async fn agent_session_continue(&self, id: String, session: String) -> Result<AgentThread> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let thread = self.run(async move { node.agent_session_continue(id, session).await }).await?;
        AgentThread::from_core(thread)
            .ok_or_else(|| G7LinkError::Internal { reason: "unknown thread state".into() })
    }

    /// A thread (`thread`) or a followed session (`session`) as Markdown, to
    /// share or save: exactly one of the two. A session needs the PC's
    /// `agent_sessions` toggle too (`Denied` otherwise); `NotFound` when it's
    /// gone.
    pub async fn agent_export(
        &self,
        id: String,
        thread: Option<String>,
        session: Option<String>,
    ) -> Result<AgentExport> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let export = self.run(async move { node.agent_export(id, thread, session).await }).await?;
        Ok(export.into())
    }
}
