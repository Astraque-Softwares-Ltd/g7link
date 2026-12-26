// SPDX-License-Identifier: GPL-3.0-or-later
//! Shares the PC's display with a paired phone over `mirror` / `video` (session 0).
//! Encodes H.264 or HEVC with FFmpeg or OpenH264, and handles remote touch,
//! keyboard, and pointer input.

#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use g7link_core::{DeviceId, KeyMod, MirrorInput, MirrorStart, mirror_keys};

use crate::{core_host, sys};

mod encoder;
mod openh264;
mod pacing;
mod pixels;
pub(crate) mod portal;
mod screencast;
mod size;
mod sound;
mod still;
mod stream;
#[cfg(test)]
mod tests;
mod x11;

pub(crate) use encoder::ScreenEncoder;
use openh264::openh264_enc_api;
pub(crate) use pacing::monotonic_us;
pub(crate) use pixels::bgra_to_nv12;
use screencast::is_wayland_screencast_available;
pub(crate) use screencast::{pipewire_capture_installed, release_screencast, uses_screencast};
pub(crate) use size::target_dimensions;
pub use sound::set_mute_while_watched;
pub(crate) use still::{FeedFrame, RECORD_MAX_EDGE, ScreenFeed, grab_still};
use stream::run_capture_loop;
use x11::x11_api;
pub(crate) use x11::{capture_x11, primary_screen_dimensions, x11_available};

struct ActiveSession {
    peer: DeviceId,
    stop: Arc<AtomicBool>,
    force_keyframe: Arc<AtomicBool>,
    /// Play on phone: the phone watches a player, and its input is ignored.
    watching: bool,
}

static ACTIVE: Mutex<Option<ActiveSession>> = Mutex::new(None);

/// Returns the device currently viewing this PC's screen, if any.
pub fn active_peer() -> Option<DeviceId> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.peer)
}

/// Whether this PC's screen is currently being shared with a phone.
pub fn is_active() -> bool {
    active_peer().is_some()
}

/// Whether this PC's display session supports screen capture for `mirror.capture`.
///
/// Linux needs an H.264 encoder and either X11 or the ScreenCast portal with PipeWire.
pub fn is_capture_available() -> bool {
    {
        let can_encode = openh264_enc_api().is_some();
        #[cfg(linux_ffmpeg_video)]
        let can_encode = can_encode || {
            static HARDWARE_AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *HARDWARE_AVAILABLE.get_or_init(|| {
                crate::sys::video_encoder::Encoder::new("h264", 320, 240, 30, 1_000_000).is_ok()
            })
        };
        if !can_encode {
            return false;
        }
        let has_x11 = std::env::var_os("DISPLAY").is_some() && x11_api().is_some();
        has_x11 || is_wayland_screencast_available()
    }
}

/// Whether a phone watches one of this PC's players (Play on phone).
pub fn is_watching() -> bool {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.watching)
}

/// Stops a phone watching one of this PC's players. That ends the
/// session: a watching session is the one capture there is.
pub fn stop_watching() {
    let peer =
        ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|s| s.watching).map(|s| s.peer);
    if let Some(peer) = peer {
        stop_for(&peer);
    }
}

/// Starts or replaces the active PC-to-phone screen mirror stream for `peer`.
pub fn start(peer: DeviceId, options: MirrorStart) {
    // The same phone asking again replaced its own stream: telling it to
    // stop could land after the new one starts and end that.
    stop_session(Some(peer));
    let stop = Arc::new(AtomicBool::new(false));
    let force_keyframe = Arc::new(AtomicBool::new(false));
    {
        let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(ActiveSession {
            peer,
            stop: Arc::clone(&stop),
            force_keyframe: Arc::clone(&force_keyframe),
            watching: options.watch.is_some(),
        });
    }
    core_host::host().hub.changed(crate::state::Changes::REMOTE);
    core_host::refresh_capabilities();

    let stop_on_failure = Arc::clone(&stop);
    if let Err(e) = std::thread::Builder::new()
        .name("g7link-pc-mirror".into())
        .spawn(move || run_capture_loop(peer, options, stop, force_keyframe))
    {
        // Not a session that claims to share with nothing behind it.
        tracing::warn!(error = %e, "can't start sharing this PC's screen");
        cleanup_session(&stop_on_failure);
    }
}

