// SPDX-License-Identifier: MPL-2.0
//! The phone's side: the requests it sends to a PC, checked before they go.

use std::{sync::Arc, time::Duration};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode, ProtocolError,
    messages::{
        AgentAnswer, AgentCancel, AgentCommand, AgentCommands, AgentCommandsRequest, AgentConfigure,
        AgentDraft, AgentDraftReply, AgentDraftRequest, AgentDraftSaved, AgentDraftSet, AgentExportMeta,
        AgentExportRequest, AgentFiles, AgentFilesRequest, AgentImage, AgentImageMeta, AgentImageThumb,
        AgentImageThumbMeta, AgentImplement, AgentItems, AgentQuestionReply, AgentQueueChange, AgentRead,
        AgentSend, AgentSent, AgentSession, AgentSessionContinue, AgentSessionItems, AgentSessionRead,
        AgentSessionWatch, AgentSessions, AgentStart, AgentThread, AgentThreads, AgentWatch, StreamHeader,
        agent, agent_export, agent_image, clean_agent_export, clean_deny_message, clean_image_name, is_jpeg,
        types,
    },
    read_frame, write_frame,
};
use iroh::endpoint::RecvStream;

use super::{EXPORT_SEND, EXPORT_WAIT, IMAGE_SEND, IMAGE_WAIT, PeerOffers, platform_reply::AgentExport};
use crate::{Error, Result, events::NodeEvent, node::Shared, session::Session};

/// How long a phone waits for a PC's answer: longer than the PC gives its
/// host ([`PLATFORM_LIMIT`]), so the PC's own refusal arrives first.
const AGENT_WAIT: Duration = Duration::from_secs(20);

/// A PC's error reply as the core's error. `BUSY` is the generic failure
/// here (`Error::Protocol` starting with `BUSY`), not `Denied`: `Denied`
/// means the toggle is off.
pub(crate) fn reply_error(err: ProtocolError) -> Error {
    match err {
        ProtocolError::Remote { code: ErrorCode::Busy, msg } => Error::Protocol(format!("BUSY: {msg}")),
        other => other.into(),
    }
}

async fn request<T: serde::de::DeserializeOwned>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: Envelope,
) -> Result<T> {
    request_of(shared, peer, env, agent::HOST).await
}

async fn request_paged<T>(shared: &Arc<Shared>, peer: DeviceId, env: Envelope) -> Result<T>
where
    T: g7link_protocol::lanes::Paged + serde::de::DeserializeOwned + Send + 'static,
{
    request_paged_of(shared, peer, env, agent::HOST).await
}

/// The session with `peer` for a request it must offer `cap` for.
pub(crate) fn session_offering(shared: &Arc<Shared>, peer: &DeviceId, cap: &str) -> Result<Arc<Session>> {
    let session = shared.session(peer).ok_or(Error::Offline)?;
    if !shared.peer_offers_cap(peer, cap) {
        return Err(Error::Unsupported);
    }
    Ok(session)
}

/// A request to `peer`, which must offer `cap`: the body of its `ok`.
pub(crate) async fn request_of<T: serde::de::DeserializeOwned>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: Envelope,
    cap: &str,
) -> Result<T> {
    let session = session_offering(shared, &peer, cap)?;
    let reply = session.request(env, AGENT_WAIT).await?;
    reply.expect_body::<T>(types::OK).map_err(reply_error)
}

/// A request to `peer` whose answer is a list that may come in parts.
pub(crate) async fn request_paged_of<T>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: Envelope,
    cap: &str,
) -> Result<T>
where
    T: g7link_protocol::lanes::Paged + serde::de::DeserializeOwned + Send + 'static,
{
    let session = session_offering(shared, &peer, cap)?;
    let op = g7link_protocol::lanes::rpc_of(&env.t).ok_or_else(|| Error::Internal("not an RPC".into()))?;
    let answer = session.rpc(op, env, AGENT_WAIT).await?;
    answer.last.expect(types::OK).map_err(reply_error)?;
    crate::rpc::assemble(answer).await
}

async fn request_ok(shared: &Arc<Shared>, peer: DeviceId, env: Envelope) -> Result<()> {
    request::<g7link_protocol::messages::Empty>(shared, peer, env).await.map(|_| ())
}

pub(crate) fn invalid(what: &str) -> Error {
    Error::Protocol(format!("invalid {what}"))
}

