// SPDX-License-Identifier: MPL-2.0
//! Elevated over USB (`docs/protocol/elevated-usb.md`).
//!
//! Elevated runs a small helper on the phone as Android's shell user. The
//! phone normally starts it through its own wireless debugging; a phone
//! plugged into a PC with USB debugging allowed can instead ask the PC to
//! start it, the way scrcpy starts its server. So can a phone on the same
//! network whose Wireless debugging has paired the PC, by naming the port
//! Wireless debugging listens on (`adb_wifi`). The PC
//! only runs the app's own helper and the app's own grants (checked in
//! [`ElevatedUsbStart::is_valid`]), and only on the phone that asked: over
//! that phone's own USB connection, or over an adb connection checked to be
//! that phone's. The helper runs as long as the PC holds its adb shell: until
//! the phone asks again, the cable comes out or the network goes, or the
//! node stops.

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{ElevatedUsbReady, ElevatedUsbStart, elevated, types},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

use crate::{
    adb_pair::AdbPairError,
    adb_wifi::Failure,
    dispatch::Responder,
    error::{Error, Result},
    events::NodeEvent,
    node::Shared,
    session::Session,
};

/// How long one grant may take.
const GRANT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the helper may take to say it's listening.
const READY_TIMEOUT: Duration = Duration::from_secs(15);

/// What keeps a PC from starting a phone's Elevated through its Wireless
/// debugging ([`Node::elevated_adb_problem`](crate::Node::elevated_adb_problem)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevatedAdbProblem {
    /// Wireless debugging is on, and no longer knows this PC's adb key.
    NotPaired,
    /// Wireless debugging is off.
    NotFound,
    /// The phone can't be reached from this PC's network.
    Unreachable,
    /// This PC has no adb.
    Missing,
    Other,
}

impl From<&Failure> for ElevatedAdbProblem {
    fn from(failure: &Failure) -> Self {
        match failure {
            Failure::NotPaired(_) => ElevatedAdbProblem::NotPaired,
            Failure::NotFound => ElevatedAdbProblem::NotFound,
            Failure::Unreachable(_) => ElevatedAdbProblem::Unreachable,
            Failure::Missing(_) => ElevatedAdbProblem::Missing,
            Failure::NotThisPhone(_) | Failure::Other(_) => ElevatedAdbProblem::Other,
        }
    }
}

/// How this PC last failed to reach a phone's Wireless debugging. The phone
/// asks again every so often; for a while ([`keep_for`]) it gets the same
/// answer, since nothing changed that another try would find.
pub(crate) struct Attempt {
    from: Vec<IpAddr>,
    port: Option<u16>,
    failure: Failure,
    /// Failures in a row.
    count: u32,
    at: Instant,
}

impl Attempt {
    /// Whether it still answers for a phone asking from `from`, naming `port`:
    /// another network or another port (it changes each time Wireless
    /// debugging turns on) calls for a new try. The phone reconnecting
    /// doesn't: a link that comes and goes would bring one each time.
    fn is_for(&self, from: &[IpAddr], port: Option<u16>) -> bool {
        self.port == port && self.from == from
    }

    fn is_fresh(&self) -> bool {
        self.at.elapsed() < keep_for(&self.failure, self.port.is_none(), self.count)
    }
}

/// How long the `count`th failure in a row is kept as the answer. Searching
/// goes through thousands of the phone's ports, so it's done less and less.
/// So is a phone that forgot this PC: it stays that way until its user does
/// something, and adb servers (34.0.5) crash after enough refusals.
fn keep_for(failure: &Failure, searching: bool, count: u32) -> Duration {
    let minutes: &[u64] = match failure {
        _ if searching => &[2, 4, 8, 15, 30],
        Failure::NotPaired(_) => &[1, 5, 15, 30],
        _ => return Duration::ZERO,
    };
    let at = (count.saturating_sub(1) as usize).min(minutes.len() - 1);
    Duration::from_secs(minutes[at] * 60)
}

/// What keeps this PC from starting `peer`'s Elevated, when it last tried.
pub(crate) fn problem(shared: &Shared, peer: &DeviceId) -> Option<ElevatedAdbProblem> {
    let attempts = shared.adb_attempts.lock().unwrap_or_else(|e| e.into_inner());
    let last = [false, true].into_iter().filter_map(|searching| attempts.get(&(*peer, searching)));
    last.max_by_key(|attempt| attempt.at).map(|attempt| (&attempt.failure).into())
}

