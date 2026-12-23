// SPDX-License-Identifier: GPL-3.0-or-later
//! How sharp a mirroring is: the size and bitrate the phone is asked for.

use std::sync::Mutex;

use g7link_core::{DeviceId, MIRROR_SCREEN, MirrorStart};

use crate::core_host;

/// How sharp the screen and app windows are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Balanced,
    Sharper,
    Smoother,
}

impl Quality {
    pub fn parse(name: &str) -> Quality {
        match name {
            "sharper" => Quality::Sharper,
            "smoother" => Quality::Smoother,
            _ => Quality::Balanced,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Quality::Balanced => "balanced",
            Quality::Sharper => "sharper",
            Quality::Smoother => "smoother",
        }
    }
}

/// The whole screen's size and bitrate. The frame rate stays, as recording relies
/// on it. Over the relay it's always Balanced, which may be the phone's mobile data.
pub(super) fn screen_options(quality: Quality, on_relay: bool) -> MirrorStart {
    match (quality, on_relay) {
        (Quality::Sharper, false) => MirrorStart { max_size: 4096, bitrate: 20_000_000, ..OPTIONS },
        (Quality::Smoother, false) => MirrorStart { max_size: 1280, bitrate: 4_000_000, ..OPTIONS },
        _ => OPTIONS,
    }
}

pub(super) fn app_options(quality: Quality, on_relay: bool) -> MirrorStart {
    let options = screen_options(quality, on_relay);
    // App displays are limited to 1920 pixels by Android's app-window path.
    MirrorStart { max_size: options.max_size.min(OPTIONS.max_size), ..options }
}

/// The phone is away: on the relay, or over Tailscale (likely on mobile
/// data). Sharper and Smoother start at Balanced then, as on the relay.
pub(super) fn on_relay(device: &DeviceId) -> bool {
    use g7link_core::ConnectionPath::{Relay, Tailscale};
    core_host::host().hub.read(|s| {
        s.devices.iter().any(|d| {
            d.id == *device
                && matches!(d.link, g7link_core::LinkState::Online { path: Relay | Tailscale, .. })
        })
    })
}

/// Whether a stream that ended should be asked for again at Balanced: Sharper or
/// Smoother was asked for, the phone started, and no picture ever came, which is
/// how a phone's encoder refusing that size looks from here.
pub(super) fn retry_at_balanced(unproven: bool, showing: bool) -> bool {
    unproven && showing
}

/// Phones asked for a quality other than Balanced that haven't sent a picture yet.
static UNPROVEN_QUALITY: Mutex<Option<std::collections::HashSet<DeviceId>>> = Mutex::new(None);

pub(super) fn set_unproven(device: DeviceId, unproven: bool) -> bool {
    let mut set = UNPROVEN_QUALITY.lock().unwrap_or_else(|e| e.into_inner());
    let set = set.get_or_insert_with(Default::default);
    if unproven { !set.insert(device) } else { set.remove(&device) }
}

/// What the PC asks for: the phone scales its screen to fit.
pub(super) const OPTIONS: MirrorStart = MirrorStart {
    max_size: 1920,
    fps: 60,
    bitrate: 8_000_000,
    audio: true,
    session: MIRROR_SCREEN,
    app: None,
    stay_awake: false,
    screen_off: false,
    watch: None,
    sound_only: false,
    apps_only: false,
    agent: None,
};