pub(crate) async fn threads(shared: &Arc<Shared>, peer: DeviceId) -> Result<Vec<AgentThread>> {
    let env = Envelope::empty(types::AGENT_THREADS);
    let threads = match request_paged::<AgentThreads>(shared, peer, env).await {
        Ok(reply) if reply.is_valid() => Ok(reply.sanitized().threads),
        Ok(_) => Err(invalid("agent.threads reply")),
        Err(e) => Err(e),
    };
    crate::agent_history::threads_arrived(shared, peer, &threads).await;
    threads
}

/// Phone: `Unsupported` without sending anything when `uses` needs §5 and
/// `peer` or this phone doesn't offer `agent.control`.
fn needs_control(shared: &Shared, peer: &DeviceId, uses: bool) -> Result<()> {
    if uses && !can_control(shared, peer) {
        return Err(Error::Unsupported);
    }
    Ok(())
}

pub(crate) async fn start(shared: &Arc<Shared>, peer: DeviceId, start: AgentStart) -> Result<AgentThread> {
    if !start.is_valid() {
        return Err(invalid("agent.start"));
    }
    needs_control(shared, &peer, start.uses_control())?;
    let env = Envelope::new(types::AGENT_START, &start)?;
    let thread: AgentThread = request(shared, peer, env).await?;
    if !thread.is_valid() {
        return Err(invalid("agent.thread reply"));
    }
    let thread = thread.sanitized().ok_or_else(|| invalid("agent.thread reply"))?;
    crate::agent_history::thread_arrived(shared, peer, &thread).await;
    Ok(thread)
}

pub(crate) async fn send(shared: &Arc<Shared>, peer: DeviceId, body: AgentSend) -> Result<()> {
    if !body.is_valid() {
        return Err(invalid("agent.send"));
    }
    needs_control(shared, &peer, body.uses_control())?;
    request_ok(shared, peer, Envelope::new(types::AGENT_SEND, &body)?).await
}

/// Phone: [`send`], answering whether the PC had already taken a message
/// with the body's `key` (and so sent nothing now).
pub(crate) async fn send_keyed(shared: &Arc<Shared>, peer: DeviceId, body: AgentSend) -> Result<bool> {
    if !body.is_valid() {
        return Err(invalid("agent.send"));
    }
    needs_control(shared, &peer, body.uses_control())?;
    let sent: AgentSent = request(shared, peer, Envelope::new(types::AGENT_SEND, &body)?).await?;
    Ok(sent.duplicate)
}

// ---- Phone side of §5 (`agent.control`) ----

/// A request of §5 to `peer`, which must offer `agent.control` (as must this phone).
async fn control_request<T: serde::de::DeserializeOwned>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: Envelope,
) -> Result<T> {
    needs_control(shared, &peer, true)?;
    request_of(shared, peer, env, agent::CONTROL).await
}

/// Like [`control_request`], for a list that may come in parts.
async fn control_paged<T>(shared: &Arc<Shared>, peer: DeviceId, env: Envelope) -> Result<T>
where
    T: g7link_protocol::lanes::Paged + serde::de::DeserializeOwned + Send + 'static,
{
    needs_control(shared, &peer, true)?;
    request_paged_of(shared, peer, env, agent::CONTROL).await
}

async fn control_ok(shared: &Arc<Shared>, peer: DeviceId, env: Envelope) -> Result<()> {
    control_request::<g7link_protocol::messages::Empty>(shared, peer, env).await.map(|_| ())
}

pub(crate) async fn configure(
    shared: &Arc<Shared>,
    peer: DeviceId,
    body: AgentConfigure,
) -> Result<AgentThread> {
    if !body.is_valid() {
        return Err(invalid("agent.configure"));
    }
    let env = Envelope::new(types::AGENT_CONFIGURE, &body)?;
    let thread: AgentThread = control_request(shared, peer, env).await?;
    if !thread.is_valid() {
        return Err(invalid("agent.thread reply"));
    }
    let thread = thread.sanitized().ok_or_else(|| invalid("agent.thread reply"))?;
    crate::agent_history::thread_arrived(shared, peer, &thread).await;
    Ok(thread)
}

