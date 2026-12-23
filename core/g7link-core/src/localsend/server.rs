// SPDX-License-Identifier: MPL-2.0
//! The server LocalSend devices talk to: its connections and routes.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

use super::{
    LOCALSEND_DEFAULT_PORT, MulticastDto,
    discovery::{build_our_info_dto, confirm_new_address},
    http::{parse_query, read_http_body, read_http_head, write_http_response},
    peers::{LocalSendPeer, peer_device_id},
    receive::{end_session, handle_prepare_upload, handle_upload},
};
use crate::{node::Shared, transfer::TransferState};

/// What a device says of itself when it registers is a few short strings.
const MAX_REGISTER_BYTES: u64 = 64 * 1024;

pub(super) enum ServerStream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::server::TlsStream<TcpStream>>),
}

impl AsyncRead for ServerStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match &mut *self {
            ServerStream::Plain(s) => std::pin::Pin::new(s).poll_read(cx, buf),
            ServerStream::Tls(s) => std::pin::Pin::new(&mut **s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for ServerStream {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match &mut *self {
            ServerStream::Plain(s) => std::pin::Pin::new(s).poll_write(cx, buf),
            ServerStream::Tls(s) => std::pin::Pin::new(&mut **s).poll_write(cx, buf),
        }
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match &mut *self {
            ServerStream::Plain(s) => std::pin::Pin::new(s).poll_flush(cx),
            ServerStream::Tls(s) => std::pin::Pin::new(&mut **s).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match &mut *self {
            ServerStream::Plain(s) => std::pin::Pin::new(s).poll_shutdown(cx),
            ServerStream::Tls(s) => std::pin::Pin::new(&mut **s).poll_shutdown(cx),
        }
    }
}

pub(super) async fn handle_incoming_connection(
    shared: Arc<Shared>,
    tcp: TcpStream,
    remote_addr: SocketAddr,
    cancel: CancellationToken,
) {
    let mut first = [0u8; 1];
    let peeked = tokio::time::timeout(Duration::from_secs(5), tcp.peek(&mut first)).await;
    let Ok(Ok(1)) = peeked else { return };

    let mut stream = if first[0] == 0x16 {
        let acceptor = TlsAcceptor::from(shared.localsend.server_tls.clone());
        let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(8), acceptor.accept(tcp)).await else {
            return;
        };
        ServerStream::Tls(Box::new(tls))
    } else {
        ServerStream::Plain(tcp)
    };

    let Ok(head) = read_http_head(&mut stream).await else { return };
    let (path, query) = match head.target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (head.target.as_str(), ""),
    };

    match (head.method.as_str(), path) {
        ("GET", "/api/localsend/v2/info" | "/api/localsend/v1/info") => {
            let info = build_our_info_dto(&shared);
            let body = serde_json::to_vec(&info).unwrap_or_default();
            let _ = write_http_response(&mut stream, 200, "OK", Some("application/json"), &body).await;
        }
        ("POST", "/api/localsend/v2/register" | "/api/localsend/v1/register") => {
            if head.content_length.is_some_and(|n| n > MAX_REGISTER_BYTES) {
                let _ = write_http_response(&mut stream, 413, "Payload Too Large", None, &[]).await;
                return;
            }
            let Ok(body) = read_http_body(&mut stream, &head).await else { return };
            if let Ok(dto) = serde_json::from_slice::<MulticastDto>(&body)
                && dto.fingerprint != shared.localsend.identity.fingerprint
                && !dto.alias.trim().is_empty()
            {
                let ip = remote_addr.ip().to_string();
                let port = if dto.port == 0 { LOCALSEND_DEFAULT_PORT } else { dto.port };
                let protocol = if dto.protocol.eq_ignore_ascii_case("http") {
                    "http".to_owned()
                } else {
                    "https".to_owned()
                };
                let peer = LocalSendPeer {
                    id: peer_device_id(&dto.fingerprint, &ip, port),
                    alias: dto.alias,
                    device_model: dto.device_model,
                    device_type: dto.device_type.unwrap_or_else(|| "desktop".into()),
                    fingerprint: dto.fingerprint,
                    ip,
                    port,
                    protocol,
                };
                if shared.localsend.upsert_unverified_peer(&shared, peer.clone()) {
                    confirm_new_address(&shared, peer);
                }
            }
            let info = build_our_info_dto(&shared);
            let resp_body = serde_json::to_vec(&info).unwrap_or_default();
            let _ = write_http_response(&mut stream, 200, "OK", Some("application/json"), &resp_body).await;
        }
        ("POST", "/api/localsend/v2/prepare-upload" | "/api/localsend/v1/prepare-upload") => {
            handle_prepare_upload(&shared, &mut stream, &head, remote_addr, &cancel).await;
        }
        ("POST", "/api/localsend/v2/upload" | "/api/localsend/v1/upload") => {
            handle_upload(&shared, &mut stream, &head, query).await;
        }
        ("POST", "/api/localsend/v2/cancel" | "/api/localsend/v1/cancel") => {
            handle_cancel(&shared, &mut stream, query, remote_addr).await;
        }
        _ => {
            let _ = write_http_response(&mut stream, 404, "Not Found", None, &[]).await;
        }
    }
}

async fn handle_cancel(
    shared: &Arc<Shared>,
    stream: &mut ServerStream,
    query: &str,
    remote_addr: SocketAddr,
) {
    let params = parse_query(query);
    let removed = params.get("sessionId").and_then(|session_id| {
        let mut sessions = shared.localsend.sessions.lock().unwrap_or_else(|e| e.into_inner());
        // Only the sender cancels its session. Anyone else gets the same
        // answer, so it doesn't learn which sessions exist.
        let from_sender = sessions
            .get(session_id)
            .is_some_and(|s| s.lock().unwrap_or_else(|e| e.into_inner()).peer_ip == remote_addr.ip());
        if from_sender { sessions.remove(session_id) } else { None }
    });
    if let Some(session_arc) = removed {
        let shared_ref = shared.clone();
        let _ = tokio::task::spawn_blocking(move || {
            end_session(&shared_ref, &session_arc, TransferState::Cancelled)
        })
        .await;
    }
    let _ = write_http_response(stream, 200, "OK", None, &[]).await;
}
