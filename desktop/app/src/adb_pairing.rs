// SPDX-License-Identifier: GPL-3.0-or-later
//! The pop-up that pairs this PC's adb with a phone's Wireless debugging,
//! using the code the phone shows. It opens by itself, once, when a phone's
//! Elevated can't start because its Wireless debugging refuses this PC
//! (Android forgets a paired computer after 7 days), and whenever the user
//! asks for it on the Apps page. While a full-screen window is in front, or
//! another question is open, it waits.

use std::{sync::Mutex, time::Duration};

use g7link_core::{AdbPairError, DeviceId, ElevatedAdbProblem, LinkState, NodeEvent};

use crate::{
    core_host,
    settings::{self, AdbPhone},
    state::{AppState, Changes},
};

/// How often a pop-up that waits looks whether it can open.
const LOOK_EVERY: Duration = Duration::from_secs(4);
/// How long the pop-up says the phone is paired before it closes.
const PAIRED_FOR: Duration = Duration::from_millis(1800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// For the user to type the code, after `problem` if it isn't the first.
    Code {
        problem: Option<AdbPairError>,
    },
    Pairing,
    Paired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Popup {
    device: DeviceId,
    phase: Phase,
    /// Nothing tells whether a full-screen window is in front: the main
    /// window asks for attention instead of coming forward.
    quiet: bool,
}

/// The pop-up, and the phones it is still to open for.
#[derive(Debug, Default)]
struct Pairing {
    popup: Option<Popup>,
    waiting: Vec<DeviceId>,
    watching: bool,
    /// Counts the codes sent, so an answer only goes to the one asking.
    turn: u64,
}

static PAIRING: Mutex<Option<Pairing>> = Mutex::new(None);

fn pairing<T>(f: impl FnOnce(&mut Pairing) -> T) -> T {
    f(PAIRING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

impl Pairing {
    /// Has the pop-up open for `device` when it can. True when nobody looks
    /// for that moment yet.
    fn wait_for(&mut self, device: DeviceId) -> bool {
        if self.popup.is_some_and(|p| p.device == device) || self.waiting.contains(&device) {
            return false;
        }
        self.waiting.push(device);
        !std::mem::replace(&mut self.watching, true)
    }

    /// The phone to open for now, of those `still` refusing this PC.
    /// `None` with nobody left to wait for ends the looking.
    fn next(
        &mut self,
        still: impl Fn(&DeviceId) -> bool,
        ready: impl Fn(&DeviceId) -> bool,
    ) -> Option<DeviceId> {
        self.waiting.retain(still);
        self.watching = !self.waiting.is_empty();
        if self.popup.is_some() {
            return None;
        }
        self.waiting.iter().copied().find(ready)
    }

    fn open(&mut self, device: DeviceId, quiet: bool) {
        self.waiting.retain(|d| *d != device);
        self.turn += 1;
        self.popup = Some(Popup { device, phase: Phase::Code { problem: None }, quiet });
    }

    /// The code is on its way: which answer to wait for, and from whom.
    fn start(&mut self) -> Option<(DeviceId, u64)> {
        let popup = self.popup.as_mut().filter(|p| matches!(p.phase, Phase::Code { .. }))?;
        popup.phase = Phase::Pairing;
        self.turn += 1;
        Some((popup.device, self.turn))
    }

    /// True when the pop-up says now that the phone is paired.
    fn answered(&mut self, turn: u64, answer: Result<(), AdbPairError>) -> bool {
        let Some(popup) = self.popup.as_mut().filter(|_| self.turn == turn) else { return false };
        popup.phase = match answer {
            Ok(()) => Phase::Paired,
            Err(problem) => Phase::Code { problem: Some(problem) },
        };
        answer.is_ok()
    }

    /// `device` lets this PC in: there's nothing to ask, and a pop-up that
    /// still does says so. True when one changed.
    fn over(&mut self, device: DeviceId) -> bool {
        self.waiting.retain(|d| *d != device);
        match &mut self.popup {
            Some(popup) if popup.device == device && popup.phase != Phase::Paired => {
                popup.phase = Phase::Paired;
                self.turn += 1;
                true
            }
            _ => false,
        }
    }

    /// Closes the pop-up (`device`'s only, if given). True when it was open.
    fn close(&mut self, device: Option<DeviceId>) -> bool {
        if device.is_some_and(|device| self.popup.is_none_or(|p| p.device != device)) {
            return false;
        }
        self.turn += 1;
        self.popup.take().is_some()
    }
}

/// Whether the pop-up opens by itself: `phone` refuses this PC, and its user
/// hasn't been asked since it last let it in.
fn asks_by_itself(problem: Option<ElevatedAdbProblem>, phone: AdbPhone) -> bool {
    problem == Some(ElevatedAdbProblem::NotPaired) && !phone.asked
}

fn refuses(device: &DeviceId) -> bool {
    let problem = core_host::node().and_then(|node| node.elevated_adb_problem(device));
    asks_by_itself(problem, settings::adb_phone(&device.to_string()))
}

pub fn on_event(event: &NodeEvent) {
    match event {
        NodeEvent::ElevatedAdbChanged { device, started: true } => {
            remember(device, AdbPhone { known: true, asked: false });
            if pairing(|p| p.over(*device)) {
                core_host::host().hub.changed(Changes::MIRROR);
                close_soon();
            }
        }
        NodeEvent::ElevatedAdbChanged { device, started: false } => {
            if refuses(device) && pairing(|p| p.wait_for(*device)) {
                core_host::spawn(look_for_a_moment());
            }
        }
        NodeEvent::DeviceRemoved(device) => {
            remember(device, AdbPhone::default());
            let closed = pairing(|p| {
                p.waiting.retain(|d| d != device);
                p.close(Some(*device))
            });
            if closed {
                core_host::host().hub.changed(Changes::MIRROR);
            }
        }
        _ => {}
    }
}

/// Opens the pop-up for each phone waiting, one at a time, as soon as it isn't
/// in the way.
async fn look_for_a_moment() {
    loop {
        let hub = &core_host::host().hub;
        let ready = |device: &DeviceId| {
            hub.read(|s| {
                !is_asking(s)
                    && s.devices.iter().any(|d| d.id == *device && matches!(d.link, LinkState::Online { .. }))
            })
        };
        let (next, more) = pairing(|p| (p.next(refuses, ready), p.watching));
        if let Some(device) = next {
            // Asks the desktop over D-Bus.
            let in_front = tokio::task::spawn_blocking(full_screen_in_front).await.unwrap_or(None);
            if in_front != Some(true) {
                open(device, in_front.is_none());
            }
        } else if !more {
            return;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Whether a phone already waits for an answer in the main window.
fn is_asking(s: &AppState) -> bool {
    s.ringing_from.is_some()
        || s.remote_prompt.is_some()
        || s.agents_prompt.is_some()
        || s.agent_sessions_prompt.is_some()
        || s.agent_reply_prompt.is_some()
        || s.ble_prompt.is_some()
        || s.pc_mirror_prompt.is_some()
}

/// Whether a full-screen window has the focus; `None` when nothing tells.
fn full_screen_in_front() -> Option<bool> {
    if !crate::sys::shell_windows::has_states() {
        return None;
    }
    let windows = crate::sys::shell_windows::list()?;
    Some(windows.iter().any(|w| w.focused && w.fullscreen))
}

/// Opens the pop-up for `device` (its user asked for it, or it's time to).
pub fn open(device: DeviceId, quiet: bool) {
    pairing(|p| p.open(device, quiet));
    let phone = settings::adb_phone(&device.to_string());
    remember(&device, AdbPhone { asked: true, ..phone });
    core_host::host().hub.changed(Changes::MIRROR);
}

/// Closes the pop-up. It doesn't open by itself again until the phone has let
/// this PC in and then forgotten it once more.
pub fn close() {
    if pairing(|p| p.close(None)) {
        core_host::host().hub.changed(Changes::MIRROR);
    }
}

/// Closes a pop-up that says the phone is paired, once that could be read:
/// also when the main window, and the pop-up in it, has closed since.
fn close_soon() {
    let turn = pairing(|p| p.turn);
    core_host::spawn(async move {
        tokio::time::sleep(PAIRED_FOR).await;
        if pairing(|p| p.turn == turn && p.close(None)) {
            core_host::host().hub.changed(Changes::MIRROR);
        }
    });
}

/// Pairs with the phone the pop-up is for, using the `code` it shows, and the
/// `port` too when the user typed one.
pub fn pair(code: String, port: &str) {
    let Some((device, turn)) = pairing(Pairing::start) else { return };
    core_host::host().hub.changed(Changes::MIRROR);
    let port = typed_port(port);
    core_host::spawn(async move {
        let answer = match (core_host::node(), port) {
            (Some(node), Ok(port)) => node.elevated_pair(device, code.trim(), port).await,
            (_, Err(problem)) => Err(problem),
            (None, _) => Err(AdbPairError::Other),
        };
        if answer.is_ok() {
            remember(&device, AdbPhone { known: true, asked: false });
        }
        let paired = pairing(|p| p.answered(turn, answer));
        core_host::host().hub.changed(Changes::MIRROR);
        if paired {
            close_soon();
        }
    });
}

fn typed_port(text: &str) -> Result<Option<u16>, AdbPairError> {
    match text.trim() {
        "" => Ok(None),
        text if text.bytes().all(|b| b.is_ascii_digit()) => {
            text.parse().map(Some).map_err(|_| AdbPairError::Invalid)
        }
        _ => Err(AdbPairError::Invalid),
    }
}

/// The pop-up for QML, as JSON: `{}` when closed, else `{ device, name, known,
/// quiet, phase ("code", "pairing", "paired"), problem }`.
pub fn json() -> String {
    let Some(popup) = pairing(|p| p.popup) else { return "{}".into() };
    let name = core_host::host().hub.read(|s| s.name_of(&popup.device)).unwrap_or_default();
    let (phase, problem) = match popup.phase {
        Phase::Code { problem } => ("code", problem.map(problem_name).unwrap_or_default()),
        Phase::Pairing => ("pairing", ""),
        Phase::Paired => ("paired", ""),
    };
    serde_json::json!({
        "device": popup.device.to_string(),
        "name": name,
        "known": settings::adb_phone(&popup.device.to_string()).known,
        "quiet": popup.quiet,
        "phase": phase,
        "problem": problem,
    })
    .to_string()
}

fn problem_name(problem: AdbPairError) -> &'static str {
    match problem {
        AdbPairError::Invalid => "invalid",
        AdbPairError::WrongCode => "wrongCode",
        AdbPairError::NoCodeBox => "noCodeBox",
        AdbPairError::Unreachable => "unreachable",
        AdbPairError::Missing => "missing",
        AdbPairError::Other => "other",
    }
}

/// Keeps what's known about `device`, here and in the settings file.
fn remember(device: &DeviceId, phone: AdbPhone) {
    if !settings::set_adb_phone(&device.to_string(), phone) {
        return;
    }
    static WRITING: Mutex<()> = Mutex::new(());
    let spawned = std::thread::Builder::new().name("save-adb-phones".into()).spawn(|| {
        let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let dir = &core_host::host().data_dir;
        let mut saved = settings::Settings::load(dir);
        saved.adb_phones = settings::adb_phones();
        if let Err(e) = saved.save(dir) {
            tracing::warn!(error = %e, "can't save which phones were asked to pair");
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "can't save which phones were asked to pair");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(n: u8) -> DeviceId {
        DeviceId([n; 32])
    }

    #[test]
    fn it_opens_by_itself_once_each_time_a_phone_forgets_this_pc() {
        let refused = Some(ElevatedAdbProblem::NotPaired);
        let fresh = AdbPhone { known: true, asked: false };
        assert!(asks_by_itself(refused, fresh));
        assert!(asks_by_itself(refused, AdbPhone::default()), "never paired: asked once too");
        assert!(!asks_by_itself(refused, AdbPhone { asked: true, ..fresh }), "asked, and dismissed");
        assert!(!asks_by_itself(None, fresh));
        for other in [
            ElevatedAdbProblem::NotFound,
            ElevatedAdbProblem::Unreachable,
            ElevatedAdbProblem::Missing,
            ElevatedAdbProblem::Other,
        ] {
            assert!(!asks_by_itself(Some(other), fresh), "a code doesn't help with {other:?}");
        }
    }

    #[test]
    fn it_waits_for_its_moment_and_opens_for_one_phone_at_a_time() {
        let (a, b) = (phone(1), phone(2));
        let mut p = Pairing::default();
        assert!(p.wait_for(a), "somebody has to look now");
        assert!(!p.wait_for(a) && !p.wait_for(b), "and only one does");
        assert_eq!(p.next(|_| true, |_| false), None, "something is in the way");
        assert!(p.watching);
        assert_eq!(p.next(|_| true, |_| true), Some(a));
        p.open(a, false);
        assert_eq!(p.next(|_| true, |_| true), None, "one pop-up at a time");
        assert!(!p.wait_for(a), "it's open already");
        assert!(p.close(None));
        assert_eq!(p.next(|_| true, |_| true), Some(b));
        // Its cable came meanwhile.
        assert_eq!(p.next(|_| false, |_| true), None);
        assert!(!p.watching && p.wait_for(b), "the next one has to look again");
    }

    #[test]
    fn an_answer_only_counts_for_the_code_that_asked() {
        let a = phone(1);
        let mut p = Pairing::default();
        assert_eq!(p.start(), None, "nothing is open");
        p.open(a, false);
        let (device, turn) = p.start().unwrap();
        assert_eq!(device, a);
        assert_eq!(p.start(), None, "one code at a time");
        assert!(!p.answered(turn, Err(AdbPairError::WrongCode)));
        let wrong = Phase::Code { problem: Some(AdbPairError::WrongCode) };
        assert_eq!(p.popup.unwrap().phase, wrong);

        let (_, turn) = p.start().unwrap();
        assert!(p.close(None));
        p.open(a, false);
        assert!(!p.answered(turn, Ok(())));
        assert_eq!(p.popup.unwrap().phase, Phase::Code { problem: None }, "closed and opened since");

        let (_, turn) = p.start().unwrap();
        assert!(p.answered(turn, Ok(())));
        assert_eq!(p.popup.unwrap().phase, Phase::Paired);
    }

    #[test]
    fn a_cable_ends_it_without_a_code() {
        let (a, b) = (phone(1), phone(2));
        let mut p = Pairing::default();
        p.open(a, false);
        let (_, turn) = p.start().unwrap();
        assert!(!p.over(b));
        assert!(p.over(a) && !p.over(a));
        assert!(!p.answered(turn, Err(AdbPairError::NoCodeBox)));
        assert_eq!(p.popup.unwrap().phase, Phase::Paired, "the code no longer matters");
        assert!(!p.close(Some(b)) && p.close(Some(a)), "unpairing it closes its pop-up only");
        p.wait_for(b);
        p.over(b);
        assert_eq!(p.next(|_| true, |_| true), None);
    }

    #[test]
    fn a_port_is_digits_or_nothing() {
        assert_eq!(typed_port(" "), Ok(None));
        assert_eq!(typed_port("38701 "), Ok(Some(38701)));
        for bad in ["65536", "-1", "+1", "38701a", "192.168.1.40:38701"] {
            assert_eq!(typed_port(bad), Err(AdbPairError::Invalid), "{bad}");
        }
    }
}
