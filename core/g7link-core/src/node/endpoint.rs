// SPDX-License-Identifier: MPL-2.0
//! Binding the endpoint, its saved ports, relays and internet lookups.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use g7link_protocol::{ALPN_PAIR, ALPN_SESSION, ALPN_SESSION_V0};
use iroh::{
    Endpoint, RelayMap, RelayMode,
    address_lookup::{DnsAddressLookup, PkarrPublisher, PkarrResolver},
    endpoint::{PortmapperConfig, QuicTransportConfig, VarInt, presets},
};

use super::lan_discovery::{WithoutName, install_mdns};
use super::protocols::{DATAGRAM_SEND_BUFFER, MAX_BIDI_STREAMS};
use super::{IDLE_TIMEOUT, KEEP_ALIVE_INTERVAL, Shared, lock};
use crate::{NodeConfig, Result};

pub(super) const PORT_FILE: &str = "port";
/// Retrying the saved ports: 5 × 200 ms.
pub(super) const PORT_RETRIES: usize = 5;
const PORT_RETRY_DELAY: Duration = Duration::from_millis(200);

/// The UDP ports the endpoint listens on, remembered across restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Ports {
    pub(super) v4: u16,
    /// None where the machine has no IPv6.
    pub(super) v6: Option<u16>,
}

impl Ports {
    /// Reads "<v4> [<v6>]".
    pub(super) fn load(dir: &std::path::Path) -> Option<Ports> {
        let text = std::fs::read_to_string(dir.join(PORT_FILE)).ok()?;
        let mut parts = text.split_whitespace().map(str::parse::<u16>);
        let v4 = parts.next()?.ok().filter(|p| *p != 0)?;
        let v6 = parts.next().and_then(Result::ok).filter(|p| *p != 0);
        Some(Ports { v4, v6 })
    }

    pub(super) fn of(bound: &[SocketAddr]) -> Option<Ports> {
        let v4 = bound.iter().find(|a| a.is_ipv4() && a.ip().is_unspecified())?.port();
        let v6 = bound.iter().find(|a| a.is_ipv6() && a.ip().is_unspecified()).map(SocketAddr::port);
        Some(Ports { v4, v6 })
    }

    pub(super) fn save(self, dir: &std::path::Path) {
        let text = match self.v6 {
            Some(v6) => format!("{} {v6}", self.v4),
            None => self.v4.to_string(),
        };
        if let Err(e) = std::fs::write(dir.join(PORT_FILE), text) {
            tracing::warn!(error = %e, "can't remember the ports");
        }
    }
}

/// The ports to try in turn when no port is required, and how many times
/// to retry each: the preferred port (a restart may still hold it a moment),
/// then without IPv6 (with Away mode on; off, only IPv4 is bound anyway), then
/// the saved ports; each bind once. Without a preferred port, the saved ports
/// get the retries.
pub(super) fn port_order(
    preferred: Option<u16>,
    saved: Option<Ports>,
    away_mode: bool,
) -> Vec<(Ports, usize)> {
    // With Away mode off only the IPv4 port is bound: that's what tells two apart.
    let key = |p: Ports| if away_mode { p } else { Ports { v4: p.v4, v6: None } };
    let mut order: Vec<(Ports, usize)> = Vec::new();
    let mut push = |ports: Ports, retries: usize| {
        if !order.iter().any(|(p, _)| key(*p) == key(ports)) {
            order.push((ports, retries));
        }
    };
    match preferred.filter(|p| *p != 0) {
        Some(p) => {
            push(Ports { v4: p, v6: Some(p) }, PORT_RETRIES);
            if away_mode {
                push(Ports { v4: p, v6: None }, 0);
            }
            if let Some(saved) = saved {
                push(saved, 0);
            }
        }
        None => {
            if let Some(saved) = saved {
                push(saved, PORT_RETRIES);
            }
        }
    }
    order
}

/// [`bind_endpoint`] on `ports`, tried again `retries` times a moment apart
/// while they're taken.
pub(super) async fn bind_retrying(
    config: &NodeConfig,
    secret: &iroh::SecretKey,
    ports: Ports,
    retries: usize,
    relay_map: &RelayMap,
    proxy: Option<&url::Url>,
) -> Result<Endpoint> {
    let mut bound = bind_endpoint(config, secret.clone(), Some(ports), relay_map.clone(), proxy).await;
    for _ in 0..retries {
        if bound.is_ok() {
            break;
        }
        tokio::time::sleep(PORT_RETRY_DELAY).await;
        bound = bind_endpoint(config, secret.clone(), Some(ports), relay_map.clone(), proxy).await;
    }
    bound
}

