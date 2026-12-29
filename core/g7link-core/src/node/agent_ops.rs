// SPDX-License-Identifier: MPL-2.0
//! `Node`: agents.

use g7link_protocol::DeviceId;

use super::Node;
use crate::Result;

/// Items a PC that can't send whole exchanges sends in their place.
const OLDER_PAGE: u32 = 50;

impl Node {
    // ---- Agents (docs/protocol/agents.md) ----

    /// PC: replaces what phones may start here and sends it to the phones
    /// that may have it when it changed. `None`: the host is gone (they get
    /// an empty catalog).
    pub async fn set_agent_catalog(&self, catalog: Option<crate::AgentCatalog>) -> Result<()> {
        crate::agents::set_catalog(&self.shared, catalog);
        Ok(())
    }

    /// PC: passes a thread event to the phones that get it: `delta` and
    /// `item` to the phone watching that thread, the rest to every phone with
    /// the `agents` toggle (`docs/protocol/agents.md` §2.1). `started_by` is
    /// the phone that started the thread, which alone sees `from_phone`.
    pub async fn agent_event(&self, event: crate::AgentEvent, started_by: Option<DeviceId>) -> Result<()> {
        crate::agents::send_event(&self.shared, event, started_by)
    }

    /// PC: an agent asks; every phone with the `agents` toggle gets it.
    pub async fn agent_ask(&self, ask: crate::AgentAsk) -> Result<()> {
        crate::agents::send_ask(&self.shared, ask)
    }

    /// PC: an ask ended (`outcome`: `allowed`, `denied`, `expired` or
    /// `cancelled`); `by_name` names the device that answered, and `message`
    /// is what the user said when denying it (`denied` only).
    pub async fn agent_asked(&self, asked: crate::AgentAsked) -> Result<()> {
        crate::agents::send_asked(&self.shared, asked)
    }

    /// Phone: the last catalog `peer` sent this session, if it had agents.
    pub fn agent_catalog(&self, peer: DeviceId) -> Option<crate::AgentCatalog> {
        self.shared.agents.peer_catalog(&peer)
    }

    /// Phone: whether `peer` takes a denial with the user's words
    /// (`agent.say_why`), as it last said.
    pub fn agent_can_say_why(&self, peer: DeviceId) -> bool {
        crate::agents::can_say_why(&self.shared, &peer)
    }

    /// Phone: whether `peer` and this phone both offer `agent.control`
    /// (models, plan mode, the queue, questions, images, files, commands and
    /// drafts, `docs/protocol/agents.md` §5).
    pub fn agent_can_control(&self, peer: DeviceId) -> bool {
        crate::agents::can_control(&self.shared, &peer)
    }

    /// Phone: `peer`'s threads, newest first.
    pub async fn agent_threads(&self, peer: DeviceId) -> Result<Vec<crate::AgentThread>> {
        crate::agents::threads(&self.shared, peer).await
    }

    /// Phone: starts a thread on `peer`.
    pub async fn agent_start(&self, peer: DeviceId, start: crate::AgentStart) -> Result<crate::AgentThread> {
        crate::agents::start(&self.shared, peer, start).await
    }

    /// Phone: sends a follow-up to a thread that isn't running.
    pub async fn agent_send(&self, peer: DeviceId, thread: String, text: String) -> Result<()> {
        let body = crate::agents::AgentSend { thread, text, ..Default::default() };
        crate::agents::send(&self.shared, peer, body).await
    }

    /// Phone: sends a message to a thread, with what §5 adds: `dispatch`
    /// (steer or queue while a turn runs) and images sent first with
    /// [`agent_image_send`](Self::agent_image_send). Those need
    /// `agent.control` on both sides (`Unsupported` otherwise, and nothing
    /// is sent). It reaches the thread through its queue when the PC queued
    /// it: the thread's next state says so.
    pub async fn agent_send_with(&self, peer: DeviceId, send: crate::agents::AgentSend) -> Result<()> {
        crate::agents::send(&self.shared, peer, send).await
    }

