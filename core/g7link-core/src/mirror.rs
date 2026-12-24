// SPDX-License-Identifier: MPL-2.0
//! Screen mirroring (docs/protocol/mirror.md): a PC asks a phone for its
//! screen; once the phone's user agrees, the phone streams encoded video
//! on a stream of its own, which the PC decodes and shows.
//!
//! The phone side keeps latency low over throughput: when the network
//! can't keep up, frames are dropped (never queued for long) and the
//! encoder is asked for a keyframe to start clean from.
//!
//! When the PC asks for it and the phone can, the phone's sound comes on a
//! second stream (PCM). Its packets are dropped only once QUIC takes no more,
//! which is megabytes later: on a link slower than the sound it waits there,
//! and the PC drops what comes too late to play.
//!
//! Each mirroring is a session the PC numbers: 0 for the phone's screen,
//! others for apps the phone runs on displays of their own (Elevated), each
//! in a window of its own on the PC.

mod clock;
mod messages;
mod sound_source;
mod stream;
mod viewer;

use std::sync::Arc;

use g7link_protocol::{
    DeviceId,
    messages::{MirrorAudioConfig, MirrorConfig, mirror},
};

/// Send priorities: sound before video, as a gap in it is the more
/// noticeable; both after control, the lanes and RPCs ([`crate::lane::priority_of`]).
pub(crate) use crate::lane::{AUDIO_PRIORITY, VIDEO_PRIORITY};
use crate::node::Shared;

pub(crate) use messages::{handle, notice};
pub use sound_source::SoundCaptureFigures;
pub(crate) use sound_source::SoundSources;
pub(crate) use stream::open;
pub use stream::{MirrorSend, MirrorStream};
pub(crate) use viewer::{
    act, apps, input, power, receive, receive_audio, request_keyframe, resize, sound, start, stop,
};

/// The device toggle that allows phone-to-PC mirroring for a device.
pub(crate) const TOGGLE: &str = "mirroring";
/// The per-device toggle that allows PC-to-phone reverse mirroring (off by default).
pub const PC_MIRROR_TOGGLE: &str = "pc_mirror";

/// The per-device toggle that lets agents on a PC use the apps a phone's user
/// is building (`mirror.act`), on both devices.
pub const AGENT_APPS_TOGGLE: &str = "agent_apps";

fn agent_apps_allowed(shared: &Shared, peer: &DeviceId) -> bool {
    shared.toggle_on(peer, TOGGLE) && shared.toggle_on(peer, AGENT_APPS_TOGGLE)
}

fn is_local_desktop(shared: &Shared) -> bool {
    let local = shared.local.read().unwrap_or_else(|e| e.into_inner());
    matches!(crate::features::role_of(&local.device), Some(crate::features::Role::Desktop))
}

fn pc_mirror_allowed(shared: &Shared, peer: &DeviceId) -> bool {
    shared.toggle_on(peer, PC_MIRROR_TOGGLE)
        || shared.pc_mirror_sessions.lock().unwrap_or_else(|e| e.into_inner()).contains(peer)
}

/// What the PC's app gets of a mirroring stream. Called from the core's
/// threads; must return quickly (hand the work to a thread of its own).
pub trait MirrorSink: Send + Sync {
    /// The stream's format: first, and again when it changes.
    fn config(&self, config: MirrorConfig);
    /// Encoded video (Annex B), `keyframe` when it starts fresh.
    fn packet(&self, keyframe: bool, time_us: u64, data: Vec<u8>);
    /// The stream ended (the phone stopped, or the connection dropped).
    fn ended(&self);
    /// The sound's format: first on the sound stream, and when it changes.
    fn audio_config(&self, _config: MirrorAudioConfig) {}
    /// Sound, in that format.
    fn audio(&self, _time_us: u64, _data: Vec<u8>) {}
    /// The sound stream ended.
    fn audio_ended(&self) {}
    /// A newer estimate of the sender's clock (the one its packets' `time` is
    /// on) against this device's `CLOCK_MONOTONIC`: the sender's minus ours,
    /// and the round trip it was timed over, both in microseconds. Phones
    /// showing a PC's screen only.
    fn clock(&self, _offset_us: i64, _rtt_us: u32) {}
}

impl std::fmt::Debug for dyn MirrorSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MirrorSink")
    }
}

impl Shared {
    /// A new stop signal for the PC's reader of `peer`'s video or sound
    /// stream (`op`) of a mirroring.
    fn new_mirror_stop(&self, peer: &DeviceId, mirroring: u32, op: &'static str) -> Arc<tokio::sync::Notify> {
        let signal = Arc::new(tokio::sync::Notify::new());
        let replaced = self
            .mirror_stops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((*peer, mirroring, op), signal.clone());
        // A stream this one replaces stops: nothing else could reach it now.
        if let Some(replaced) = replaced {
            replaced.notify_one();
        }
        signal
    }

    fn clear_mirror_stop(
        &self,
        peer: &DeviceId,
        mirroring: u32,
        op: &'static str,
        signal: &Arc<tokio::sync::Notify>,
    ) -> bool {
        let mut stops = self.mirror_stops.lock().unwrap_or_else(|e| e.into_inner());
        if stops.get(&(*peer, mirroring, op)).is_some_and(|cur| Arc::ptr_eq(cur, signal)) {
            stops.remove(&(*peer, mirroring, op));
            true
        } else {
            false
        }
    }

    /// Stops showing (and playing) a mirroring of `peer` here (kept until
    /// the readers see it).
    pub(crate) fn stop_showing(&self, peer: &DeviceId, mirroring: u32) {
        let stops = self.mirror_stops.lock().unwrap_or_else(|e| e.into_inner());
        for op in [mirror::OP_VIDEO, mirror::OP_AUDIO] {
            if let Some(signal) = stops.get(&(*peer, mirroring, op)) {
                signal.notify_one();
            }
        }
    }

    /// Stops showing (and playing) all mirror sessions of `peer` here and
    /// returns the session IDs that were active.
    pub(crate) fn stop_showing_all(&self, peer: &DeviceId) -> Vec<u32> {
        let stops = self.mirror_stops.lock().unwrap_or_else(|e| e.into_inner());
        let mut sessions = Vec::new();
        for ((p, mirroring, _), signal) in stops.iter() {
            if p == peer {
                signal.notify_one();
                if !sessions.contains(mirroring) {
                    sessions.push(*mirroring);
                }
            }
        }
        sessions
    }

    pub(crate) fn record_outgoing_mirror_session(&self, peer: DeviceId, session: u32) {
        self.outgoing_mirror_sessions.lock().unwrap_or_else(|e| e.into_inner()).insert((peer, session));
    }

    pub(crate) fn remove_outgoing_mirror_session(&self, peer: &DeviceId, session: u32) {
        self.outgoing_mirror_sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&(*peer, session));
    }

    pub(crate) fn take_outgoing_mirror_sessions(&self, peer: &DeviceId) -> Vec<u32> {
        let mut set = self.outgoing_mirror_sessions.lock().unwrap_or_else(|e| e.into_inner());
        let sessions: Vec<u32> = set.iter().filter(|(p, _)| p == peer).map(|(_, s)| *s).collect();
        for s in &sessions {
            set.remove(&(*peer, *s));
        }
        sessions
    }
}

#[cfg(test)]
mod tests;
