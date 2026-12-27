// SPDX-License-Identifier: GPL-3.0-or-later
//! Instant Hotspot, the PC's half: after the phone turns its hotspot on (Home's
//! Instant Hotspot, through Elevated), the PC joins it, using the Wi-Fi network
//! set for that phone in Settings. That's a network this PC has saved from when
//! the user joined the hotspot themselves once, so G7 Link never handles its
//! password. Without one, the network that shows up when the hotspot comes on
//! is learned instead.
//!
//! The PC also watches its own connection: when the internet has been gone a
//! little while and a linked phone can share its connection, it offers that
//! phone's hotspot; back in range of a known Wi-Fi network, it moves back and
//! turns off the hotspot it turned on.

mod turn_on;

use turn_on::{Ended, News};
pub use turn_on::{Tell, turn_on};

use crate::i18n::tr;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, Error, FeatureState, LinkState, Node, PhoneToggleValue};

use crate::{
    atomic_file,
    bridge::app::{describe, show_message},
    core_host,
    state::Changes,
    sys::{
        toast::{self, Toast},
        wifi::{self, Connectivity, InRange, Reach},
    },
};

/// How long the phone's hotspot has to show up.
const APPEAR_WITHIN: Duration = Duration::from_secs(45);
/// How long the PC has to finish joining it.
const JOIN_WITHIN: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_secs(2);

static NETWORKS: Mutex<Option<HashMap<DeviceId, String>>> = Mutex::new(None);
/// Phones whose hotspot the PC is looking for or joining right now.
static JOINING: Mutex<Vec<DeviceId>> = Mutex::new(Vec::new());

fn file() -> PathBuf {
    core_host::host().data_dir.join("hotspot.json")
}

fn load(path: &Path) -> HashMap<DeviceId, String> {
    atomic_file::read_json::<HashMap<String, String>>(path)
        .into_iter()
        .filter_map(|(k, v)| Some((k.parse().ok()?, v)))
        .collect()
}

fn save(path: &Path, networks: &HashMap<DeviceId, String>) -> std::io::Result<()> {
    let plain: HashMap<String, &String> = networks.iter().map(|(k, v)| (k.to_string(), v)).collect();
    atomic_file::write_json(path, &plain)
}

fn with_networks<T>(f: impl FnOnce(&mut HashMap<DeviceId, String>) -> T) -> T {
    let mut guard = NETWORKS.lock().unwrap_or_else(|e| e.into_inner());
    let networks = guard.get_or_insert_with(|| load(&file()));
    f(networks)
}

/// The Wi-Fi network the PC joins when `device` turns its hotspot on, if one is set.
pub fn network_for(device: DeviceId) -> Option<String> {
    with_networks(|n| n.get(&device).cloned())
}

/// Sets (or, with `None`, clears) the network for `device`'s hotspot.
pub fn set_network(device: DeviceId, network: Option<String>) {
    let snapshot = with_networks(|n| {
        match network.filter(|s| !s.trim().is_empty()) {
            Some(name) => n.insert(device, name),
            None => n.remove(&device),
        };
        n.clone()
    });
    if let Err(e) = save(&file(), &snapshot) {
        tracing::warn!(error = %e, "can't save the hotspot networks");
    }
    core_host::host().hub.changed(Changes::DEVICES);
}

/// The toast that offers a phone's hotspot.
pub const TOAST_GROUP: &str = "hotspot";
/// The offer, and in its place what becomes of it until the PC is on the hotspot.
const OFFER_KEY: &str = "offer";
const JOINED_KEY: &str = "joined";
const ACTION_USE: &str = "use";

