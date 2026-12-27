// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning a phone's hotspot on and joining it, and telling the user how it goes.

use super::*;

/// Where the user is told what becomes of turning a hotspot on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tell {
    /// In the window, which has the button that asked.
    Window,
    /// In the offer's place: the window is likely closed.
    Notification,
}

/// What there is to tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum News {
    /// The phone is being asked.
    Asking,
    /// The user has something to do; this PC is looking for the hotspot meanwhile.
    ToDo,
    /// It came to nothing.
    GaveUp,
    Joined,
}

impl Tell {
    pub(super) fn say(self, news: News, message: String) {
        match (self, news) {
            // The button shows it's on its way.
            (Tell::Window, News::Asking) => {}
            (Tell::Window, _) => show_message(message),
            (Tell::Notification, News::Joined) => {
                toast::remove(TOAST_GROUP, OFFER_KEY);
                toast::show(notification(JOINED_KEY, message, String::new(), None, false));
            }
            (Tell::Notification, News::GaveUp) => {
                show_in_place(message, Some(tr!("Hotspot", "Try again")), false);
            }
            // The answer to a click just made.
            (Tell::Notification, News::Asking) => show_in_place(message, None, true),
            (Tell::Notification, News::ToDo) => show_in_place(message, None, false),
        }
    }
}

/// How turning a hotspot on ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Joined,
    /// Its network showed up, and this PC needs the user to pick it once.
    Shown,
    GaveUp,
}

/// What asking the phone came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    /// It's turning its hotspot on.
    Turning,
    /// It can't by itself, so it's asking on its screen.
    OnScreen,
    /// It never heard, or didn't answer.
    Unreachable,
    /// It said no: an older app, or its quick settings are off for this PC.
    Refused,
}

impl Asked {
    pub(super) fn of(answer: &Result<(), Error>) -> Asked {
        match answer {
            Ok(()) => Asked::Turning,
            // The phone's own "failed": it asks its user then.
            Err(Error::Protocol(_)) => Asked::OnScreen,
            Err(Error::Offline | Error::Timeout | Error::Network(_)) => Asked::Unreachable,
            Err(_) => Asked::Refused,
        }
    }
}

