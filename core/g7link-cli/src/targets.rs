// SPDX-License-Identifier: GPL-3.0-or-later
//! Which device a command means, and waiting until it's online.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use g7link_core::{DeviceId, LinkState, Node};

/// Accepts a full device ID, or a unique prefix / name of a paired device.
pub(super) fn resolve(node: &Node, query: &str) -> Result<DeviceId> {
    if let Ok(id) = query.parse::<DeviceId>() {
        return Ok(id);
    }
    let q = query.to_ascii_lowercase();
    let matches: Vec<_> = node
        .paired_devices()?
        .into_iter()
        .filter(|d| d.id.to_string().starts_with(&q) || d.info.name.to_ascii_lowercase() == q)
        .collect();
    match matches.as_slice() {
        [one] => Ok(one.id),
        [] => bail!("no paired device matches {query:?}"),
        _ => bail!("{query:?} matches more than one device; use more of the ID"),
    }
}

/// Resolves a target for `send`: a paired G7 Link device, a discovered
/// LocalSend peer, or a `host[:port]` LocalSend address.
pub(super) async fn resolve_send_target(
    node: &Node,
    query: &str,
    default_port: u16,
) -> Result<(DeviceId, bool)> {
    if let Ok(id) = resolve(node, query)
        && node.paired_devices()?.iter().any(|d| d.id == id)
    {
        return Ok((id, false));
    }
    // A bare IPv6 address has colons too: it isn't `host:port`.
    if query.parse::<std::net::IpAddr>().is_err()
        && let Some((host, port_str)) = query.rsplit_once(':')
        && !host.is_empty()
        && let Ok(port) = port_str.parse::<u16>()
    {
        if !node.localsend_enabled() {
            let _ = node.set_localsend_enabled(true);
        }
        let peer = node
            .probe_localsend_peer(host, port)
            .await
            .with_context(|| format!("no LocalSend peer responded at {host}:{port}"))?;
        return Ok((peer.id, true));
    }
    if query.parse::<std::net::IpAddr>().is_ok() {
        if !node.localsend_enabled() {
            let _ = node.set_localsend_enabled(true);
        }
        let peer = node
            .probe_localsend_peer(query, default_port)
            .await
            .with_context(|| format!("no LocalSend peer responded at {query}:{default_port}"))?;
        return Ok((peer.id, true));
    }
    if node.localsend_enabled() {
        let q = query.to_ascii_lowercase();
        let ls_matches: Vec<_> = node
            .localsend_peers()
            .into_iter()
            .filter(|p| {
                p.id.to_string().starts_with(&q)
                    || p.alias.to_ascii_lowercase() == q
                    || p.ip.eq_ignore_ascii_case(&q)
            })
            .collect();
        if let [one] = ls_matches.as_slice() {
            return Ok((one.id, true));
        }
    }
    resolve(node, query).map(|id| (id, false))
}

pub(super) fn parse_id(s: &str) -> Result<DeviceId> {
    s.parse().with_context(|| format!("{s:?} is not a device ID"))
}

pub(super) async fn wait_until_online(node: &Node, id: DeviceId) -> Result<()> {
    let mut events = node.events();
    let is_online = |node: &Node| {
        node.paired_devices()
            .map(|ds| ds.iter().any(|d| d.id == id && matches!(d.link, LinkState::Online { .. })))
            .unwrap_or(false)
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !is_online(node) {
        match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(_) => {}
            Err(_) => bail!("the device didn't come online within 20 seconds"),
        }
    }
    Ok(())
}