    /// Phone: stops a thread's running turn.
    pub async fn agent_cancel(&self, peer: DeviceId, thread: String) -> Result<()> {
        crate::agents::cancel(&self.shared, peer, thread).await
    }

    /// Phone: a page of a thread's items, the newest `limit` (at most 200) or
    /// the ones before `before`. Older PCs send at most 50.
    pub async fn agent_read(
        &self,
        peer: DeviceId,
        thread: String,
        before: Option<u64>,
        limit: u32,
    ) -> Result<crate::AgentItems> {
        crate::agents::read(&self.shared, peer, thread, before, limit, false).await
    }

    /// Phone: a thread's newest exchanges, or the ones before `before`: your
    /// messages and the answers, with the steps between them left out
    /// (`left_out`; [`agent_read`](Self::agent_read) reads those). A PC
    /// before 0.1.47 sends its newest 50 items instead.
    pub async fn agent_read_whole(
        &self,
        peer: DeviceId,
        thread: String,
        before: Option<u64>,
    ) -> Result<crate::AgentItems> {
        crate::agents::read(&self.shared, peer, thread, before, OLDER_PAGE, true).await
    }

    /// Phone: the one thread whose text this phone shows (`None`: none).
    pub async fn agent_watch(&self, peer: DeviceId, thread: Option<String>) -> Result<()> {
        crate::agents::watch(&self.shared, peer, thread).await
    }

    /// Phone: answers an ask, this time only. `message` goes with a denial
    /// only, to a PC that offers `agent.say_why` ([`agent_can_say_why`](Self::agent_can_say_why)):
    /// `Unsupported` otherwise, and the ask still waits.
    pub async fn agent_answer(
        &self,
        peer: DeviceId,
        token: String,
        allow: bool,
        message: Option<String>,
    ) -> Result<()> {
        crate::agents::answer_ask(&self.shared, peer, token, allow, message).await
    }

    /// PC: a session started on this PC outside G7 Link appeared or changed
    /// (`session`), or left the list (`removed`, its id), for the phones with
    /// both `agents` and `agent_sessions` on (`docs/protocol/agents.md` §3).
    /// A session's changes go at most once per 2 s (the newest is kept); its
    /// folder goes as a name, never a path.
    pub async fn agent_session(
        &self,
        session: Option<crate::AgentSession>,
        removed: Option<String>,
    ) -> Result<()> {
        crate::agents::send_session(&self.shared, crate::agents::AgentSessionEvent { session, removed })
    }

    /// PC: an item of a session was added or updated; only a phone watching
    /// that session gets it.
    pub async fn agent_session_item(&self, session: String, item: crate::AgentItem) -> Result<()> {
        crate::agents::send_session_item(&self.shared, session, item)
    }

    /// Phone: the sessions started on `peer` outside G7 Link (at most 50).
    /// `Denied` while either toggle is off there.
    pub async fn agent_sessions(&self, peer: DeviceId) -> Result<Vec<crate::AgentSession>> {
        crate::agents::sessions(&self.shared, peer).await
    }

    /// Phone: a page of a session's items, the newest `limit` (at most 200) or
    /// the ones before `before`. Their `seq`s grow but aren't consecutive.
    pub async fn agent_session_read(
        &self,
        peer: DeviceId,
        session: String,
        before: Option<u64>,
        limit: u32,
    ) -> Result<crate::AgentSessionItems> {
        crate::agents::session_read(&self.shared, peer, session, before, limit, false).await
    }

    /// Phone: a session's newest exchanges, or the ones before `before`, as
    /// [`agent_read_whole`](Self::agent_read_whole).
    pub async fn agent_session_read_whole(
        &self,
        peer: DeviceId,
        session: String,
        before: Option<u64>,
    ) -> Result<crate::AgentSessionItems> {
        crate::agents::session_read(&self.shared, peer, session, before, OLDER_PAGE, true).await
    }