/// How often the PC's connection is looked at.
const WATCH_EVERY: Duration = Duration::from_secs(10);
/// How long the internet has to be gone before a hotspot is offered: a blip isn't an outage.
const OFFLINE_FOR: Duration = Duration::from_secs(20);
/// How long into an outage phones that aren't connected can connect over Bluetooth. A phone looks
/// for this PC a few times within it (docs/protocol/bluetooth.md §4.1).
const PHONES_CONNECT_WITHIN: Duration = Duration::from_secs(150);
/// How long an answer from the internet, there or gone, stands while NetworkManager says there's none.
const ANSWER_STANDS: Duration = Duration::from_secs(30);
/// Not offered again for this long after the offer is dismissed.
const QUIET_AFTER_DISMISS: Duration = Duration::from_secs(30 * 60);
/// On a phone's hotspot, how often to look for a known Wi-Fi network to go back to.
const LOOK_FOR_WIFI_EVERY: Duration = Duration::from_secs(60);
/// How long the phone has to say its hotspot is on.
const TURN_ON_WITHIN: Duration = Duration::from_secs(20);
/// How long the user has to turn it on when they were asked to.
const ASKED_WITHIN: Duration = Duration::from_secs(90);
/// How long a click on the offer keeps it away while nothing comes of it: over Bluetooth the phone
/// takes up to 30 seconds to be reached and to answer, then its hotspot may not come on, and then
/// the user is asked to turn it on.
const TRY_WITHIN: Duration =
    Duration::from_secs(30 + TURN_ON_WITHIN.as_secs() + ASKED_WITHIN.as_secs() + JOIN_WITHIN.as_secs());
/// After asking the phone to turn its hotspot off, before joining Wi-Fi.
const SETTLE: Duration = Duration::from_secs(3);

struct Watch {
    offline_since: Option<Instant>,
    /// What asking the internet itself said last, while NetworkManager says there's none.
    answer: Option<Answer>,
    /// The phone whose hotspot is offered now.
    offered: Option<DeviceId>,
    /// The offer that was taken up, until something comes of it.
    attempt: Option<Attempt>,
    /// The phone whose attempt came to nothing in this outage. Its notification has "Try again":
    /// another offer on top would only repeat it.
    retry: Option<DeviceId>,
    /// The offer's notification, or what became of it, may still show.
    shown: bool,
    quiet_until: Option<Instant>,
    /// The network the PC was on when its internet went: not one to go back to by itself.
    left: Option<String>,
    /// The phone whose hotspot G7 Link turned on, to turn it off again.
    turned_on: Option<DeviceId>,
    /// While the PC is on a phone's hotspot: the data counted when it joined, and
    /// whether going back to Wi-Fi is up to G7 Link (it joined during an outage).
    joined: Option<Joined>,
    /// A network that showed up as a phone's hotspot came on, for that phone once the PC joins it.
    learning: Option<(DeviceId, String)>,
    last_wifi_look: Option<Instant>,
}

/// A click on "Use hotspot".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Attempt {
    device: DeviceId,
    clicked: Instant,
}

struct Joined {
    bytes: Option<u64>,
    goes_back: bool,
}

impl Watch {
    const fn new() -> Watch {
        Watch {
            offline_since: None,
            answer: None,
            offered: None,
            attempt: None,
            retry: None,
            shown: false,
            quiet_until: None,
            left: None,
            turned_on: None,
            joined: None,
            learning: None,
            last_wifi_look: None,
        }
    }

    /// The offer, or "Try again", was clicked: the attempt to make, if it still stood.
    fn clicked(&mut self, now: Instant) -> Option<Attempt> {
        let device = self.offered.take().or(self.retry)?;
        self.retry = None;
        let attempt = Attempt { device, clicked: now };
        self.attempt = Some(attempt);
        Some(attempt)
    }

    /// `attempt` came to nothing. One begun since goes on.
    fn failed(&mut self, attempt: Attempt) {
        if self.attempt.is_none_or(|a| a == attempt) {
            self.attempt = None;
            // The outage may have ended meanwhile, and with it the need to try again.
            self.retry = self.offline_since.map(|_| attempt.device);
        }
    }

    /// Whether there's room for an offer: none shows, none was dismissed lately, no attempt is
    /// under way and none waits to be tried again. An attempt ends here once its phone says its
    /// hotspot is on (`hotspot_on`), or after [`TRY_WITHIN`].
    fn may_offer(&mut self, hotspot_on: bool, now: Instant) -> bool {
        let under_way = |a: &Attempt| !hotspot_on && now.saturating_duration_since(a.clicked) < TRY_WITHIN;
        self.attempt = self.attempt.filter(under_way);
        let quiet = self.quiet_until.is_some_and(|until| now < until);
        self.offered.is_none() && self.attempt.is_none() && self.retry.is_none() && !quiet
    }