/// Forgets why `peer`'s Wireless debugging couldn't be reached and has the
/// phone ask again now: its user says it's fixed.
pub(crate) async fn retry(shared: &Shared, session: &Session) -> Result<()> {
    forget_attempts(shared, session.peer, false);
    session.send(Envelope::empty(types::ELEVATED_USB_RETRY)).await
}

/// `started`: because its Elevated runs through this PC's adb now. That is
/// always told, so an app that asked the user to pair, perhaps before it was
/// restarted, hears that this is over.
fn forget_attempts(shared: &Shared, peer: DeviceId, started: bool) {
    let had = {
        let mut attempts = shared.adb_attempts.lock().unwrap_or_else(|e| e.into_inner());
        let named = attempts.remove(&(peer, false)).is_some();
        attempts.remove(&(peer, true)).is_some() || named
    };
    if had || started {
        shared.emit(NodeEvent::ElevatedAdbChanged { device: peer, started });
    }
}

/// Pairs this PC's adb with the Wireless debugging of `session`'s phone, using
/// the code it shows ([`crate::adb_pair`]), and has the phone ask for Elevated
/// right away.
pub(crate) async fn pair(
    shared: &Shared,
    session: &Session,
    code: &str,
    port: Option<u16>,
) -> std::result::Result<(), AdbPairError> {
    let server = shared.adb_server.ok_or(AdbPairError::Missing)?;
    let from: Vec<IpAddr> = session.remote_ip_addrs().iter().map(SocketAddr::ip).collect();
    let paired = crate::adb_pair::pair(server, &from, code, port).await;
    tracing::info!(peer = %session.peer.short(), result = ?paired, "pairing adb with Wireless debugging");
    // An adb that died halfway may have paired all the same, so the phone asks then too.
    if matches!(paired, Ok(()) | Err(AdbPairError::Other))
        && let Err(e) = retry(shared, session).await
    {
        tracing::info!(error = %e, "can't ask the phone to start Elevated again");
    }
    paired
}

/// The phone's side: asks `session`'s PC to start this phone's helper and
/// returns the port it listens on.
pub(crate) async fn start(session: &Session, request: ElevatedUsbStart) -> Result<u16> {
    if !request.is_valid() {
        return Err(Error::Protocol("invalid Elevated over USB request".into()));
    }
    let env = Envelope::new(types::ELEVATED_USB_START, &request)?;
    let reply = session.request(env, READY_TIMEOUT + GRANT_TIMEOUT * elevated::MAX_GRANTS as u32).await?;
    let ready: ElevatedUsbReady = reply.expect_body(types::OK)?;
    Ok(ready.port)
}

/// The PC's side of `elevated.usb.start`, and the phone's of `elevated.usb.retry`.
pub(crate) async fn handle(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<bool> {
    if env.t == types::ELEVATED_USB_RETRY {
        shared.emit(NodeEvent::ElevatedRetry { device: session.peer });
        return Ok(true);
    }
    if env.t != types::ELEVATED_USB_START {
        return Ok(false);
    }
    let peer = session.peer;
    let request: ElevatedUsbStart = env.body()?;
    let refusal = if !request.is_valid() {
        Some(Envelope::error(ErrorCode::BadMessage, "invalid Elevated over USB request"))
    } else if !shared.we_offer(elevated::USB) {
        Some(Envelope::error(ErrorCode::Unsupported, "this PC doesn't start Elevated over USB"))
    } else {
        None
    };
    if let Some(refusal) = refusal {
        rsp.send(refusal).await?;
        return Ok(true);
    }
    // Finding the phone, the grants and the helper take seconds, on a task of
    // their own: a phone that stops waiting doesn't leave a helper half started.
    let (shared, session) = (shared.clone(), session.clone());
    let started = tokio::spawn(async move { start_helper(&shared, &session, &request).await });
    let reply = match started.await {
        Ok(Ok(port)) => Envelope::new(types::OK, &ElevatedUsbReady { port })
            .unwrap_or_else(|_| Envelope::error(ErrorCode::Internal, "can't answer")),
        Ok(Err(refused)) => {
            let Refused { code, reason, known } = refused;
            if known {
                tracing::debug!(peer = %peer.short(), reason, "still can't start Elevated through adb");
            } else {
                tracing::info!(peer = %peer.short(), reason, "couldn't start Elevated through adb");
            }
            Envelope::error(code, reason)
        }
        Err(e) => Envelope::error(ErrorCode::Internal, e.to_string()),
    };
    rsp.send(reply).await?;
    Ok(true)
}

/// Why Elevated wasn't started.
struct Refused {
    code: ErrorCode,
    reason: String,
    /// It's what the last try ran into too.
    known: bool,
}

impl Refused {
    fn new(code: ErrorCode, reason: impl Into<String>) -> Self {
        Refused { code, reason: reason.into(), known: false }
    }
}

/// Finds the phone in adb, then starts its helper there. Returns the helper's port.
async fn start_helper(
    shared: &Arc<Shared>,
    session: &Session,
    request: &ElevatedUsbStart,
) -> std::result::Result<u16, Refused> {
    let peer = session.peer;
    // A cable only counts once this session's own handshake came over it.
    let usb = shared
        .usb_serials
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&peer)
        .cloned()
        .filter(|(_, _, port)| session.uses_usb_bridge_port(*port));
    let (serial, adb_addr, bridge_port) = match usb {
        Some((serial, adb_addr, port)) => (serial, adb_addr, Some(port)),
        // No cable: its Wireless debugging, if it's on and has paired this PC.
        None => {
            let Some(adb_addr) = shared.adb_server else {
                let why = "this phone isn't connected to this PC over USB";
                return Err(Refused::new(ErrorCode::Unsupported, why));
            };
            (over_wifi(shared, session, adb_addr, request).await?, adb_addr, None)
        }
    };
    let launched = launch(shared, peer, adb_addr, &serial, bridge_port, request).await;
    let port = launched.map_err(|why| Refused::new(ErrorCode::Internal, why))?;
    forget_attempts(shared, peer, true);
    tracing::info!(peer = %peer.short(), wireless = bridge_port.is_none(), "started Elevated through adb");
    Ok(port)
}

