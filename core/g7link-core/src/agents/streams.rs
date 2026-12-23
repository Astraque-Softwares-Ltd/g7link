// SPDX-License-Identifier: MPL-2.0
//! The PC's end of the streams of their own: an export, an image, a thumbnail.

use std::sync::Arc;

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        AgentExportMeta, AgentExportRequest, AgentImageMeta, AgentImageThumb, AgentImageThumbMeta, agent,
        clean_image_name, is_jpeg, types,
    },
    read_frame, write_frame,
};
use iroh::endpoint::{RecvStream, SendStream};

use super::{
    EXPORT_SEND, EXPORT_WAIT, IMAGE_SEND, IMAGE_WAIT, PLATFORM_LIMIT,
    platform_reply::{AgentExport, AgentFailure, AgentReply},
    platform_request::AgentRequest,
    serve::{ask_platform, control_refusal, failure_message, refusal},
};
use crate::node::Shared;

/// What one read of an image's bytes takes at most.
const IMAGE_CHUNK: usize = 64 * 1024;

/// PC: `peer`'s image upload, while it runs; it ends when this goes.
struct Upload {
    shared: Arc<Shared>,
    peer: DeviceId,
}

impl Upload {
    /// `None` while `peer` has one running.
    fn begin(shared: &Arc<Shared>, peer: DeviceId) -> Option<Self> {
        shared.agents.lock().uploading.insert(peer).then(|| Self { shared: shared.clone(), peer })
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        self.shared.agents.lock().uploading.remove(&self.peer);
    }
}

/// PC: the export `env` asks for, if `peer` may have it: the error reply otherwise.
async fn export_for(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: &Envelope,
) -> std::result::Result<AgentExport, Envelope> {
    let body = env.expect_body::<AgentExportRequest>(types::AGENT_EXPORT).ok();
    if let Some(refused) = refusal(shared, peer, body.as_ref().is_some_and(AgentExportRequest::is_session)) {
        return Err(refused);
    }
    let Some(body) = body.filter(AgentExportRequest::is_valid) else {
        return Err(Envelope::error(ErrorCode::BadMessage, "invalid agent.export"));
    };
    let request = AgentRequest::Export { thread: body.thread, session: body.session };
    let platform = shared.platform.clone();
    let task = tokio::task::spawn_blocking(move || platform.agent_request(&peer, request));
    let reply = match tokio::time::timeout(PLATFORM_LIMIT, task).await {
        Ok(Ok(reply)) => reply,
        Ok(Err(_)) | Err(_) => {
            tracing::warn!(peer = %peer.short(), "the agent host didn't answer an export");
            Err(AgentFailure::Internal)
        }
    };
    match reply {
        Ok(AgentReply::Export(export)) => Ok(export.sanitized()),
        Ok(_) => Err(AgentFailure::Internal.reply("the host answered something else")),
        Err(failure) => Err(failure.reply(failure_message(failure))),
    }
}

/// PC: the `agent/export` stream (its header already read): one thread or
/// session as Markdown (`docs/protocol/agents.md` §4).
pub(crate) async fn serve_export(
    shared: Arc<Shared>,
    peer: DeviceId,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Ok(Ok(Some(bytes))) = tokio::time::timeout(EXPORT_WAIT, read_frame(&mut recv)).await else {
        return;
    };
    let Ok(env) = Envelope::from_cbor(&bytes) else { return };
    let export = match export_for(&shared, peer, &env).await {
        Ok(export) => export,
        Err(reply) => {
            let _ = write_frame(&mut send, &reply.reply_to(env.id).to_cbor()).await;
            let _ = send.finish();
            return;
        }
    };
    let meta = AgentExportMeta {
        length: export.text.len() as u64,
        truncated: export.truncated,
        file_name: export.file_name,
    };
    let Ok(reply) = Envelope::new(types::AGENT_EXPORT_META, &meta).map(|e| e.reply_to(env.id)) else {
        return;
    };
    let sent = tokio::time::timeout(EXPORT_SEND, async {
        write_frame(&mut send, &reply.to_cbor()).await.is_ok()
            && send.write_all(export.text.as_bytes()).await.is_ok()
    })
    .await;
    if sent == Ok(true) {
        let _ = send.finish();
    }
}

/// Writes `reply` (an answer to request `id`) and ends the stream.
async fn end_with(send: &mut SendStream, reply: Envelope, id: Option<u64>) {
    let _ = write_frame(send, &reply.reply_to(id).to_cbor()).await;
    let _ = send.finish();
}

/// What `peer` may not do on an image stream, if anything: the toggle, and
/// `agent.control` on both sides.
fn image_refusal(shared: &Arc<Shared>, peer: DeviceId) -> Option<Envelope> {
    refusal(shared, peer, false).or_else(|| control_refusal(shared, &peer))
}