pub(crate) async fn queue(shared: &Arc<Shared>, peer: DeviceId, body: AgentQueueChange) -> Result<()> {
    if !body.is_valid() {
        return Err(invalid("agent.queue"));
    }
    control_ok(shared, peer, Envelope::new(types::AGENT_QUEUE, &body)?).await
}

pub(crate) async fn reply(shared: &Arc<Shared>, peer: DeviceId, body: AgentQuestionReply) -> Result<()> {
    if !body.is_valid() {
        return Err(invalid("agent.reply"));
    }
    control_ok(shared, peer, Envelope::new(types::AGENT_REPLY, &body)?).await
}

pub(crate) async fn implement(shared: &Arc<Shared>, peer: DeviceId, body: AgentImplement) -> Result<()> {
    if !body.is_valid() {
        return Err(invalid("agent.implement"));
    }
    control_ok(shared, peer, Envelope::new(types::AGENT_IMPLEMENT, &body)?).await
}

pub(crate) async fn files(
    shared: &Arc<Shared>,
    peer: DeviceId,
    body: AgentFilesRequest,
) -> Result<AgentFiles> {
    if !body.is_valid() {
        return Err(invalid("agent.files"));
    }
    let env = Envelope::new(types::AGENT_FILES, &body)?;
    let files: AgentFiles = control_paged(shared, peer, env).await?;
    // A hit outside the folder is left out here too, never shown.
    Ok(files.sanitized())
}

pub(crate) async fn commands(
    shared: &Arc<Shared>,
    peer: DeviceId,
    body: AgentCommandsRequest,
) -> Result<Vec<AgentCommand>> {
    if !body.is_valid() {
        return Err(invalid("agent.commands"));
    }
    let env = Envelope::new(types::AGENT_COMMANDS, &body)?;
    let commands: AgentCommands = control_paged(shared, peer, env).await?;
    Ok(commands.sanitized().commands)
}

pub(crate) async fn draft_get(
    shared: &Arc<Shared>,
    peer: DeviceId,
    key: String,
) -> Result<Option<AgentDraft>> {
    let body = AgentDraftRequest { key };
    if !body.is_valid() {
        return Err(invalid("agent.draft.get"));
    }
    let env = Envelope::new(types::AGENT_DRAFT_GET, &body)?;
    let reply: AgentDraftReply = control_request(shared, peer, env).await?;
    Ok(reply.draft.and_then(AgentDraft::sanitized))
}

pub(crate) async fn draft_set(
    shared: &Arc<Shared>,
    peer: DeviceId,
    body: AgentDraftSet,
) -> Result<AgentDraftSaved> {
    if !body.is_valid() {
        return Err(invalid("agent.draft.set"));
    }
    let env = Envelope::new(types::AGENT_DRAFT_SET, &body)?;
    let saved: AgentDraftSaved = control_request(shared, peer, env).await?;
    Ok(saved.sanitized())
}

/// Phone: sends one image for a message on an `agent/image` stream; its id
/// goes in `agent.start` or `agent.send`. The PC decodes it with its own
/// bounded decoder and keeps a re-encoded copy without its metadata.
pub(crate) async fn image_send(
    shared: &Arc<Shared>,
    peer: DeviceId,
    name: String,
    bytes: Vec<u8>,
) -> Result<AgentImage> {
    if !(1..=agent::MAX_IMAGE_BYTES).contains(&bytes.len()) {
        return Err(invalid("agent image"));
    }
    let meta = AgentImageMeta { name: clean_image_name(&name), bytes: bytes.len() as u64 };
    image_send_unchecked(shared, peer, meta, bytes).await
}

/// [`image_send`] with a meta that may not match the bytes, for tests of
/// what the PC refuses.
pub(crate) async fn image_send_unchecked(
    shared: &Arc<Shared>,
    peer: DeviceId,
    meta: AgentImageMeta,
    bytes: Vec<u8>,
) -> Result<AgentImage> {
    needs_control(shared, &peer, true)?;
    let session = shared.session(&peer).ok_or(Error::Offline)?;
    let (mut send, mut recv) = session.open_bi().await?;
    let header = StreamHeader {
        svc: agent_image::SERVICE.into(),
        op: agent_image::OP_UPLOAD.into(),
        v: agent_image::VERSION,
    };
    write_frame(&mut send, &Envelope::new(types::STREAM, &header)?.to_cbor()).await?;
    write_frame(&mut send, &Envelope::new(types::AGENT_IMAGE_META, &meta)?.with_id(1).to_cbor()).await?;
    let go = read_reply(&mut recv, IMAGE_WAIT).await?;
    go.expect(types::OK).map_err(reply_error)?;
    // A PC that stops reading has said why: its reply follows.
    let _ = tokio::time::timeout(IMAGE_SEND, send.write_all(&bytes)).await;
    let _ = send.finish();
    let reply = read_reply(&mut recv, IMAGE_SEND).await?;
    let image: AgentImage = reply.expect_body(types::AGENT_IMAGE).map_err(reply_error)?;
    if !image.is_valid() {
        return Err(invalid("agent.image reply"));
    }
    image.sanitized().ok_or_else(|| invalid("agent.image reply"))
}