    /// What becomes of the offer now that the internet is gone (`offline`) or there. `left`: the
    /// network the PC is on without it.
    fn offer_step(
        &mut self,
        offline: bool,
        could_offer: bool,
        left: Option<String>,
        now: Instant,
    ) -> OfferStep {
        if !offline {
            self.offline_since = None;
            self.attempt = None;
            self.retry = None;
            return OfferStep::Withdraw;
        }
        if self.offline_since.is_none() {
            self.offline_since = Some(now);
            self.left = left;
        }
        if could_offer && outage_long_enough(self.offline_since, now) {
            OfferStep::Offer
        } else {
            OfferStep::Nothing
        }
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

fn watch<T>(f: impl FnOnce(&mut Watch) -> T) -> T {
    f(&mut WATCH.lock().unwrap_or_else(|e| e.into_inner()))
}

fn phone_name(device: DeviceId) -> String {
    core_host::host().hub.read(|s| s.name_of(&device)).unwrap_or_else(|| tr!("Hotspot", "your phone"))
}

/// Starts watching the PC's connection, for the life of the app.
pub fn start() {
    let spawned = std::thread::Builder::new().name("hotspot-watch".into()).spawn(|| {
        loop {
            std::thread::sleep(WATCH_EVERY);
            tick(Instant::now());
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "can't watch the connection for Instant Hotspot");
    }
}

/// Whether an outage that began at `since` has lasted long enough to offer a hotspot.
fn outage_long_enough(since: Option<Instant>, now: Instant) -> bool {
    since.is_some_and(|since| now.saturating_duration_since(since) >= OFFLINE_FOR)
}

/// Whether phones may connect over Bluetooth in an outage that began at `since`, or begins now.
fn phones_may_connect(since: Option<Instant>, now: Instant) -> bool {
    since.is_none_or(|since| now.saturating_duration_since(since) < PHONES_CONNECT_WITHIN)
}

/// Whether the internet was gone when it was asked at `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Answer {
    at: Instant,
    gone: bool,
}

/// Whether NetworkManager says there's no internet.
fn says_none(connectivity: Connectivity) -> bool {
    matches!(connectivity, Connectivity::None | Connectivity::Limited)
}

/// How old an answer from the internet may be and still count. `could_offer`: a hotspot could be
/// offered now; `offered`: one is.
fn answer_stands(could_offer: bool, offered: bool, offline_since: Option<Instant>, now: Instant) -> Duration {
    if could_offer && outage_long_enough(offline_since, now) {
        // The offer comes next, and is only made on an answer from this very tick.
        WATCH_EVERY
    } else if could_offer || offered {
        ANSWER_STANDS
    } else {
        // Nothing would be done with a new one.
        Duration::MAX
    }
}

/// Whether the internet is really gone; `None` while NetworkManager doesn't say so. Its word isn't
/// enough: after one slow check of its own, or while one of two networks has no route out, it says
/// "limited" for minutes while everything works. So the internet is asked too (`ask`; `None` when it
/// can't be): when NetworkManager starts saying so, and again once the last answer is as old as `stands`.
fn internet_gone(
    connectivity: Connectivity,
    last: Option<Answer>,
    now: Instant,
    stands: Duration,
    ask: impl FnOnce() -> Option<bool>,
) -> Option<Answer> {
    if !says_none(connectivity) {
        return None;
    }
    if last.is_some_and(|last| now.saturating_duration_since(last.at) < stands) {
        return last;
    }
    Some(Answer { at: now, gone: ask() != Some(true) })
}

/// Whether `device` says its hotspot is on.
fn says_hotspot_on(device: DeviceId) -> bool {
    core_host::node().and_then(|node| node.phone_toggles(device)).and_then(|t| t.hotspot) == Some(true)
}

/// A linked phone that can turn its hotspot on now, and whose hotspot isn't on already.
fn phone_to_offer() -> Option<DeviceId> {
    let node = core_host::node()?;
    core_host::host().hub.read(|s| {
        s.devices
            .iter()
            .find(|d| {
                let online = matches!(d.link, LinkState::Online { .. });
                let control = s.matrices.get(&d.id).and_then(|m| m.state("toggles.wifi"));
                let already_on = node.phone_toggles(d.id).and_then(|t| t.hotspot) == Some(true);
                // A phone with no network can be asked over Bluetooth.
                let over_bluetooth =
                    !online && node.ble_usable(d.id) && node.peer_offers(d.id, "toggles.wifi");
                let reachable = (online && control == Some(FeatureState::Available)) || over_bluetooth;
                reachable && !already_on
            })
            .map(|d| d.id)
    })
}

fn tick(now: Instant) {
    let connectivity = wifi::connectivity();
    let active = wifi::active_network();
    let networks = with_networks(|n| n.clone());
    let on_hotspot = active.as_ref().and_then(|a| networks.iter().find(|(_, n)| *n == a).map(|(d, _)| *d));

    // A hotspot learned when it came on, joined since from the Wi-Fi menu: it's that phone's now.
    let learned = watch(|w| {
        let network = w.learning.as_ref().map(|(_, n)| n);
        if network.is_some() && network == active.as_ref() { w.learning.take() } else { None }
    });
    if let Some((device, network)) = learned {
        set_network(device, Some(network));
    }

    let came_on = watch(|w| w.attempt).is_some_and(|a| says_hotspot_on(a.device));
    let (offered, may_offer, offline_since, last) =
        watch(|w| (w.offered.is_some(), w.may_offer(came_on, now), w.offline_since, w.answer));
    // Settled before the internet is asked, so that an offer is never made on an old answer.
    let could_offer = says_none(connectivity)
        && may_offer
        && on_hotspot.is_none()
        && phone_to_offer().is_some()
        && wifi::has_wifi();
    let stands = answer_stands(could_offer, offered, offline_since, now);
    let answer = internet_gone(connectivity, last, now, stands, wifi::internet_answers);
    let offline = answer.is_some_and(|a| a.gone);
    watch(|w| w.answer = answer);
    if offline && watch(|w| phones_may_connect(w.offline_since, now)) {
        // Phones with no network can connect over Bluetooth by the time the offer is taken up.
        crate::ble_link::internet_lost();
    }
    let just_joined = on_hotspot.is_some() && watch(|w| w.joined.is_none());
    let bytes = if just_joined { wifi::wifi_bytes() } else { None };
    let left = active.filter(|_| connectivity == Connectivity::Limited);
    let offer = watch(|w| {
        if on_hotspot.is_none() {
            w.joined = None;
        } else if w.joined.is_none() {
            let goes_back = w.offline_since.is_some() || w.turned_on.is_some();
            w.joined = Some(Joined { bytes, goes_back });
        }
        w.offer_step(offline, could_offer, left, now)
    });
    match offer {
        OfferStep::Offer => {
            if let Some(device) = phone_to_offer() {
                watch(|w| w.offered = Some(device));
                show_offer(device);
            }
        }
        OfferStep::Withdraw => {
            let shown = watch(|w| {
                w.offered = None;
                std::mem::take(&mut w.shown)
            });
            if shown {
                toast::remove(TOAST_GROUP, OFFER_KEY);
            }
        }
        OfferStep::Nothing => {}
    }

    if let Some(device) = on_hotspot {
        maybe_go_back(device, &networks, now);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfferStep {
    Offer,
    Withdraw,
    Nothing,
}

fn show_offer(device: DeviceId) {
    tracing::info!(peer = %device.short(), "no internet: offering a phone's hotspot");
    let body = tr!("Hotspot", "Use %1's hotspot?", phone_name(device));
    show_in_place(body, Some(tr!("Hotspot", "Use hotspot")), false);
}

/// Shows the offer, or in its place what became of it.
fn show_in_place(body: String, action: Option<String>, silent: bool) {
    watch(|w| w.shown = true);
    let title = tr!("Hotspot", "No internet");
    toast::show(notification(OFFER_KEY, title, body, action, silent));
}

fn notification(key: &str, title: String, body: String, action: Option<String>, silent: bool) -> Toast {
    Toast {
        device: TOAST_GROUP.into(),
        key: key.into(),
        title,
        body,
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: action.map(|label| (ACTION_USE.into(), label)).into_iter().collect(),
        reply: None,
        silent,
        progress: None,
        call: false,
    }
}

/// What the user did with the offer: a click or "Use hotspot" turns it on, and keeps the
/// offer away while that's under way; dismissing it keeps it away for a while. "Try again" on
/// one that came to nothing is the same click.
pub fn on_toast(dismissed: bool) {
    let now = Instant::now();
    if dismissed {
        watch(|w| {
            if w.offered.take().is_some() {
                w.quiet_until = Some(now + QUIET_AFTER_DISMISS);
            }
        });
        return;
    }
    let Some(attempt) = watch(|w| w.clicked(now)) else { return };
    tracing::info!(peer = %attempt.device.short(), "the offer of a phone's hotspot was taken up");
    core_host::spawn(async move {
        let gave_up = match turn_on(attempt.device, Tell::Notification).await {
            Ok(ended) => ended == Ended::GaveUp,
            Err(e) => {
                Tell::Notification.say(News::GaveUp, e);
                true
            }
        };
        if gave_up {
            watch(|w| w.failed(attempt));
        }
    });
}

/// The known Wi-Fi network to go back to from a phone's hotspot: saved, in range,
/// not a phone's hotspot, and not the one whose internet went.
fn wifi_to_go_back_to(
    in_range: &[InRange],
    saved: &[String],
    hotspots: &HashMap<DeviceId, String>,
    left: Option<&str>,
) -> Option<String> {
    let goes_back_to = |n: &&InRange| {
        let hotspot = hotspots.values().any(|h| *h == n.profile);
        !n.connected && saved.contains(&n.profile) && !hotspot && Some(n.profile.as_str()) != left
    };
    in_range.iter().find(goes_back_to).map(|n| n.profile.clone())
}

fn maybe_go_back(device: DeviceId, hotspots: &HashMap<DeviceId, String>, now: Instant) {
    let due = watch(|w| {
        let goes_back = w.joined.as_ref().is_some_and(|j| j.goes_back);
        let since_look = w.last_wifi_look.map(|at| now.saturating_duration_since(at));
        let looked = since_look.is_some_and(|d| d < LOOK_FOR_WIFI_EVERY);
        if !goes_back || looked {
            return None;
        }
        w.last_wifi_look = Some(now);
        Some(w.left.clone())
    });
    let Some(left) = due else { return };
    let (in_range, saved) = (wifi::in_range(true), wifi::saved_networks());
    let Some(home) = wifi_to_go_back_to(&in_range, &saved, hotspots, left.as_deref()) else { return };
    let (ours, joined) = watch(|w| (w.turned_on.take() == Some(device), w.joined.take()));
    let used = joined.and_then(|j| Some(wifi::wifi_bytes()?.saturating_sub(j.bytes?)));
    let name = phone_name(device);
    let turned_off = ours && turn_off_blocking(device);
    if turned_off {
        std::thread::sleep(SETTLE);
    }
    if let Err(e) = wifi::connect(&home) {
        tracing::info!(error = e, "couldn't go back to Wi-Fi from a phone's hotspot");
        return;
    }
    watch(|w| w.left = None);
    let message = match (turned_off, used) {
        (true, Some(bytes)) => {
            tr!("Hotspot", "Back on %1. %2's hotspot is off · %3 used", home, name, data_size(bytes))
        }
        (true, None) => tr!("Hotspot", "Back on %1. %2's hotspot is off.", home, name),
        (false, Some(bytes)) => {
            tr!("Hotspot", "Back on %1 · %2 used on the hotspot", home, data_size(bytes))
        }
        (false, None) => tr!("Hotspot", "Back on %1.", home),
    };
    show_message(message);
}

/// Asks the phone to turn its hotspot off, from a thread that isn't the runtime's.
fn turn_off_blocking(device: DeviceId) -> bool {
    let Some(node) = core_host::node() else { return false };
    core_host::host()
        .runtime
        .block_on(node.set_phone_toggle(device, "hotspot".into(), PhoneToggleValue::Bool(false)))
        .is_ok()
}

fn data_size(bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    if bytes >= 1000 * MB {
        format!("{:.1} GB", bytes as f64 / (1000 * MB) as f64)
    } else {
        format!("{} MB", bytes.div_ceil(MB))
    }
}

#[cfg(test)]
mod tests;