/// The adb serial of `session`'s phone over its Wireless debugging: at the
/// port it named, or the one this PC finds. A failure is remembered, and is
/// the answer for a while when the phone asks the same again.
async fn over_wifi(
    shared: &Shared,
    session: &Session,
    adb_addr: SocketAddr,
    request: &ElevatedUsbStart,
) -> std::result::Result<String, Refused> {
    let peer = session.peer;
    let port = request.adb_port;
    let mut from: Vec<IpAddr> = session.remote_ip_addrs().iter().map(SocketAddr::ip).collect();
    from.sort_unstable();
    from.dedup();
    let key = (peer, port.is_none());
    let refused = |failure: &Failure, known| Refused {
        code: ErrorCode::Unsupported,
        reason: format!("no USB cable, and {failure}"),
        known,
    };
    let before = {
        let attempts = shared.adb_attempts.lock().unwrap_or_else(|e| e.into_inner());
        match attempts.get(&key).filter(|a| a.is_for(&from, port)) {
            Some(last) if last.is_fresh() => return Err(refused(&last.failure, true)),
            last => last.map(|last| (last.failure.clone(), last.count)),
        }
    };
    let found = match port {
        Some(port) => crate::adb_wifi::route(adb_addr, &from, port, &request.apk).await,
        // The phone couldn't say its port: this PC looks for it, now and then.
        None => crate::adb_wifi::find(adb_addr, &from, &request.apk).await,
    };
    let failure = match found {
        Ok(serial) => return Ok(serial),
        Err(failure) => failure,
    };
    let known = before.as_ref().is_some_and(|(last, _)| *last == failure);
    let count = before.map_or(1, |(_, count)| count.saturating_add(1));
    let told = problem(shared, &peer);
    shared
        .adb_attempts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, Attempt { failure: failure.clone(), from, port, count, at: Instant::now() });
    if problem(shared, &peer) != told {
        shared.emit(NodeEvent::ElevatedAdbChanged { device: peer, started: false });
    }
    Err(refused(&failure, known))
}

