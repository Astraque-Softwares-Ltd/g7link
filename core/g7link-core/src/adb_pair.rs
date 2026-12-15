// SPDX-License-Identifier: MPL-2.0
//! Pairing this PC's adb with a phone's Wireless debugging
//! (`docs/protocol/elevated-usb.md` §5), with the code the phone shows.
//!
//! Android forgets a paired PC after a week, and asks for a code again. Its
//! user opens **Pair device with pairing code** on the phone and types the six
//! digits on the PC. While that box is open the phone listens for the pairing
//! on a port of its own, a different one each time, which this PC finds by
//! itself: the phone announces it over mDNS, and otherwise it is the port
//! with a code box's certificate ([`listener_at`]). Only when neither finds
//! it does the user type the port as well.
//!
//! The box counts every connection that isn't a pairing as a wrong code, and
//! closes after 20. So an announced port is used as it is, and a search starts
//! only when the phone announces none.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use g7link_adb::AdbError;
use simple_dns::{CLASS, Name, Packet, Question, TYPE, rdata::RData};
use tokio::net::UdpSocket;

use crate::adb_wifi::{Failure, Listener, PORTS, listener_at, ready, search};

/// What Android announces an open code box as.
const SERVICE: &str = "_adb-tls-pairing._tcp.local";
const MDNS: u16 = 5353;
const MDNS_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
/// How often the phone is asked over mDNS, and how long each answer may take.
const ASKS: u32 = 5;
const ANSWER_WITHIN: Duration = Duration::from_secs(1);
/// How long only mDNS is tried, before the phone's ports are.
#[cfg(not(test))]
const SEARCH_AFTER: Duration = Duration::from_millis(1500);
#[cfg(test)]
const SEARCH_AFTER: Duration = Duration::from_millis(300);
/// The lowest port a user may name: Android never uses one the system keeps.
const LOWEST_PORT: u16 = 1024;

/// Why this PC couldn't be paired with a phone's Wireless debugging
/// ([`Node::elevated_pair`](crate::Node::elevated_pair)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AdbPairError {
    /// Not six digits, or not a port a phone would show. Nothing was sent.
    #[error("that can't be a code or port a phone shows")]
    Invalid,
    /// The phone's code box is open, and refused the code.
    #[error("the phone refused the code")]
    WrongCode,
    /// No code box is open on the phone (or not on the port the user named).
    #[error("no pairing code is open on the phone")]
    NoCodeBox,
    /// The phone can't be reached from this PC's network.
    #[error("the phone can't be reached")]
    Unreachable,
    /// This PC has no adb.
    #[error("adb isn't on this PC")]
    Missing,
    /// adb stopped, or said something else.
    #[error("adb couldn't pair")]
    Other,
}

impl From<Failure> for AdbPairError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Missing(_) => AdbPairError::Missing,
            Failure::Unreachable(_) => AdbPairError::Unreachable,
            Failure::NotFound | Failure::NotPaired(_) | Failure::NotThisPhone(_) => AdbPairError::NoCodeBox,
            Failure::Other(_) => AdbPairError::Other,
        }
    }
}

/// Pairs the adb server at `server` with the phone at `peer`'s addresses,
/// using the `code` it shows and, when its user had to say it, the `port`.
pub(crate) async fn pair(
    server: SocketAddr,
    peer: &[IpAddr],
    code: &str,
    port: Option<u16>,
) -> Result<(), AdbPairError> {
    if !g7link_adb::is_pairing_code(code) || port.is_some_and(|p| p < LOWEST_PORT) {
        return Err(AdbPairError::Invalid);
    }
    let addresses = ready(server, peer).await?;
    let code_box = match port {
        Some(port) => code_box_at(&addresses, port).await?,
        None => find_code_box(&addresses, PORTS, MDNS).await?,
    };
    tracing::debug!(port = code_box.port(), "found the phone's pairing code");
    pair_with(server, code_box, code).await
}