/// The next frame on `recv` as an envelope, waiting at most `wait`.
async fn read_reply(recv: &mut RecvStream, wait: Duration) -> Result<Envelope> {
    match tokio::time::timeout(wait, read_frame(recv)).await {
        Ok(Ok(Some(bytes))) => Ok(Envelope::from_cbor(&bytes)?),
        Ok(Ok(None)) => Err(Error::Offline),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(Error::Timeout),
    }
}

/// Phone: a JPEG of image `id` of `peer`, no larger than `max` px a side, on
/// an `agent/thumb` stream; refused before it's read when it's over
/// [`agent::MAX_THUMB_BYTES`].
pub(crate) async fn image_thumb(
    shared: &Arc<Shared>,
    peer: DeviceId,
    id: String,
    max: Option<u32>,
) -> Result<Vec<u8>> {
    let body = AgentImageThumb { id, max };
    if !body.is_valid() {
        return Err(invalid("agent.image.thumb"));
    }
    needs_control(shared, &peer, true)?;
    let session = shared.session(&peer).ok_or(Error::Offline)?;
    let (mut send, mut recv) = session.open_bi().await?;
    let header = StreamHeader {
        svc: agent_image::SERVICE.into(),
        op: agent_image::OP_THUMB.into(),
        v: agent_image::VERSION,
    };
    write_frame(&mut send, &Envelope::new(types::STREAM, &header)?.to_cbor()).await?;
    write_frame(&mut send, &Envelope::new(types::AGENT_IMAGE_THUMB, &body)?.with_id(1).to_cbor()).await?;
    let _ = send.finish();
    let reply = read_reply(&mut recv, IMAGE_WAIT).await?;
    let meta: AgentImageThumbMeta = reply.expect_body(types::AGENT_IMAGE_THUMB_META).map_err(reply_error)?;
    let Some(length) = usize::try_from(meta.length).ok().filter(|_| meta.is_valid()) else {
        return Err(invalid("agent.image.thumb.meta"));
    };
    let mut data = vec![0u8; length];
    tokio::time::timeout(IMAGE_SEND, recv.read_exact(&mut data))
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|e| Error::Network(e.to_string()))?;
    if !is_jpeg(&data) {
        return Err(invalid("agent thumbnail"));
    }
    Ok(data)
}

pub(crate) async fn cancel(shared: &Arc<Shared>, peer: DeviceId, thread: String) -> Result<()> {
    let body = AgentCancel { thread };
    if !body.is_valid() {
        return Err(invalid("agent.cancel"));
    }
    request_ok(shared, peer, Envelope::new(types::AGENT_CANCEL, &body)?).await
}

pub(crate) async fn read(
    shared: &Arc<Shared>,
    peer: DeviceId,
    thread: String,
    before: Option<u64>,
    limit: u32,
    whole: bool,
) -> Result<AgentItems> {
    let limit = Some(limit.clamp(1, agent::MAX_PAGE_ITEMS as u32));
    let body = AgentRead { thread, before, limit, whole };
    if !body.is_valid() {
        return Err(invalid("agent.read"));
    }
    let opened = body.before.is_none();
    // Steps read to be looked at aren't saved: the page left them out.
    let saved = whole || opened;
    let items: AgentItems = request_paged(shared, peer, Envelope::new(types::AGENT_READ, &body)?).await?;
    if !items.is_valid() {
        return Err(invalid("agent.items reply"));
    }
    let items = items.sanitized().ok_or_else(|| invalid("agent.items reply"))?;
    if saved {
        crate::agent_history::page_arrived(shared, peer, &items, opened).await;
    }
    Ok(items)
}

