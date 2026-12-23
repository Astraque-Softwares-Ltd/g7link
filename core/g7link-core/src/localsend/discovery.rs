// SPDX-License-Identifier: MPL-2.0
//! Finding peers: the multicast announcements, the answers to them, and asking
//! an address directly.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::Arc,
};

use g7link_protocol::messages::DeviceInfo;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

use super::{
    InfoDto, LOCALSEND_DEFAULT_PORT, LOCALSEND_MULTICAST_ADDR, LOCALSEND_PROTOCOL_VERSION, MulticastDto,
    client::connect_peer_stream,
    device_kind_str,
    http::{read_http_response, write_http_request},
    peers::{LocalSendPeer, peer_device_id},
};
use crate::{Error, Result, node::Shared};

/// Announces answered at once.
const MAX_ANSWERS: usize = 16;

/// Moves a known peer to the new address it claimed once its certificate
/// there proves the fingerprint. A plain-HTTP peer can't prove it, so stays.
pub(super) fn confirm_new_address(shared: &Arc<Shared>, claimed: LocalSendPeer) {
    if claimed.protocol != "https"
        || !shared.localsend.confirming.lock().unwrap_or_else(|e| e.into_inner()).insert(claimed.id)
    {
        return;
    }
    let shared = shared.clone();
    tokio::spawn(async move {
        let id = claimed.id;
        let expected = Some(claimed.fingerprint.as_str());
        let reached = connect_peer_stream(&shared, &claimed.ip, claimed.port, true, expected).await;
        if reached.is_ok() {
            shared.localsend.upsert_peer(&shared, claimed);
        }
        shared.localsend.confirming.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    });
}

fn build_our_multicast_dto(shared: &Shared, port: u16, announce: bool) -> MulticastDto {
    let device: DeviceInfo = shared.local.read().unwrap_or_else(|e| e.into_inner()).device.clone();
    MulticastDto {
        alias: device.name,
        version: LOCALSEND_PROTOCOL_VERSION.into(),
        device_model: device.model.or_else(|| Some("G7 Link".into())),
        device_type: Some(device_kind_str(device.kind).into()),
        fingerprint: shared.localsend.identity.fingerprint.clone(),
        port,
        protocol: "https".into(),
        download: false,
        announce: Some(announce),
        announcement: Some(announce),
    }
}

pub(super) fn build_our_info_dto(shared: &Shared) -> InfoDto {
    let device: DeviceInfo = shared.local.read().unwrap_or_else(|e| e.into_inner()).device.clone();
    let port = shared.localsend.bound_port();
    InfoDto {
        alias: device.name,
        version: LOCALSEND_PROTOCOL_VERSION.into(),
        device_model: device.model.or_else(|| Some("G7 Link".into())),
        device_type: Some(device_kind_str(device.kind).into()),
        fingerprint: shared.localsend.identity.fingerprint.clone(),
        port: Some(port),
        protocol: Some("https".into()),
        download: false,
    }
}

pub(super) async fn send_multicast_announcement(
    shared: &Shared,
    udp: &UdpSocket,
    bound_port: u16,
    receiving: bool,
) {
    let dto = build_our_multicast_dto(shared, bound_port, receiving);
    let Ok(bytes) = serde_json::to_vec(&dto) else { return };
    let target = SocketAddr::V4(SocketAddrV4::new(LOCALSEND_MULTICAST_ADDR, LOCALSEND_DEFAULT_PORT));
    let _ = udp.send_to(&bytes, target).await;
    if bound_port != LOCALSEND_DEFAULT_PORT && bound_port != 0 {
        let custom_target = SocketAddr::V4(SocketAddrV4::new(LOCALSEND_MULTICAST_ADDR, bound_port));
        let _ = udp.send_to(&bytes, custom_target).await;
        let loopback_target = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, bound_port));
        let _ = udp.send_to(&bytes, loopback_target).await;
    }
}