async fn pair_with(server: SocketAddr, code_box: SocketAddr, code: &str) -> Result<(), AdbPairError> {
    match g7link_adb::pair(server, code_box, code).await {
        Ok(()) => return Ok(()),
        Err(AdbError::Io(e)) if e.kind() != std::io::ErrorKind::TimedOut => {
            // adb 34.0.5 crashes now and then: once more, with a new server.
            tracing::info!(error = %e, "adb stopped while pairing; trying once more");
        }
        Err(e) => return Err(why(&e, code_box).await),
    }
    g7link_adb::ensure_server(server).await.map_err(|_| AdbPairError::Missing)?;
    if !is_open(code_box).await {
        return Err(AdbPairError::Other);
    }
    match g7link_adb::pair(server, code_box, code).await {
        Ok(()) => Ok(()),
        Err(e) => Err(why(&e, code_box).await),
    }
}

/// What an adb that couldn't pair means for the user. adb says the same for a
/// wrong code and a connection that dropped, so a code only counts as wrong
/// while the box that refused it is still there: the phone keeps it open then,
/// and closes it when its user leaves the screen.
async fn why(error: &AdbError, code_box: SocketAddr) -> AdbPairError {
    let AdbError::Remote(said) = error else { return AdbPairError::Other };
    tracing::info!(said, "adb couldn't pair with the phone");
    if !is_open(code_box).await {
        AdbPairError::NoCodeBox
    } else if said.contains("Wrong password") {
        AdbPairError::WrongCode
    } else {
        AdbPairError::Other
    }
}

async fn is_open(code_box: SocketAddr) -> bool {
    matches!(listener_at(code_box).await, Ok(Listener::CodeBox))
}

/// The code box on the `port` the phone's user read from it.
async fn code_box_at(addresses: &[IpAddr], port: u16) -> Result<SocketAddr, AdbPairError> {
    let mut reached = false;
    for ip in addresses {
        let at = SocketAddr::new(*ip, port);
        match listener_at(at).await {
            Ok(Listener::CodeBox) => return Ok(at),
            Ok(_) => reached = true,
            Err(e) => reached |= e.kind() == std::io::ErrorKind::ConnectionRefused,
        }
    }
    Err(if reached { AdbPairError::NoCodeBox } else { AdbPairError::Unreachable })
}

/// The phone's open code box: the port it announces, or else the one of
/// `ports` that has a code box.
async fn find_code_box(
    addresses: &[IpAddr],
    ports: std::ops::RangeInclusive<u16>,
    mdns: u16,
) -> Result<SocketAddr, AdbPairError> {
    let mut reached = false;
    for ip in addresses.iter().filter_map(|ip| match ip {
        IpAddr::V4(ip) => Some(*ip),
        IpAddr::V6(_) => None,
    }) {
        let announced = announced(ip, mdns);
        let searched = async {
            tokio::time::sleep(SEARCH_AFTER).await;
            search(ip.into(), ports.clone(), Listener::CodeBox).await
        };
        tokio::select! {
            Some(port) = announced => return Ok(SocketAddr::new(ip.into(), port)),
            found = searched => {
                if let Some(port) = found.ports.first() {
                    return Ok(SocketAddr::new(ip.into(), *port));
                }
                reached |= found.reached;
            }
        }
    }
    Err(if reached { AdbPairError::NoCodeBox } else { AdbPairError::Unreachable })
}

/// The port of the code box the phone at `ip` announces over mDNS. `None` when
/// it announces none in time.
async fn announced(ip: Ipv4Addr, mdns: u16) -> Option<u16> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    // Straight to the phone, whose answer a firewall here lets back in, and to
    // the group everyone answers in, for a phone that only listens there.
    let ask = question()?;
    let mut answer = [0u8; 1500];
    for _ in 0..ASKS {
        let _ = socket.send_to(&ask, (ip, mdns)).await;
        let _ = socket.send_to(&ask, (MDNS_GROUP, mdns)).await;
        let until = tokio::time::Instant::now() + ANSWER_WITHIN;
        while let Ok(Ok((len, from))) = tokio::time::timeout_at(until, socket.recv_from(&mut answer)).await {
            if from.ip() != IpAddr::V4(ip) {
                continue;
            }
            if let Some(port) = answer.get(..len).and_then(port_in) {
                return Some(port);
            }
        }
    }
    None
}