/// Binds the endpoint on `ports`, or any free ports.
pub(super) async fn bind_endpoint(
    config: &NodeConfig,
    secret: iroh::SecretKey,
    ports: Option<Ports>,
    relay_map: RelayMap,
    proxy: Option<&url::Url>,
) -> Result<Endpoint> {
    let tuning = config.transport;
    let controller: std::sync::Arc<dyn iroh::endpoint::ControllerFactory + Send + Sync> = match tuning
        .congestion
    {
        crate::config::Congestion::Cubic => {
            std::sync::Arc::new(noq_proto::congestion::CubicConfig::default())
        }
        crate::config::Congestion::Bbr3 => std::sync::Arc::new(noq_proto::congestion::Bbr3Config::default()),
        crate::config::Congestion::NewReno => {
            std::sync::Arc::new(noq_proto::congestion::NewRenoConfig::default())
        }
    };
    tracing::info!(
        congestion = ?tuning.congestion,
        stream_window = tuning.stream_window,
        connection_window = tuning.connection_window,
        "transport"
    );
    let transport = QuicTransportConfig::builder()
        // Lanes, RPCs and media streams each take a stream; the session's
        // own limits (`rpc.rs`, `session.rs`) answer BUSY well before this.
        .max_concurrent_bidi_streams(VarInt::from_u32(MAX_BIDI_STREAMS))
        // Sound and motion that can't go out promptly are stale: a congested
        // link drops them instead of queueing seconds of them.
        .datagram_send_buffer_size(DATAGRAM_SEND_BUFFER)
        .keep_alive_interval(KEEP_ALIVE_INTERVAL)
        .max_idle_timeout(Some(IDLE_TIMEOUT.try_into().expect("the idle timeout fits a QUIC varint")))
        .stream_receive_window(VarInt::from_u32(tuning.stream_window))
        .receive_window(VarInt::from_u32(tuning.connection_window))
        .send_window(u64::from(tuning.connection_window))
        .congestion_controller_factory(controller)
        .build();
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .alpns(vec![ALPN_SESSION.to_vec(), ALPN_SESSION_V0.to_vec(), ALPN_PAIR.to_vec()])
        // Keep a relay transport even in LAN mode, so it can be enabled later.
        .relay_mode(RelayMode::Custom(relay_map))
        .transport_config(transport);
    if let Some(proxy) = proxy {
        builder = builder.proxy_url(proxy.clone());
    }
    if !config.away_mode || ports.is_some() {
        builder = builder.clear_ip_transports();
    }
    #[cfg(target_os = "linux")]
    if let Some(name) = config.network_interface.as_deref().filter(|name| !name.is_empty()) {
        builder = crate::direct_network::bind_lan_interface(builder, name, config.away_mode)?;
    }
    if !config.away_mode {
        let v4_port = ports.map_or(0, |p| p.v4);
        builder = builder
            .portmapper_config(PortmapperConfig::Disabled)
            .bind_addr(SocketAddr::from(([0, 0, 0, 0], v4_port)))
            .map_err(crate::error::net)?;
    } else if let Some(ports) = ports {
        builder = builder.bind_addr(SocketAddr::from(([0, 0, 0, 0], ports.v4))).map_err(crate::error::net)?;
        if let Some(v6) = ports.v6 {
            builder = builder.bind_addr(SocketAddr::from(([0u16; 8], v6))).map_err(crate::error::net)?;
        }
    }
    let endpoint = builder.bind().await.map_err(crate::error::net)?;
    if config.away_mode {
        add_internet_lookups(&endpoint)?;
    }
    Ok(endpoint)
}

/// Reconciles the live relay map. The caller holds `away_switch`.
pub(super) async fn apply_relays(shared: &Shared, away: bool) -> bool {
    let desired = lock(&shared.relay_settings).enabled_map(away);
    let mut changed = false;
    for config in desired.relays::<Vec<_>>() {
        if !shared.relay_map.contains(&config.url) {
            shared.endpoint.insert_relay(config.url.clone(), config).await;
            changed = true;
        }
    }
    for url in shared.relay_map.urls::<Vec<_>>() {
        if !desired.contains(&url) {
            shared.endpoint.remove_relay(&url).await;
            changed = true;
        }
    }
    changed
}

/// Brings relays and internet lookups in line with Away mode, while running.
/// Off, nothing is published or looked up and no relay is picked or used. iroh
/// keeps its idle connection to the current home relay until the endpoint
/// closes (`handle_net_report_report` holds on to it), which needs a restart.
pub(super) async fn apply_internet_services(shared: &Arc<Shared>) {
    let _one_at_a_time = shared.away_switch.lock().await;
    let on = shared.away_mode();
    apply_relays(shared, on).await;
    let running = lock(&shared.lan_discovery).as_ref().map(|(_, fast)| *fast);
    let lookups = match running {
        // Swapping mDNS clears the lookups and puts back what Away mode allows.
        Some(fast) => install_mdns(shared, fast),
        None => shared.endpoint.address_lookup().map_err(crate::error::net).and_then(|lookups| {
            lookups.clear();
            lookups.add(shared.memory.clone());
            if on { add_internet_lookups(&shared.endpoint) } else { Ok(()) }
        }),
    };
    if let Err(e) = lookups {
        tracing::warn!(error = %e, "can't update address lookups");
    }
    shared.endpoint.network_change().await;
    tracing::info!(on, "internet services updated");
    if on {
        shared.nudge_reconnect();
    }
}

/// The internet lookups away mode uses, the same ones `bind_endpoint` sets
/// up, for putting back after `install_mdns` clears them.
pub(super) fn add_internet_lookups(endpoint: &Endpoint) -> Result<()> {
    use iroh::address_lookup::AddressLookupBuilder;
    let lookups = endpoint.address_lookup().map_err(crate::error::net)?;
    lookups
        .add(WithoutName(PkarrPublisher::n0_dns().into_address_lookup(endpoint).map_err(crate::error::net)?));
    lookups.add(PkarrResolver::n0_dns().into_address_lookup(endpoint).map_err(crate::error::net)?);
    lookups.add(DnsAddressLookup::n0_dns().into_address_lookup(endpoint).map_err(crate::error::net)?);
    Ok(())
}