pub(crate) async fn watch(shared: &Arc<Shared>, peer: DeviceId, thread: Option<String>) -> Result<()> {
    let body = AgentWatch { thread };
    if !body.is_valid() {
        return Err(invalid("agent.watch"));
    }
    request_ok(shared, peer, Envelope::new(types::AGENT_WATCH, &body)?).await
}

/// Phone: answers an ask. A `message` goes with a denial only, and only to
/// a PC that offers `agent.say_why` (`Unsupported` otherwise, and nothing is
/// sent: the request still waits).
pub(crate) async fn answer_ask(
    shared: &Arc<Shared>,
    peer: DeviceId,
    token: String,
    allow: bool,
    message: Option<String>,
) -> Result<()> {
    let decision = if allow { agent::decision::ALLOW } else { agent::decision::DENY };
    let message = match message {
        None => None,
        Some(message) if allow || message.len() > agent::MAX_DENY_MESSAGE_BYTES => {
            return Err(invalid("agent.answer"));
        }
        Some(message) => Some(clean_deny_message(&message).ok_or_else(|| invalid("agent.answer"))?),
    };
    if message.is_some() && !shared.peer_offers(&peer, agent::SAY_WHY) {
        return Err(Error::Unsupported);
    }
    let body = AgentAnswer { token, decision: decision.into(), scope: None, message };
    if !body.is_valid() {
        return Err(invalid("agent.answer"));
    }
    request_ok(shared, peer, Envelope::new(types::AGENT_ANSWER, &body)?).await
}

/// Phone: whether `peer` takes a denial with a message (`agent.say_why`).
pub(crate) fn can_say_why(shared: &Shared, peer: &DeviceId) -> bool {
    shared.peer_offers(peer, agent::SAY_WHY)
}

/// Phone: whether `peer` and this phone both offer `agent.control` (§5).
pub(crate) fn can_control(shared: &Shared, peer: &DeviceId) -> bool {
    shared.we_offer(agent::CONTROL) && shared.peer_offers(peer, agent::CONTROL)
}

/// Phone: what `peer` offers on top of `agent.host`, as it last said.
pub(super) fn peer_offers_now(shared: &Shared, peer: &DeviceId) -> PeerOffers {
    PeerOffers { say_why: can_say_why(shared, peer), control: can_control(shared, peer) }
}

/// Phone: `peer` said what it offers again. When whether it takes a denial
/// with a message, or §5, changed, its catalog is told again with the news.
pub(crate) fn peer_caps_changed(shared: &Shared, peer: &DeviceId) {
    let offers = peer_offers_now(shared, peer);
    let catalog = {
        let mut inner = shared.agents.lock();
        match inner.peer_catalogs.get_mut(peer) {
            Some((catalog, said)) if *said != offers => {
                *said = offers;
                catalog.clone()
            }
            _ => return,
        }
    };
    shared.emit(NodeEvent::AgentCatalog {
        device: *peer,
        catalog: Some(catalog),
        can_say_why: offers.say_why,
        can_control: offers.control,
    });
}

/// Phone: the sessions started on `peer` outside G7 Link.
pub(crate) async fn sessions(shared: &Arc<Shared>, peer: DeviceId) -> Result<Vec<AgentSession>> {
    let env = Envelope::empty(types::AGENT_SESSIONS);
    let reply: AgentSessions = request_paged_of(shared, peer, env, agent::SESSIONS).await?;
    if !reply.is_valid() {
        return Err(invalid("agent.sessions reply"));
    }
    Ok(reply.sanitized().sessions)
}

pub(crate) async fn session_read(
    shared: &Arc<Shared>,
    peer: DeviceId,
    session: String,
    before: Option<u64>,
    limit: u32,
    whole: bool,
) -> Result<AgentSessionItems> {
    let limit = Some(limit.clamp(1, agent::MAX_PAGE_ITEMS as u32));
    let body = AgentSessionRead { session, before, limit, whole };
    if !body.is_valid() {
        return Err(invalid("agent.session.read"));
    }
    let env = Envelope::new(types::AGENT_SESSION_READ, &body)?;
    let items: AgentSessionItems = request_paged_of(shared, peer, env, agent::SESSIONS).await?;
    if !items.is_valid() {
        return Err(invalid("agent.session.items reply"));
    }
    items.sanitized().ok_or_else(|| invalid("agent.session.items reply"))
}