    /// Phone: the one session whose items this phone shows (`None`: none).
    pub async fn agent_session_watch(&self, peer: DeviceId, session: Option<String>) -> Result<()> {
        crate::agents::session_watch(&self.shared, peer, session).await
    }

    /// Phone: makes a session a thread started by this phone.
    pub async fn agent_session_continue(
        &self,
        peer: DeviceId,
        session: String,
    ) -> Result<crate::AgentThread> {
        crate::agents::session_continue(&self.shared, peer, session).await
    }

    /// Phone: a thread (`thread`) or a session (`session`) of `peer` as
    /// Markdown to share or save, at most 2 MiB, on a stream of its own
    /// (`docs/protocol/agents.md` §4). Exactly one of the two; a session
    /// needs `agent_sessions` on there too. Kept in memory only.
    pub async fn agent_export(
        &self,
        peer: DeviceId,
        thread: Option<String>,
        session: Option<String>,
    ) -> Result<crate::AgentExport> {
        crate::agents::export(&self.shared, peer, crate::agents::AgentExportRequest { thread, session }).await
    }

    /// [`agent_export`](Self::agent_export) without checking the request
    /// here, so tests can see what a PC refuses.
    #[doc(hidden)]
    pub async fn debug_agent_export(
        &self,
        peer: DeviceId,
        request: crate::agents::AgentExportRequest,
    ) -> Result<crate::AgentExport> {
        crate::agents::export_unchecked(&self.shared, peer, request).await
    }

    // ---- Agents: control (docs/protocol/agents.md §5) ----
    //
    // Each needs `agent.control` on both sides: `Unsupported` otherwise,
    // without sending anything.

    /// PC: an agent asks the user something; every phone that gets §5 is
    /// told, a secret question without its asks (and a phone's answer to it
    /// is refused from then on).
    pub async fn agent_question(&self, question: crate::agents::AgentQuestion) -> Result<()> {
        crate::agents::send_question(&self.shared, question)
    }

    /// PC: a question ended (`outcome`: `answered`, `dismissed`, `expired`
    /// or `cancelled`); `by_name` names the device that answered.
    pub async fn agent_questioned(&self, questioned: crate::agents::AgentQuestioned) -> Result<()> {
        crate::agents::send_questioned(&self.shared, questioned)
    }

    /// PC: draft `key` changed (now `rev`); every phone that gets §5 but
    /// `except` (the one that changed it, if a phone did) is told.
    pub async fn agent_draft(&self, key: String, rev: u64, except: Option<DeviceId>) -> Result<()> {
        crate::agents::send_draft(&self.shared, key, rev, except)
    }

    /// Phone: changes a thread's model, effort or mode for its next turn
    /// (any mode the agent offers); the thread as it is now.
    pub async fn agent_configure(
        &self,
        peer: DeviceId,
        configure: crate::agents::AgentConfigure,
    ) -> Result<crate::AgentThread> {
        crate::agents::configure(&self.shared, peer, configure).await
    }

    /// Phone: edits, removes or sends now one queued message.
    pub async fn agent_queue(&self, peer: DeviceId, change: crate::agents::AgentQueueChange) -> Result<()> {
        crate::agents::queue(&self.shared, peer, change).await
    }

    /// Phone: answers a question (one answer per ask), or dismisses it. A
    /// secret question is answered on the PC only (`Denied`).
    pub async fn agent_reply(&self, peer: DeviceId, reply: crate::agents::AgentQuestionReply) -> Result<()> {
        crate::agents::reply(&self.shared, peer, reply).await
    }

    /// Phone: implements the thread's newest proposed plan (`item`) in
    /// `mode` (any of the agent's modes but `plan`); `None`: the mode the
    /// folder remembers for the agent, else `ask`.
    pub async fn agent_implement(
        &self,
        peer: DeviceId,
        thread: String,
        item: String,
        mode: Option<String>,
    ) -> Result<()> {
        crate::agents::implement(&self.shared, peer, crate::agents::AgentImplement { thread, item, mode })
            .await
    }

