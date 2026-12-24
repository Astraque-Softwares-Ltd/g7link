// SPDX-License-Identifier: MPL-2.0

use iroh::address_lookup::{AddressLookup, EndpointData, EndpointInfo, Item};

use super::super::lan_discovery::SeenOnLan;
use super::*;

#[test]
fn only_a_failed_or_refused_dial_backs_off() {
    use super::{BACKOFF_MAX, BACKOFF_MIN, EndReason, next_redial_wait};
    let long = Duration::from_secs(16);
    assert_eq!(next_redial_wait(EndReason::Closed, long), BACKOFF_MIN, "established, then closed");
    assert_eq!(next_redial_wait(EndReason::DialFailed, BACKOFF_MIN), BACKOFF_MIN * 2);
    assert_eq!(next_redial_wait(EndReason::Refused, Duration::from_secs(4)), Duration::from_secs(8));
    assert_eq!(next_redial_wait(EndReason::Refused, BACKOFF_MAX), BACKOFF_MAX);
}

#[test]
fn a_peer_that_is_our_gateway_is_local_at_any_address() {
    let gateway: std::net::IpAddr = "10.76.220.1".parse().unwrap();
    // Reached on the hotspot's own address: any path of it counts.
    assert!(super::allowed_via_gateway(&[gateway], Some(gateway)));
    // Another gateway (the laptop moved networks), or never reached there: no.
    let other: std::net::IpAddr = "192.168.1.1".parse().unwrap();
    assert!(!super::allowed_via_gateway(&[other], Some(gateway)));
    assert!(!super::allowed_via_gateway(&[gateway], None));
    assert!(!super::allowed_via_gateway(&[], Some(gateway)));
}

#[test]
fn default_gateways_come_from_the_route_table() {
    let table = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n\
                 wlan0\t00000000\t01DC4C0A\t0003\t0\t0\t600\t00000000\n\
                 wlan0\t00DC4C0A\t00000000\t0001\t0\t0\t600\t00FFFFFF\n\
                 docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\n";
    assert_eq!(
        super::parse_default_gateways(table),
        vec!["10.76.220.1".parse::<std::net::IpAddr>().unwrap()]
    );
    assert!(super::parse_default_gateways("").is_empty());
}

/// A lookup that answers with one fixed item.
#[derive(Debug)]
struct Fixed(Item);

impl AddressLookup for Fixed {
    fn resolve(
        &self,
        _endpoint_id: iroh::EndpointId,
    ) -> Option<n0_future::boxed::BoxStream<std::result::Result<Item, iroh::address_lookup::Error>>> {
        Some(Box::pin(n0_future::stream::iter([Ok(self.0.clone())])))
    }
}

#[tokio::test]
async fn a_device_found_while_dialing_counts_as_seen_on_this_network() {
    use n0_future::StreamExt;
    let id = iroh::SecretKey::from_bytes(&[9; 32]).public();
    let addr: SocketAddr = "192.1.1.169:49806".parse().unwrap();
    let data = EndpointData::from_iter([iroh::TransportAddr::Ip(addr)]);
    let item = Item::new(EndpointInfo::from_parts(id, data), "mdns", None);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    let lookup = SeenOnLan {
        inner: Fixed(item),
        seen: Arc::new(move |info: &EndpointInfo| {
            lock(&recorded).push((info.endpoint_id, info.ip_addrs().copied().collect::<Vec<_>>()));
        }),
    };

    let found: Vec<_> = lookup.resolve(id).expect("a stream").collect().await;

    assert_eq!(found.len(), 1, "the dial still gets the address");
    assert_eq!(*lock(&seen), vec![(id, vec![addr])]);
}

#[test]
fn a_sighting_makes_its_addresses_this_networks() {
    let addr: SocketAddr = "192.1.1.169:49806".parse().unwrap();
    let ip = addr.ip();
    // Outside the private ranges: only an mDNS sighting makes it home.
    assert!(!crate::session::is_lan_ip(ip));
    assert!(crate::session::is_lan_peer_ip(ip, &[addr]));
}