/// Runs the grants, then starts the helper and keeps its shell open in a task
/// stored for `peer`. `bridge_port` is the USB tunnel it came through (none
/// over Wireless debugging). Returns the helper's port.
async fn launch(
    shared: &Arc<Shared>,
    peer: DeviceId,
    adb_addr: SocketAddr,
    serial: &str,
    bridge_port: Option<u16>,
    request: &ElevatedUsbStart,
) -> std::result::Result<u16, String> {
    for grant in &request.grants {
        run_to_end(adb_addr, serial, grant).await?;
    }
    let command = helper_command(&request.apk, &request.token);
    let stream = g7link_adb::shell(adb_addr, serial, &command).await.map_err(|e| e.to_string())?;
    let mut output = BufReader::new(stream);
    let mut first = String::new();
    tokio::time::timeout(READY_TIMEOUT, output.read_line(&mut first))
        .await
        .map_err(|_| "the helper didn't start in time".to_owned())?
        .map_err(|e| e.to_string())?;
    let port = parse_ready(&first).ok_or_else(|| format!("the helper said {:?}", first.trim()))?;
    // Holding the shell keeps the helper running; its output is only drained.
    let keep = tokio::spawn(async move {
        let mut sink = [0u8; 1024];
        while matches!(output.read(&mut sink).await, Ok(n) if n > 0) {}
    });
    // The cable may have been pulled, or another tunnel taken over, meanwhile.
    let still_active = !shared.cancel.is_cancelled()
        && bridge_port.is_none_or(|bridge_port| {
            let serials = shared.usb_serials.lock().unwrap_or_else(|e| e.into_inner());
            serials.get(&peer).is_some_and(|(s, a, p)| s == serial && *a == adb_addr && *p == bridge_port)
        });
    if !still_active {
        keep.abort();
        return Err("the USB connection ended".into());
    }
    if let Some(old) = shared.usb_helpers.lock().unwrap_or_else(|e| e.into_inner()).insert(peer, keep) {
        old.abort();
    }
    Ok(port)
}

/// Runs a short command and waits for it to finish.
async fn run_to_end(adb_addr: SocketAddr, serial: &str, command: &str) -> std::result::Result<(), String> {
    let mut stream = g7link_adb::shell(adb_addr, serial, command).await.map_err(|e| e.to_string())?;
    let mut ignored = Vec::new();
    tokio::time::timeout(GRANT_TIMEOUT, stream.read_to_end(&mut ignored))
        .await
        .map_err(|_| format!("{command:?} didn't finish"))?
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The shell command that starts the helper (both parts already checked).
fn helper_command(apk: &str, token: &str) -> String {
    format!("CLASSPATH={apk} app_process /system/bin {} {token}", elevated::HELPER_CLASS)
}

/// The port from the helper's first line, `ready <port>`.
fn parse_ready(line: &str) -> Option<u16> {
    line.trim().strip_prefix("ready ")?.parse().ok().filter(|p| *p > 0)
}

/// Stops every helper started over USB (the node is stopping).
pub(crate) fn stop_all(shared: &Shared) {
    for (_, helper) in shared.usb_helpers.lock().unwrap_or_else(|e| e.into_inner()).drain() {
        helper.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_the_answer_for_longer_each_time() {
        let minutes = |failure: &Failure, searching| {
            (1..=6).map(|count| keep_for(failure, searching, count).as_secs() / 60).collect::<Vec<_>>()
        };
        assert_eq!(minutes(&Failure::NotFound, true), [2, 4, 8, 15, 30, 30]);
        assert_eq!(minutes(&Failure::NotPaired(40000), false), [1, 5, 15, 30, 30, 30]);
        // At a port the phone named, what may have been the network's doing is tried again.
        assert_eq!(minutes(&Failure::Unreachable(String::new()), false), [0; 6]);
        assert_eq!(keep_for(&Failure::NotFound, true, 0), Duration::from_secs(120));
    }

    #[test]
    fn another_network_or_port_calls_for_a_new_try() {
        let home: IpAddr = "192.168.1.40".parse().unwrap();
        let attempt = Attempt {
            from: vec![home],
            port: Some(40000),
            failure: Failure::NotPaired(40000),
            count: 1,
            at: Instant::now(),
        };
        assert!(attempt.is_fresh() && attempt.is_for(&[home], Some(40000)));
        assert!(!attempt.is_for(&[home], Some(40001)));
        assert!(!attempt.is_for(&["10.0.0.40".parse().unwrap()], Some(40000)));
        assert!(!attempt.is_for(&[home], None));
    }

    #[test]
    fn the_helper_command_and_its_answer() {
        assert_eq!(
            helper_command("/data/app/~~a==/app.g7link-b==/base.apk", "00ff"),
            "CLASSPATH=/data/app/~~a==/app.g7link-b==/base.apk app_process /system/bin \
             app.g7link.android.elevated.InputServer 00ff"
        );
        assert_eq!(parse_ready("ready 41234\n"), Some(41234));
        assert_eq!(parse_ready("ready 0"), None);
        assert_eq!(parse_ready("can't listen: denied"), None);
        assert_eq!(parse_ready(""), None);
    }
}