    /// Phone: files of a thread's folder (or a folder) matching `query`, for `@`.
    pub async fn agent_files(
        &self,
        peer: DeviceId,
        request: crate::agents::AgentFilesRequest,
    ) -> Result<crate::agents::AgentFiles> {
        crate::agents::files(&self.shared, peer, request).await
    }

    /// Phone: the slash commands `agent` offers in `folder`.
    pub async fn agent_commands(
        &self,
        peer: DeviceId,
        agent: String,
        folder: String,
    ) -> Result<Vec<crate::agents::AgentCommand>> {
        crate::agents::commands(&self.shared, peer, crate::agents::AgentCommandsRequest { agent, folder })
            .await
    }

    /// Phone: draft `key` (a thread id, or `new:` and a folder id), if there is one.
    pub async fn agent_draft_get(
        &self,
        peer: DeviceId,
        key: String,
    ) -> Result<Option<crate::agents::AgentDraft>> {
        crate::agents::draft_get(&self.shared, peer, key).await
    }

    /// Phone: stores a draft when `rev` is still its `rev` (0 for a new
    /// one); otherwise the reply's `conflict` is the draft as it is.
    pub async fn agent_draft_set(
        &self,
        peer: DeviceId,
        set: crate::agents::AgentDraftSet,
    ) -> Result<crate::agents::AgentDraftSaved> {
        crate::agents::draft_set(&self.shared, peer, set).await
    }

    /// Phone: sends one image (at most 10 MiB) for a message, on a stream
    /// of its own; one at a time (`BUSY` while another runs). Its id goes in
    /// the message.
    pub async fn agent_image_send(
        &self,
        peer: DeviceId,
        name: String,
        bytes: Vec<u8>,
    ) -> Result<crate::agents::AgentImage> {
        crate::agents::image_send(&self.shared, peer, name, bytes).await
    }

    /// [`agent_image_send`](Self::agent_image_send) with a meta that needn't
    /// match the bytes, so tests can see what a PC refuses.
    #[doc(hidden)]
    pub async fn debug_agent_image_send(
        &self,
        peer: DeviceId,
        meta: crate::agents::AgentImageMeta,
        bytes: Vec<u8>,
    ) -> Result<crate::agents::AgentImage> {
        crate::agents::image_send_unchecked(&self.shared, peer, meta, bytes).await
    }

    /// Phone: a JPEG of image `id`, at most 150 KiB, no larger than `max` px
    /// a side (64 to 1024; 512 when `None`).
    pub async fn agent_image_thumb(&self, peer: DeviceId, id: String, max: Option<u32>) -> Result<Vec<u8>> {
        crate::agents::image_thumb(&self.shared, peer, id, max).await
    }

    /// Sends an `agent.*` request as is, without the checks the methods
    /// above make, so tests can see what a PC refuses.
    #[doc(hidden)]
    pub async fn debug_agent_request<T: serde::Serialize>(
        &self,
        peer: DeviceId,
        t: &str,
        body: &T,
    ) -> Result<()> {
        crate::agents::raw(&self.shared, peer, t, body).await
    }

    /// Asks a paired PC to run the action bound to `tile` (`deck.press`).
    pub async fn deck_press(&self, peer: DeviceId, tile: String) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::deck::press(&self.shared, &session, tile).await
    }

    /// Asks a paired PC to change its master speaker volume (`0..=100`) and/or
    /// mute state (`pc.audio.set`).
    pub async fn set_pc_audio(&self, peer: DeviceId, volume: Option<u8>, muted: Option<bool>) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::deck::set_pc_audio(&self.shared, &session, volume, muted).await
    }

    /// Asks a paired PC to make one of its `output_devices` (by `id`) its
    /// default audio output (`pc.audio.set { output }`).
    pub async fn set_pc_audio_output(&self, peer: DeviceId, output: String) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::deck::set_pc_audio_output(&self.shared, &session, output).await
    }
}
