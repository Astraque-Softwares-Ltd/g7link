// SPDX-License-Identifier: MPL-2.0
//! Finding devices on the local network (mDNS), and being found.

use std::{collections::HashMap, net::SocketAddr, sync::Arc};

use g7link_protocol::DeviceId;
use iroh::endpoint_info::UserData;
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use tokio::sync::Notify;

use super::endpoint::add_internet_lookups;
use super::{LAN_ASK_GAP, LAN_ASKS, MDNS_FAST, MDNS_SLOW, Shared, lock};
use crate::{
    Result,
    events::{DiscoveredDevice, NodeEvent},
};

/// Publishes this device's addresses without the name that LAN discovery
/// announces: on the LAN it's for nearby pairing, and nothing on the internet
/// needs it.
#[derive(Debug)]
pub(super) struct WithoutName<T>(pub(super) T);

impl<T: iroh::address_lookup::AddressLookup> iroh::address_lookup::AddressLookup for WithoutName<T> {
    fn publish(&self, data: &iroh::address_lookup::EndpointData) {
        self.0.publish(&iroh::address_lookup::EndpointData::new(data.addrs().cloned().collect()));
    }
}

/// mDNS, telling the LAN check what it finds while a device is being looked
/// up. The library tells its subscribers only about devices nobody was
/// looking up, so a paired device found while it was being dialed (right
/// after a restart) never counted as on this network, and a home network
/// numbered outside the private ranges refused it (#131).
pub(super) struct SeenOnLan<T> {
    pub(super) inner: T,
    pub(super) seen: Arc<dyn Fn(&iroh::address_lookup::EndpointInfo) + Send + Sync>,
}

impl<T: std::fmt::Debug> std::fmt::Debug for SeenOnLan<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SeenOnLan").field(&self.inner).finish()
    }
}

impl<T: iroh::address_lookup::AddressLookup> iroh::address_lookup::AddressLookup for SeenOnLan<T> {
    fn publish(&self, data: &iroh::address_lookup::EndpointData) {
        self.inner.publish(data);
    }

    fn resolve(
        &self,
        endpoint_id: iroh::EndpointId,
    ) -> Option<
        n0_future::boxed::BoxStream<
            std::result::Result<iroh::address_lookup::Item, iroh::address_lookup::Error>,
        >,
    > {
        use n0_future::StreamExt;
        let seen = Arc::clone(&self.seen);
        let found = self.inner.resolve(endpoint_id)?;
        Some(Box::pin(found.inspect(move |item| {
            if let Ok(item) = item {
                seen(item.endpoint_info());
            }
        })))
    }
}

/// A device that isn't paired, with the name it says it has: anyone nearby can
/// say anything.
pub(super) fn found_device(id: DeviceId, name: Option<&str>) -> DiscoveredDevice {
    DiscoveredDevice { id, name: name.map(crate::localsend::short_name).filter(|name| !name.is_empty()) }
}

/// Notes that `info` was seen over mDNS here, so its addresses count as this
/// network's, and the ones the device had here before are dropped.
pub(super) fn record_mdns_sighting(shared: &Shared, info: &iroh::address_lookup::EndpointInfo) -> DeviceId {
    let id = crate::device_id(&info.endpoint_id);
    let addrs: Vec<SocketAddr> = info.ip_addrs().copied().collect();
    shared.forget_left_behind(&id, &addrs);
    shared.remember_lan_sighting(id, addrs);
    id
}

/// Announces this device on the LAN and watches for others.
pub(super) fn start_lan_discovery(shared: &Arc<Shared>) -> Result<()> {
    note_cards(&mut lock(&shared.lan_cards), &lan_cards());
    install_mdns(shared, false)
}

/// What this device's mDNS record says about it besides its ID and
/// addresses: its name while someone may be pairing with it, so their nearby
/// list can show it, and nothing otherwise. Paired devices find each other by
/// ID and never need it.
pub(super) fn announced_name(name: &str, pairing: bool) -> Option<UserData> {
    if !pairing {
        return None;
    }
    let mut announced = name.to_owned();
    while announced.len() > UserData::MAX_LENGTH {
        announced.pop();
    }
    UserData::try_from(announced).ok()
}

/// Whether someone may be pairing with this device: its pairing screen or
/// nearby list is open, or it shows a pairing code.
fn open_for_pairing(shared: &Shared) -> bool {
    shared.pairing.screen_open() || shared.pairing.is_hosting()
}