/// Reads exactly `length` bytes of an image from `recv`, then its end. `Err`
/// with the reply when more come than were announced, or the stream fails
/// or stalls (then `None`: nothing to say).
async fn read_image(recv: &mut RecvStream, length: usize) -> std::result::Result<Vec<u8>, Option<Envelope>> {
    let read = async {
        let mut data = Vec::with_capacity(length);
        loop {
            match recv.read_chunk(IMAGE_CHUNK).await {
                Ok(Some(chunk)) => {
                    if data.len() + chunk.len() > length {
                        return Err(Some(Envelope::error(
                            ErrorCode::BadMessage,
                            "more bytes than agent.image.meta said",
                        )));
                    }
                    data.extend_from_slice(&chunk);
                }
                Ok(None) if data.len() == length => return Ok(data),
                Ok(None) | Err(_) => return Err(None),
            }
        }
    };
    tokio::time::timeout(IMAGE_SEND, read).await.unwrap_or(Err(None))
}

/// PC: the `agent/image` stream (its header already read): one image a
/// phone sends for a message (`docs/protocol/agents.md` §5.3). One at a
/// time per phone; the bytes go to the platform only when exactly as many
/// came as announced.
pub(crate) async fn serve_image(
    shared: Arc<Shared>,
    peer: DeviceId,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Ok(Ok(Some(bytes))) = tokio::time::timeout(IMAGE_WAIT, read_frame(&mut recv)).await else {
        return;
    };
    let Ok(env) = Envelope::from_cbor(&bytes) else { return };
    if let Some(refused) = image_refusal(&shared, peer) {
        return end_with(&mut send, refused, env.id).await;
    }
    let meta =
        env.expect_body::<AgentImageMeta>(types::AGENT_IMAGE_META).ok().filter(AgentImageMeta::is_valid);
    let Some((meta, length)) = meta.and_then(|m| usize::try_from(m.bytes).ok().map(|length| (m, length)))
    else {
        return end_with(
            &mut send,
            Envelope::error(ErrorCode::BadMessage, "invalid agent.image.meta"),
            env.id,
        )
        .await;
    };
    let Some(_upload) = Upload::begin(&shared, peer) else {
        return end_with(&mut send, Envelope::error(ErrorCode::Busy, "one image at a time"), env.id).await;
    };
    if write_frame(&mut send, &Envelope::empty(types::OK).reply_to(env.id).to_cbor()).await.is_err() {
        return;
    }
    let data = match read_image(&mut recv, length).await {
        Ok(data) => data,
        Err(Some(reply)) => return end_with(&mut send, reply, env.id).await,
        Err(None) => return,
    };
    let request = AgentRequest::ImageAdd { name: clean_image_name(&meta.name), bytes: data };
    let reply = match ask_platform(&shared, peer, request).await {
        Ok(AgentReply::Image(image)) => match image.sanitized() {
            Some(image) => Envelope::new(types::AGENT_IMAGE, &image),
            None => Ok(AgentFailure::Internal.reply("the host's answer was malformed")),
        },
        Ok(_) => Ok(AgentFailure::Internal.reply("the host answered something else")),
        Err(failure) => Ok(failure.reply(failure_message(failure))),
    };
    let reply = reply.unwrap_or_else(|_| AgentFailure::Internal.reply("failed"));
    end_with(&mut send, reply, env.id).await;
}

/// PC: the `agent/thumb` stream (its header already read): a JPEG of one
/// image, at most [`agent::MAX_THUMB_BYTES`] (§5.3).
pub(crate) async fn serve_thumb(
    shared: Arc<Shared>,
    peer: DeviceId,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Ok(Ok(Some(bytes))) = tokio::time::timeout(IMAGE_WAIT, read_frame(&mut recv)).await else {
        return;
    };
    let Ok(env) = Envelope::from_cbor(&bytes) else { return };
    if let Some(refused) = image_refusal(&shared, peer) {
        return end_with(&mut send, refused, env.id).await;
    }
    let Some(thumb) =
        env.expect_body::<AgentImageThumb>(types::AGENT_IMAGE_THUMB).ok().filter(AgentImageThumb::is_valid)
    else {
        return end_with(
            &mut send,
            Envelope::error(ErrorCode::BadMessage, "invalid agent.image.thumb"),
            env.id,
        )
        .await;
    };
    let max = thumb.max();
    let jpeg = match ask_platform(&shared, peer, AgentRequest::ImageThumb { id: thumb.id, max }).await {
        Ok(AgentReply::Thumb(jpeg))
            if is_jpeg(&jpeg) && (1..=agent::MAX_THUMB_BYTES).contains(&jpeg.len()) =>
        {
            jpeg
        }
        Ok(AgentReply::Thumb(jpeg)) => {
            tracing::warn!(bytes = jpeg.len(), "a thumbnail isn't one that can be sent");
            return end_with(&mut send, AgentFailure::Internal.reply("can't send that picture"), env.id)
                .await;
        }
        Ok(_) => {
            return end_with(
                &mut send,
                AgentFailure::Internal.reply("the host answered something else"),
                env.id,
            )
            .await;
        }
        Err(failure) => return end_with(&mut send, failure.reply(failure_message(failure)), env.id).await,
    };
    let meta = AgentImageThumbMeta { length: jpeg.len() as u64 };
    let Ok(reply) = Envelope::new(types::AGENT_IMAGE_THUMB_META, &meta).map(|e| e.reply_to(env.id)) else {
        return;
    };
    let sent = tokio::time::timeout(IMAGE_SEND, async {
        write_frame(&mut send, &reply.to_cbor()).await.is_ok() && send.write_all(&jpeg).await.is_ok()
    })
    .await;
    if sent == Ok(true) {
        let _ = send.finish();
    }
}