pub(crate) async fn session_watch(
    shared: &Arc<Shared>,
    peer: DeviceId,
    session: Option<String>,
) -> Result<()> {
    let body = AgentSessionWatch { session };
    if !body.is_valid() {
        return Err(invalid("agent.session.watch"));
    }
    let env = Envelope::new(types::AGENT_SESSION_WATCH, &body)?;
    request_of::<g7link_protocol::messages::Empty>(shared, peer, env, agent::SESSIONS).await.map(|_| ())
}

pub(crate) async fn session_continue(
    shared: &Arc<Shared>,
    peer: DeviceId,
    session: String,
) -> Result<AgentThread> {
    let body = AgentSessionContinue { session };
    if !body.is_valid() {
        return Err(invalid("agent.session.continue"));
    }
    let env = Envelope::new(types::AGENT_SESSION_CONTINUE, &body)?;
    let thread: AgentThread = request_of(shared, peer, env, agent::SESSIONS).await?;
    if !thread.is_valid() {
        return Err(invalid("agent.thread reply"));
    }
    thread.sanitized().ok_or_else(|| invalid("agent.thread reply"))
}

/// Phone: a thread or a session of `peer` as Markdown, on a stream of its
/// own (`docs/protocol/agents.md` §4). A meta over the limits is refused
/// before the text is read.
pub(crate) async fn export(
    shared: &Arc<Shared>,
    peer: DeviceId,
    request: AgentExportRequest,
) -> Result<AgentExport> {
    if !request.is_valid() {
        return Err(invalid("agent.export"));
    }
    export_unchecked(shared, peer, request).await
}

/// [`export`] without checking the request here, for tests of what the PC refuses.
pub(crate) async fn export_unchecked(
    shared: &Arc<Shared>,
    peer: DeviceId,
    request: AgentExportRequest,
) -> Result<AgentExport> {
    let session = shared.session(&peer).ok_or(Error::Offline)?;
    let cap = if request.is_session() { agent::SESSIONS } else { agent::HOST };
    if !shared.store.get_peer(&peer)?.is_some_and(|p| p.caps.contains(cap)) {
        return Err(Error::Unsupported);
    }
    let (mut send, mut recv) = session.open_bi().await?;
    let header = StreamHeader {
        svc: agent_export::SERVICE.into(),
        op: agent_export::OP.into(),
        v: agent_export::VERSION,
    };
    write_frame(&mut send, &Envelope::new(types::STREAM, &header)?.to_cbor()).await?;
    write_frame(&mut send, &Envelope::new(types::AGENT_EXPORT, &request)?.with_id(1).to_cbor()).await?;
    let _ = send.finish();
    let reply = match tokio::time::timeout(EXPORT_WAIT, read_frame(&mut recv)).await {
        Ok(Ok(Some(bytes))) => Envelope::from_cbor(&bytes)?,
        Ok(Ok(None)) => return Err(Error::Offline),
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => return Err(Error::Timeout),
    };
    let meta: AgentExportMeta = reply.expect_body(types::AGENT_EXPORT_META).map_err(reply_error)?;
    let Some(length) = usize::try_from(meta.length).ok().filter(|_| meta.is_valid()) else {
        return Err(invalid("agent.export.meta"));
    };
    let mut data = vec![0u8; length];
    tokio::time::timeout(EXPORT_SEND, recv.read_exact(&mut data))
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|e| Error::Network(e.to_string()))?;
    let text = String::from_utf8(data).map_err(|_| invalid("agent export text"))?;
    let (text, cut) = clean_agent_export(text);
    Ok(AgentExport { text, truncated: meta.truncated || cut, file_name: meta.file_name })
}

/// Sends `body` as `t` to `peer` without checking it here, for tests of
/// what the PC refuses. A reply other than an error is `Ok`.
pub(crate) async fn raw<T: serde::Serialize>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    t: &str,
    body: &T,
) -> Result<()> {
    let session = shared.session(&peer).ok_or(Error::Offline)?;
    let reply = session.request(Envelope::new(t, body)?, AGENT_WAIT).await?;
    if reply.t == types::ERROR {
        reply.expect(types::OK).map_err(reply_error)?;
    }
    Ok(())
}