/// Sets the user data mDNS publishes to match [`open_for_pairing`].
fn set_name_on_lan(shared: &Shared, on: bool) {
    let name = shared.local.read().unwrap_or_else(|e| e.into_inner()).device.name.clone();
    shared.endpoint.set_user_data_for_address_lookup(announced_name(&name, on));
    shared.name_on_lan.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Puts this device's name in its mDNS record, or takes it out, when
/// [`open_for_pairing`] changed. Call it within the runtime.
pub(crate) fn sync_name_on_lan(shared: &Arc<Shared>) {
    if lock(&shared.lan_discovery).is_none() {
        return;
    }
    let wanted = open_for_pairing(shared);
    if wanted != shared.name_on_lan.load(std::sync::atomic::Ordering::SeqCst) {
        set_name_on_lan(shared, wanted);
    }
}

/// Starts mDNS, asking the LAN who's there every [`MDNS_FAST`] or
/// [`MDNS_SLOW`], in place of the one running. iroh can't drop a single
/// address lookup, so a swap clears them all and puts the others back.
pub(super) fn install_mdns(shared: &Arc<Shared>, fast: bool) -> Result<()> {
    // Before the new mDNS is added, so it starts with what it should say.
    set_name_on_lan(shared, open_for_pairing(shared));
    let builder = MdnsAddressLookup::builder().service_name("g7link").discovery_cadence(if fast {
        MDNS_FAST
    } else {
        MDNS_SLOW
    });
    // Every LAN interface, not just the one the OS picks for multicast, which
    // on a PC is often a container bridge, virtual machine or VPN adapter (#148),
    // and on a phone its VPN (Tailscale) or mobile data.
    let builder = builder.multicast_interfaces(is_mdns_interface);
    let mdns = builder.build(shared.endpoint.id()).map_err(crate::error::net)?;
    let lookups = shared.endpoint.address_lookup().map_err(crate::error::net)?;
    let cancel = shared.cancel.child_token();
    let previous = lock(&shared.lan_discovery).replace((cancel.clone(), fast));
    if let Some((old, _)) = previous {
        old.cancel();
        lookups.clear();
        lookups.add(shared.memory.clone());
        if shared.away_mode() {
            add_internet_lookups(&shared.endpoint)?;
        }
        // A nearby list just opened: start it fresh rather than keep what the
        // old mDNS saw, which will never expire now.
        if fast {
            let gone: Vec<DeviceId> = lock(&shared.discovered).drain().map(|(id, _)| id).collect();
            for id in gone {
                shared.emit(NodeEvent::DiscoveryExpired(id));
            }
        }
    }
    let recorder = Arc::downgrade(shared);
    lookups.add(SeenOnLan {
        inner: mdns.clone(),
        seen: Arc::new(move |info| {
            if let Some(shared) = recorder.upgrade() {
                record_mdns_sighting(&shared, info);
            }
        }),
    });

    let (told, asked, stop) = (shared.lan_ask.clone(), mdns.clone(), cancel.clone());
    let peers = Arc::downgrade(shared);
    tokio::spawn(async move {
        let away = || peers.upgrade().is_some_and(|shared| shared.anyone_away());
        tokio::select! {
            // First: what's told after a swap is for the new mDNS.
            biased;
            _ = stop.cancelled() => {}
            () = ask_when_told(&told, || asked.ask_now(), away) => {}
        }
    });

    let weak = Arc::downgrade(shared);
    tokio::spawn(async move {
        use n0_future::StreamExt;
        let mut events = mdns.subscribe().await;
        loop {
            let event = tokio::select! {
                _ = cancel.cancelled() => return,
                event = events.next() => match event { Some(e) => e, None => return },
            };
            let Some(shared) = weak.upgrade() else { return };
            match event {
                DiscoveryEvent::Discovered { endpoint_info, .. } => {
                    let id = record_mdns_sighting(&shared, &endpoint_info);
                    if shared.store.is_paired(&id).unwrap_or(false) {
                        shared.wake_supervisor(&id);
                        continue;
                    }
                    let name = endpoint_info.user_data().map(|d| d.to_string());
                    let device = found_device(id, name.as_deref());
                    let is_new =
                        lock(&shared.discovered).insert(id, device.clone()).as_ref() != Some(&device);
                    if is_new {
                        shared.emit(NodeEvent::Discovered(device));
                    }
                }
                DiscoveryEvent::Expired { endpoint_id } => {
                    let id = crate::device_id(&endpoint_id);
                    // An unpaired device's sighting goes when it leaves the LAN; a paired
                    // one's stays, for its Connection Doctor.
                    if !shared.store.is_paired(&id).unwrap_or(false) {
                        lock(&shared.lan_seen).remove(&id);
                    }
                    if shared.usb_peer_addr(&id).is_none() && lock(&shared.discovered).remove(&id).is_some() {
                        shared.emit(NodeEvent::DiscoveryExpired(id));
                    }
                }
                _ => {}
            }
        }
    });
    Ok(())
}

/// Asks at once each time it's told to, and again every [`LAN_ASK_GAP`], up to
/// [`LAN_ASKS`] times in all, for as long as a paired device is away.
pub(super) async fn ask_when_told(told: &Notify, ask: impl Fn(), away: impl Fn() -> bool) {
    let mut left = 0;
    loop {
        if left == 0 {
            told.notified().await;
            left = LAN_ASKS;
        } else {
            tokio::select! {
                _ = told.notified() => left = LAN_ASKS,
                _ = tokio::time::sleep(LAN_ASK_GAP) => {
                    if !away() {
                        left = 0;
                        continue;
                    }
                }
            }
        }
        ask();
        left -= 1;
    }
}

/// Starts mDNS again when one of this device's LAN addresses is on another
/// interface than before. Its sockets are tied to interfaces, not addresses:
/// Wi-Fi turned off and on is a new one, usually with the same address, and
/// the search would stay on the one that's gone.
pub(super) fn search_again_on_new_cards(shared: &Arc<Shared>) {
    let Some(fast) = lock(&shared.lan_discovery).as_ref().map(|(_, fast)| *fast) else { return };
    if !note_cards(&mut lock(&shared.lan_cards), &lan_cards()) {
        return;
    }
    let _runtime = shared.runtime.enter();
    if let Err(e) = install_mdns(shared, fast) {
        tracing::warn!(error = %e, "can't search the network again");
    }
}

/// Remembers which interface has which address, and says whether one moved.
/// An address that's gone for now stays: it may come back on a new interface.
pub(super) fn note_cards(
    seen: &mut HashMap<std::net::Ipv4Addr, u32>,
    now: &[(std::net::Ipv4Addr, u32)],
) -> bool {
    const MAX_CARDS: usize = 64;
    if seen.len() > MAX_CARDS {
        seen.retain(|ip, _| now.iter().any(|(here, _)| here == ip));
    }
    let mut moved = false;
    for &(ip, card) in now {
        moved |= seen.insert(ip, card).is_some_and(|before| before != card);
    }
    moved
}

/// This device's addresses that mDNS runs on, each with its interface.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn lan_cards() -> Vec<(std::net::Ipv4Addr, u32)> {
    let interfaces = netdev::get_interfaces();
    interfaces
        .iter()
        .flat_map(|nic| nic.ipv4.iter().map(|net| (net.addr(), nic.index)))
        .filter(|(ip, _)| is_lan_ip(*ip) && interface_carries_multicast(*ip, &interfaces))
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn lan_cards() -> Vec<(std::net::Ipv4Addr, u32)> {
    Vec::new()
}

/// Whether mDNS should run on the interface with this address.
fn is_mdns_interface(ip: std::net::Ipv4Addr) -> bool {
    is_lan_ip(ip) && carries_multicast(ip)
}

/// Anything but loopback, link-local (no DHCP lease) and Tailscale, which
/// carries no multicast. Public-numbered LANs stay in (#131).
fn is_lan_ip(ip: std::net::Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_unspecified()
        && !crate::session::is_tailnet_ip(std::net::IpAddr::V4(ip))
}

/// On Linux, also leave out interfaces without the MULTICAST flag, such as
/// WireGuard and other point-to-point tunnels: every mDNS send on them fails
/// (WireGuard answers ENOKEY), and swarm-discovery logs an error for each one
/// on every round. On Android every point-to-point interface is left out: that's
/// mobile data, which has the flag, and where mDNS would only wake the radio.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn carries_multicast(ip: std::net::Ipv4Addr) -> bool {
    interface_carries_multicast(ip, &netdev::get_interfaces())
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn carries_multicast(_ip: std::net::Ipv4Addr) -> bool {
    true
}

/// An address no interface reports (it may just have gone away) stays in, as
/// before this check.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn interface_carries_multicast(ip: std::net::Ipv4Addr, interfaces: &[netdev::Interface]) -> bool {
    interfaces
        .iter()
        .find(|nic| nic.ipv4.iter().any(|net| net.addr() == ip))
        .is_none_or(|nic| nic.is_multicast() && !(cfg!(target_os = "android") && nic.is_point_to_point()))
}