pub(super) async fn handle_udp_packet(shared: &Arc<Shared>, data: &[u8], src: SocketAddr) {
    let Ok(dto) = serde_json::from_slice::<MulticastDto>(data) else { return };
    if dto.fingerprint == shared.localsend.identity.fingerprint || dto.alias.trim().is_empty() {
        return;
    }
    let ip = match src.ip() {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => v6.to_string(),
    };
    let port = if dto.port == 0 { LOCALSEND_DEFAULT_PORT } else { dto.port };
    let protocol =
        if dto.protocol.eq_ignore_ascii_case("http") { "http".to_owned() } else { "https".to_owned() };
    let peer = LocalSendPeer {
        id: peer_device_id(&dto.fingerprint, &ip, port),
        alias: dto.alias,
        device_model: dto.device_model,
        device_type: dto.device_type.unwrap_or_else(|| "desktop".into()),
        fingerprint: dto.fingerprint,
        ip: ip.clone(),
        port,
        protocol: protocol.clone(),
    };
    let fingerprint = peer.fingerprint.clone();
    let moved = shared.localsend.upsert_unverified_peer(shared, peer.clone());

    let is_announce = dto.announce.or(dto.announcement).unwrap_or(false);
    if is_announce && shared.localsend.receiving() {
        let at = (ip.clone(), port);
        {
            let mut answering = shared.localsend.answering.lock().unwrap_or_else(|e| e.into_inner());
            // One left out announces itself again.
            if answering.len() >= MAX_ANSWERS || !answering.insert(at.clone()) {
                return;
            }
        }
        // Over HTTPS the callback checks the certificate, and moves the peer.
        let shared = shared.clone();
        tokio::spawn(async move {
            let _ = send_register_callback(&shared, &ip, port, &protocol, &fingerprint).await;
            shared.localsend.answering.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
        });
    } else if moved {
        confirm_new_address(shared, peer);
    }
}

async fn send_register_callback(
    shared: &Arc<Shared>,
    ip: &str,
    port: u16,
    protocol: &str,
    fingerprint: &str,
) -> Result<()> {
    let our_port = shared.localsend.bound_port();
    let dto = build_our_multicast_dto(shared, our_port, false);
    let body = serde_json::to_vec(&dto).map_err(|e| Error::Internal(e.to_string()))?;
    let mut stream = connect_peer_stream(shared, ip, port, protocol == "https", Some(fingerprint)).await?;
    write_http_request(
        &mut stream,
        "POST",
        "/api/localsend/v2/register",
        &format!("{ip}:{port}"),
        Some("application/json"),
        &body,
    )
    .await?;
    let resp = read_http_response(&mut stream).await?;
    if (200..300).contains(&resp.status)
        && let Ok(info) = serde_json::from_slice::<InfoDto>(&resp.body)
        && info.fingerprint != shared.localsend.identity.fingerprint
        && info.fingerprint.eq_ignore_ascii_case(fingerprint)
        && !info.alias.trim().is_empty()
    {
        let peer_port = info.port.unwrap_or(port);
        let peer_proto = info
            .protocol
            .as_deref()
            .map(|p| if p.eq_ignore_ascii_case("http") { "http" } else { "https" })
            .unwrap_or(protocol)
            .to_owned();
        let peer = LocalSendPeer {
            id: peer_device_id(&info.fingerprint, ip, peer_port),
            alias: info.alias,
            device_model: info.device_model,
            device_type: info.device_type.unwrap_or_else(|| "desktop".into()),
            fingerprint: info.fingerprint,
            ip: ip.to_owned(),
            port: peer_port,
            protocol: peer_proto,
        };
        // Only a certificate proves the fingerprint it answered with.
        if protocol == "https" {
            shared.localsend.upsert_peer(shared, peer);
        } else {
            shared.localsend.upsert_unverified_peer(shared, peer);
        }
    }
    Ok(())
}