/// Stops PC-to-phone mirroring if `peer` matches the active viewer.
pub fn stop_for(peer: &DeviceId) {
    let stopped = {
        let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|s| &s.peer == peer)
            && let Some(s) = guard.take()
        {
            s.stop.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    };
    if stopped {
        sys::input::release_held_buttons();
        crate::input_share::leave_remote();
        core_host::host().hub.changed(crate::state::Changes::REMOTE);
        core_host::refresh_capabilities();
    }
}

/// Stops any active PC-to-phone mirroring session.
pub fn stop_all() {
    stop_session(None);
}

/// Stops the active session, telling its phone unless it's `replaced_by`.
fn stop_session(replaced_by: Option<DeviceId>) {
    let stopped = {
        let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.take() {
            s.stop.store(true, Ordering::SeqCst);
            Some(s.peer)
        } else {
            None
        }
    };
    if let Some(peer) = stopped {
        sys::input::release_held_buttons();
        crate::input_share::leave_remote();
        if let Some(node) = core_host::node()
            && replaced_by != Some(peer)
        {
            node.set_pc_mirror_session_allowed(peer, false);
            core_host::spawn(async move {
                node.mirror_stop(peer, g7link_core::MIRROR_SCREEN).await;
            });
        }
        core_host::host().hub.changed(crate::state::Changes::REMOTE);
        core_host::refresh_capabilities();
    }
}

/// Requests an immediate IDR keyframe for `peer`.
pub fn request_keyframe(peer: &DeviceId) {
    let guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_ref()
        && &s.peer == peer
    {
        s.force_keyframe.store(true, Ordering::SeqCst);
    }
}

/// Injects touch, scroll, key, or text input from a phone viewing the PC screen.
/// The core only passes it on from a phone whose remote input is on.
pub fn handle_input(peer: &DeviceId, session: u32, input: MirrorInput) {
    if session != g7link_core::MIRROR_SCREEN {
        return;
    }
    if active_peer() != Some(*peer) || is_watching() {
        return;
    }
    let _ = crate::input_share::enter_remote(*peer);
    match input {
        MirrorInput::Touch { action, x, y } => {
            sys::input::mirror_touch(action, x, y);
        }
        MirrorInput::Scroll { x, y, dx, dy } => {
            sys::input::move_absolute(x, y);
            sys::input::scroll(dx, dy);
        }
        MirrorInput::Text { text } => {
            sys::input::type_text(&text);
        }
        MirrorInput::Key { key } => match key.as_str() {
            mirror_keys::BACK => sys::input::press_key("escape", &[]),
            mirror_keys::HOME => sys::input::press_key("a", &[KeyMod::Win]),
            mirror_keys::RECENTS => sys::input::press_key("task_view", &[]),
            mirror_keys::ENTER => sys::input::press_key("enter", &[]),
            mirror_keys::BACKSPACE => sys::input::press_key("backspace", &[]),
            mirror_keys::DELETE => sys::input::press_key("delete", &[]),
            mirror_keys::LEFT => sys::input::press_key("left", &[]),
            mirror_keys::RIGHT => sys::input::press_key("right", &[]),
            mirror_keys::UP => sys::input::press_key("up", &[]),
            mirror_keys::DOWN => sys::input::press_key("down", &[]),
            mirror_keys::TAB => sys::input::press_key("tab", &[]),
            mirror_keys::NOTIFICATIONS => sys::input::press_key("n", &[KeyMod::Win]),
            _ => {}
        },
        MirrorInput::Gamepad { .. } => {}
    }
}

pub fn on_event(event: &g7link_core::NodeEvent) {
    match event {
        g7link_core::NodeEvent::LinkChanged { device, link: g7link_core::LinkState::Offline { .. } }
        | g7link_core::NodeEvent::DeviceRemoved(device) => {
            stop_for(device);
        }
        g7link_core::NodeEvent::PcMirrorRequested { .. } => {
            core_host::host().hub.update(|s| s.apply(event));
            crate::bridge::app::request_activation();
        }
        _ => {}
    }
}

unsafe fn dl_sym<T: Copy>(lib: *mut std::ffi::c_void, name: &std::ffi::CStr) -> Option<T> {
    let raw = unsafe { libc::dlsym(lib, name.as_ptr()) };
    if raw.is_null() { None } else { Some(unsafe { std::mem::transmute_copy(&raw) }) }
}

fn cleanup_session(stop: &Arc<AtomicBool>) {
    let removed = {
        let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|s| Arc::ptr_eq(&s.stop, stop)) {
            guard.take().is_some()
        } else {
            false
        }
    };
    if removed {
        core_host::host().hub.changed(crate::state::Changes::REMOTE);
        core_host::refresh_capabilities();
    }
}