/// Turns on `device`'s hotspot and joins it: the network set for it, or the one that shows up
/// when it comes on. Where the phone can't, the user is asked to, and this PC looks for the
/// hotspot either way. What happens is told as it does; an error, for the window that asked,
/// when the phone wasn't reached or said no.
pub async fn turn_on(device: DeviceId, tell: Tell) -> Result<Ended, String> {
    let node = core_host::node().ok_or_else(|| tr!("Hotspot", "G7 Link isn't ready yet."))?;
    let name = phone_name(device);
    tell.say(News::Asking, tr!("Hotspot", "Asking %1 to turn on its hotspot…", name));
    let known = network_for(device);
    let before = if known.is_none() {
        tokio::task::spawn_blocking(|| wifi::in_range(false)).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let answer = node.set_phone_toggle(device, "hotspot".into(), PhoneToggleValue::Bool(true)).await;
    let asked = Asked::of(&answer);
    tracing::info!(peer = %device.short(), ?asked, error = ?answer.as_ref().err(), "asked a phone for its hotspot");
    if let (Tell::Window, Asked::Unreachable | Asked::Refused, Err(error)) = (tell, asked, &answer) {
        return Err(describe(error));
    }
    if matches!(asked, Asked::Turning | Asked::OnScreen) {
        watch(|w| w.turned_on = Some(device));
    }

    let came_on = asked == Asked::Turning && came_on(&node, device).await;
    if !came_on {
        // Home's button showed it on from the click.
        let latest = node.phone_toggles(device);
        core_host::host().hub.update(|s| s.set_toggles(device, latest));
        tell.say(
            News::ToDo,
            match asked {
                Asked::OnScreen => {
                    tr!("Hotspot", "Turn on %1's hotspot: the phone is asking on its screen.", name)
                }
                Asked::Unreachable => {
                    tr!("Hotspot", "Can't reach %1. Turn on its hotspot, and this PC joins it.", name)
                }
                Asked::Turning | Asked::Refused => tr!(
                    "Hotspot",
                    "%1's hotspot didn't turn on. Turn it on from the phone, and this PC joins it.",
                    name
                ),
            },
        );
    }
    let appear_within = if came_on { APPEAR_WITHIN } else { ASKED_WITHIN };
    let joined = tokio::task::spawn_blocking(move || {
        let Some(_joining) = Joining::begin(device) else { return Ended::Shown };
        match known {
            Some(network) => join_known(device, &network, appear_within, tell),
            None => learn(device, &before, appear_within, tell),
        }
    });
    let ended = joined.await.unwrap_or(Ended::GaveUp);
    tracing::info!(peer = %device.short(), ?ended, "a phone's hotspot");
    if ended == Ended::GaveUp && !came_on {
        watch(|w| w.turned_on = None);
    }
    Ok(ended)
}

/// Whether `device` says its hotspot is on, within [`TURN_ON_WITHIN`]. It's taken to be when the
/// phone doesn't say what its hotspot does, or left this PC's reach: its Wi-Fi may go for it.
async fn came_on(node: &Node, device: DeviceId) -> bool {
    let started = Instant::now();
    loop {
        match node.phone_toggles(device).and_then(|t| t.hotspot) {
            Some(false) if in_touch(node, device) => {
                if started.elapsed() >= TURN_ON_WITHIN {
                    return false;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            _ => return true,
        }
    }
}

/// Whether `device` can tell this PC what its hotspot does now.
fn in_touch(node: &Node, device: DeviceId) -> bool {
    let online = |d: &crate::state::DeviceView| d.id == device && matches!(d.link, LinkState::Online { .. });
    node.ble_linked(device) || core_host::host().hub.read(|s| s.devices.iter().any(online))
}

/// This PC's search for a phone's hotspot: one at a time for each phone.
pub(super) struct Joining(DeviceId);

impl Joining {
    pub(super) fn begin(device: DeviceId) -> Option<Joining> {
        let mut joining = JOINING.lock().unwrap_or_else(|e| e.into_inner());
        if joining.contains(&device) {
            return None;
        }
        joining.push(device);
        Some(Joining(device))
    }
}

impl Drop for Joining {
    fn drop(&mut self) {
        JOINING.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| *d != self.0);
    }
}

/// Of the networks that weren't in range `before`, the one that's the phone's hotspot:
/// the only new one, or the new one named after the phone.
pub(super) fn new_network(before: &[InRange], after: &[InRange], phone: &str) -> Option<String> {
    let fresh: Vec<&str> = after
        .iter()
        .map(|n| n.profile.as_str())
        .filter(|n| !before.iter().any(|b| b.profile == *n))
        .collect();
    if let [only] = fresh.as_slice() {
        return Some((*only).to_owned());
    }
    let phone = phone.to_lowercase();
    if phone.is_empty() {
        return None;
    }
    let named: Vec<&str> = fresh.into_iter().filter(|n| n.to_lowercase().contains(&phone)).collect();
    match named.as_slice() {
        [only] => Some((*only).to_owned()),
        _ => None,
    }
}

/// Finds the network that shows up as `device`'s hotspot comes on, and joins it when
/// this PC knows its password; otherwise asks the user to pick it once.
fn learn(device: DeviceId, before: &[InRange], appear_within: Duration, tell: Tell) -> Ended {
    let name = phone_name(device);
    let started = Instant::now();
    let found = loop {
        let after = wifi::in_range(true);
        if let Some(network) = new_network(before, &after, &name) {
            break Some(network);
        }
        if started.elapsed() >= appear_within {
            break None;
        }
        std::thread::sleep(LOOK_EVERY);
    };
    let Some(network) = found else {
        let message = tr!("Hotspot", "%1's hotspot didn't show up. Pick it in the Wi-Fi menu.", name);
        tell.say(News::GaveUp, message);
        return Ended::GaveUp;
    };
    if !wifi::saved_networks().contains(&network) {
        watch(|w| w.learning = Some((device, network.clone())));
        let message = tr!(
            "Hotspot",
            "Pick %1 in the Wi-Fi menu once. This PC joins %2's hotspot by itself after that.",
            network,
            name
        );
        tell.say(News::ToDo, message);
        return Ended::Shown;
    }
    set_network(device, Some(network.clone()));
    join_known(device, &network, APPEAR_WITHIN, tell)
}

/// Joins `network`, `device`'s hotspot, once it shows up.
fn join_known(device: DeviceId, network: &str, appear_within: Duration, tell: Tell) -> Ended {
    let name = phone_name(device);
    let (news, message) = match join(&System, network, appear_within, JOIN_WITHIN) {
        JoinOutcome::Already | JoinOutcome::Joined => {
            (News::Joined, tr!("Hotspot", "Connected to %1's hotspot.", name))
        }
        JoinOutcome::NotFound => (
            News::GaveUp,
            tr!(
                "Hotspot",
                "%1's hotspot didn't show up. Check that it's on, then pick %2 in the Wi-Fi menu.",
                name,
                network
            ),
        ),
        JoinOutcome::Failed(e) => {
            tracing::warn!(error = e, "couldn't join the phone's hotspot");
            let message =
                tr!("Hotspot", "Couldn't join %1's hotspot. Pick %2 in the Wi-Fi menu.", name, network);
            (News::GaveUp, message)
        }
    };
    tell.say(news, message);
    if news == News::Joined { Ended::Joined } else { Ended::GaveUp }
}

/// What the PC needs from Wi-Fi, so joining can be tested without changing networks.
pub(crate) trait Wifi {
    fn scan(&self);
    fn reach(&self, profile: &str) -> Reach;
    fn connect(&self, profile: &str) -> Result<(), String>;
    fn wait(&self, d: Duration);
}

struct System;

impl Wifi for System {
    fn scan(&self) {
        crate::sys::wifi::scan();
    }
    fn reach(&self, profile: &str) -> Reach {
        crate::sys::wifi::reach(profile)
    }
    fn connect(&self, profile: &str) -> Result<(), String> {
        crate::sys::wifi::connect(profile)
    }
    fn wait(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JoinOutcome {
    Already,
    Joined,
    /// The hotspot never showed up in time.
    NotFound,
    Failed(String),
}

/// Waits for `profile` to come into range, joins it, and waits for the join to finish.
pub(crate) fn join(
    wifi: &impl Wifi,
    profile: &str,
    appear_within: Duration,
    join_within: Duration,
) -> JoinOutcome {
    if wifi.reach(profile) == Reach::Connected {
        return JoinOutcome::Already;
    }
    let started = Instant::now();
    let mut waited = Duration::ZERO;
    loop {
        wifi.scan();
        wifi.wait(LOOK_EVERY);
        waited += LOOK_EVERY;
        match wifi.reach(profile) {
            Reach::Connected => return JoinOutcome::Joined,
            Reach::InRange => break,
            Reach::NotInRange if waited >= appear_within || started.elapsed() > appear_within * 2 => {
                return JoinOutcome::NotFound;
            }
            Reach::NotInRange => {}
        }
    }
    if let Err(e) = wifi.connect(profile) {
        return JoinOutcome::Failed(e);
    }
    let mut joining = Duration::ZERO;
    while joining < join_within {
        wifi.wait(LOOK_EVERY);
        joining += LOOK_EVERY;
        if wifi.reach(profile) == Reach::Connected {
            return JoinOutcome::Joined;
        }
    }
    JoinOutcome::Failed("the join didn't finish".into())
}