/// Probes `host:port` over HTTPS (falling back to HTTP) via `GET /api/localsend/v2/info`
/// (and `POST /api/localsend/v2/register` if we are receiving) and records the peer if found.
pub(crate) async fn probe_peer(shared: &Arc<Shared>, host: &str, port: u16) -> Result<LocalSendPeer> {
    for use_tls in [true, false] {
        let protocol = if use_tls { "https" } else { "http" };
        let Ok(mut stream) = connect_peer_stream(shared, host, port, use_tls, None).await else {
            continue;
        };
        // From here on it has answered over TLS: whatever fails next, it isn't
        // tried again in cleartext.
        let req_res = if shared.localsend.receiving() {
            let dto = build_our_multicast_dto(shared, shared.localsend.bound_port(), false);
            let body = serde_json::to_vec(&dto).unwrap_or_default();
            write_http_request(
                &mut stream,
                "POST",
                "/api/localsend/v2/register",
                &format!("{host}:{port}"),
                Some("application/json"),
                &body,
            )
            .await
        } else {
            write_http_request(
                &mut stream,
                "GET",
                "/api/localsend/v2/info",
                &format!("{host}:{port}"),
                None,
                &[],
            )
            .await
        };
        if req_res.is_err() {
            if use_tls { return Err(Error::Offline) } else { continue }
        }
        let Ok(resp) = read_http_response(&mut stream).await else {
            if use_tls { return Err(Error::Offline) } else { continue }
        };
        if !(200..300).contains(&resp.status) {
            if use_tls { return Err(Error::Offline) } else { continue }
        }
        let Ok(info) = serde_json::from_slice::<InfoDto>(&resp.body) else {
            if use_tls { return Err(Error::Offline) } else { continue }
        };
        if info.fingerprint == shared.localsend.identity.fingerprint || info.alias.trim().is_empty() {
            return Err(Error::NotFound);
        }
        // Over HTTPS the fingerprint it claims must be its certificate's.
        if use_tls && !stream.has_fingerprint(&info.fingerprint) {
            tracing::warn!(%host, port, "LocalSend peer's certificate doesn't match its fingerprint");
            if use_tls { return Err(Error::Offline) } else { continue }
        }
        let peer_port = info.port.unwrap_or(port);
        let peer_proto = info
            .protocol
            .as_deref()
            .map(|p| if p.eq_ignore_ascii_case("http") { "http" } else { "https" })
            .unwrap_or(protocol)
            .to_owned();
        let peer = LocalSendPeer {
            id: peer_device_id(&info.fingerprint, host, peer_port),
            alias: info.alias,
            device_model: info.device_model,
            device_type: info.device_type.unwrap_or_else(|| "desktop".into()),
            fingerprint: info.fingerprint,
            ip: host.to_owned(),
            port: peer_port,
            protocol: peer_proto,
        };
        shared.localsend.upsert_peer(shared, peer.clone());
        return Ok(peer);
    }
    Err(Error::Offline)
}

// ---- Multicast UDP socket setup ----

pub(super) fn bind_multicast_socket(port: u16) -> std::io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    let _ = sock.set_reuse_address(true);
    let _ = sock.set_broadcast(true);
    let _ = sock.set_multicast_loop_v4(true);
    let _ = sock.set_multicast_ttl_v4(255);
    sock.set_nonblocking(true)?;
    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port);
    sock.bind(&bind_addr.into())?;
    let _ = sock.join_multicast_v4(&LOCALSEND_MULTICAST_ADDR, &Ipv4Addr::UNSPECIFIED);
    for ip in local_ipv4_addrs() {
        let _ = sock.join_multicast_v4(&LOCALSEND_MULTICAST_ADDR, &ip);
    }
    let std_udp: std::net::UdpSocket = sock.into();
    UdpSocket::from_std(std_udp)
}

fn local_ipv4_addrs() -> Vec<Ipv4Addr> {
    let mut out = vec![Ipv4Addr::LOCALHOST];
    if let Ok(sock) = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        && sock.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).is_ok()
        && let Ok(SocketAddr::V4(local)) = sock.local_addr()
        && !out.contains(local.ip())
    {
        out.push(*local.ip());
    }
    out
}