/// An mDNS question for open code boxes, answered to whoever asks.
fn question() -> Option<Vec<u8>> {
    let mut packet = Packet::new_query(0);
    packet.questions.push(Question::new(Name::new(SERVICE).ok()?, TYPE::PTR.into(), CLASS::IN.into(), true));
    packet.build_bytes_vec().ok()
}

/// The port an mDNS answer gives for a code box.
fn port_in(answer: &[u8]) -> Option<u16> {
    let packet = Packet::parse(answer).ok()?;
    let service = Name::new(SERVICE).ok()?;
    packet
        .answers
        .iter()
        .chain(&packet.additional_records)
        .filter(|record| record.name.is_subdomain_of(&service))
        .find_map(|record| match &record.rdata {
            // A record that is taken back has no time left to live.
            RData::SRV(srv) if record.ttl > 0 && srv.port >= LOWEST_PORT => Some(srv.port),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use simple_dns::{ResourceRecord, rdata::SRV};
    use tokio::io::AsyncWriteExt;

    use super::*;
    use crate::adb_wifi::tests::{STLS, code_box, listener};

    const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    /// A mock adb server that answers each `pair` with the next of `said`
    /// (`None`: it crashes), and keeps what it was asked.
    async fn adb(said: Vec<Option<&'static str>>) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            let mut said = said.into_iter();
            while let Ok((mut socket, _)) = listener.accept().await {
                // `ensure_server` connects and says nothing.
                let Ok(command) = g7link_adb::read_payload(&mut socket).await else { continue };
                log.lock().unwrap().push(command);
                let _ = socket.write_all(b"OKAY").await;
                if let Some(said) = said.next().flatten() {
                    let _ = socket.write_all(format!("{:04x}{said}", said.len()).as_bytes()).await;
                }
            }
        });
        (addr, asked)
    }

    const PAIRED: &str = "Successfully paired to 127.0.0.1:1 [guid=adb-SYNTH-abcdef]";
    const REFUSED: &str = "Failed: Wrong password or connection was dropped.";

    /// A phone's answer to [`question`]: a code box on `port`.
    fn announcement(instance: &str, port: u16, ttl: u32) -> Vec<u8> {
        let mut packet = Packet::new_reply(0);
        let name = format!("adb-SYNTH-abcdef.{instance}");
        let srv = SRV { priority: 0, weight: 0, port, target: Name::new("Android.local").unwrap() };
        packet.answers.push(ResourceRecord::new(Name::new(&name).unwrap(), CLASS::IN, ttl, RData::SRV(srv)));
        packet.build_bytes_vec().unwrap()
    }

    #[tokio::test]
    async fn the_code_box_is_found_among_the_phones_other_ports() {
        // Wireless debugging itself, another app, and the box above them.
        let debugging = listener(36000, STLS).await;
        let http = listener(debugging + 1, b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        let (open, said) = code_box(http + 1).await;
        let found = find_code_box(&[LOCAL], debugging..=open, 9).await;
        assert_eq!(found, Ok(SocketAddr::new(LOCAL, open)));
        assert!(
            said.lock().unwrap().iter().all(|first| first.starts_with(&[0x16, 0x03])),
            "the box only ever gets TLS: adb's hello would count as a wrong code"
        );
        // Closed: the others aren't taken for it, however they answer.
        let found = find_code_box(&[LOCAL], debugging..=http, 9).await;
        assert_eq!(found, Err(AdbPairError::NoCodeBox));
        assert_eq!(code_box_at(&[LOCAL], open).await, Ok(SocketAddr::new(LOCAL, open)));
        assert_eq!(code_box_at(&[LOCAL], debugging).await, Err(AdbPairError::NoCodeBox));
    }

    #[tokio::test]
    async fn an_announced_port_is_used_without_a_search_or_a_look() {
        let (open, said) = code_box(37000).await;
        let phone = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mdns = phone.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut ask = [0u8; 512];
            while let Ok((len, from)) = phone.recv_from(&mut ask).await {
                let asked = Packet::parse(&ask[..len]).unwrap();
                assert_eq!(asked.questions[0].qname.to_string(), SERVICE);
                // One that closed since, then the open one.
                let _ = phone.send_to(&announcement(SERVICE, 38000, 0), from).await;
                let _ = phone.send_to(&announcement(SERVICE, open, 120), from).await;
            }
        });
        let found = find_code_box(&[LOCAL], open..=open, mdns).await;
        assert_eq!(found, Ok(SocketAddr::new(LOCAL, open)));
        assert!(said.lock().unwrap().is_empty(), "nothing connected to the box: it counts those");
    }

    #[test]
    fn only_a_code_box_thats_still_announced_counts() {
        assert_eq!(port_in(&announcement(SERVICE, 38701, 120)), Some(38701));
        assert_eq!(port_in(&announcement(SERVICE, 38701, 0)), None, "taken back");
        assert_eq!(port_in(&announcement("_adb-tls-connect._tcp.local", 43221, 120)), None);
        assert_eq!(port_in(&announcement(SERVICE, 80, 120)), None);
        assert_eq!(port_in(&[]), None);
        assert_eq!(port_in(&[0xff; 64]), None);
    }

    #[tokio::test]
    async fn a_code_is_only_wrong_while_the_box_that_refused_it_is_open() {
        let (open, _) = code_box(38000).await;
        let at = SocketAddr::new(LOCAL, open);
        let (server, asked) = adb(vec![Some(PAIRED)]).await;
        assert_eq!(pair_with(server, at, "012345").await, Ok(()));
        assert_eq!(*asked.lock().unwrap(), [format!("host:pair:012345:127.0.0.1:{open}")]);

        let (server, _) = adb(vec![Some(REFUSED)]).await;
        assert_eq!(pair_with(server, at, "012345").await, Err(AdbPairError::WrongCode));
        let (server, _) = adb(vec![Some("Failed: Unable to start pairing client.")]).await;
        assert_eq!(pair_with(server, at, "012345").await, Err(AdbPairError::Other));

        // The same words, with the box gone: nothing was wrong with the code.
        let gone = SocketAddr::new(LOCAL, 9);
        let (server, _) = adb(vec![Some(REFUSED)]).await;
        assert_eq!(pair_with(server, gone, "012345").await, Err(AdbPairError::NoCodeBox));
    }

    #[tokio::test]
    async fn an_adb_that_crashes_is_asked_once_more() {
        let (open, _) = code_box(39000).await;
        let at = SocketAddr::new(LOCAL, open);
        let (server, asked) = adb(vec![None, Some(PAIRED)]).await;
        assert_eq!(pair_with(server, at, "012345").await, Ok(()));
        assert_eq!(asked.lock().unwrap().len(), 2);

        let (server, asked) = adb(vec![None, None, Some(PAIRED)]).await;
        assert_eq!(pair_with(server, at, "012345").await, Err(AdbPairError::Other));
        assert_eq!(asked.lock().unwrap().len(), 2, "and only once");
        // The box closed meanwhile: a second try can't find anything out.
        let (server, asked) = adb(vec![None, Some(PAIRED)]).await;
        let gone = SocketAddr::new(LOCAL, 9);
        assert_eq!(pair_with(server, gone, "012345").await, Err(AdbPairError::Other));
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn nothing_is_sent_for_what_a_phone_wouldnt_show() {
        let (server, asked) = adb(vec![Some(PAIRED)]).await;
        for (code, port) in [("12345", None), ("12 456", None), ("1234:6", None), ("123456", Some(80))] {
            assert_eq!(pair(server, &[LOCAL], code, port).await, Err(AdbPairError::Invalid));
        }
        // Over the relay there is no address to pair with.
        assert_eq!(pair(server, &[], "123456", None).await, Err(AdbPairError::Unreachable));
        assert!(asked.lock().unwrap().is_empty());
    }
}
