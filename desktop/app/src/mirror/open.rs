// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking a phone for its screen or an app in a window of its own, for the user or an
//! agent; resizing, reopening and closing it.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use g7link_core::{DeviceId, Error, MIRROR_SCREEN, MirrorAgent, MirrorStart};

use super::{
    AgentUse, NEXT_SESSION, Phase, Shown, Window,
    apps::{elevated_help, record_recent},
    capture::{clear_window_buffers, stop_recording},
    input::{keyboard_device, set_remote_keyboard},
    power::{follow_app_windows, muted, power},
    quality::{OPTIONS, app_options, on_relay, screen_options, set_unproven},
    set_phase, state,
};
use crate::{
    bridge::{app::describe, native::ffi},
    core_host,
    i18n::tr,
    state::Changes,
};

/// Asks the phone for its screen.
pub fn start(device: DeviceId) {
    if keyboard_device() == Some(device) {
        set_remote_keyboard(None);
    }
    let window = Window::screen(device);
    ffi::video_clear(&window.key());
    let (stay_awake, screen_off) = state(|s| {
        // The phone's screen starts as it's set to, unless app windows already turned it off.
        s.reset_screen_off(&device);
        if s.windows
            .insert(window, Shown { phase: Phase::Asking, app: None, pkg: None, agent: None })
            .is_some()
        {
            *s.raised.entry(window).or_default() += 1;
        }
        power(s, &device)
    });
    let options = screen_options(crate::settings::mirror_quality(), on_relay(&device));
    set_unproven(device, options.max_size != OPTIONS.max_size);
    request(window, MirrorStart { stay_awake, screen_off, ..options });
}

/// Opens one of the phone's apps in a window of its own. An app that's
/// already open isn't opened twice: its window comes to the front (an ended
/// one is used again).
pub fn start_app(device: DeviceId, pkg: String, label: String) {
    let window = state(|s| {
        let existing = s
            .windows
            .iter()
            .find(|(w, shown)| {
                w.device == device && shown.agent.is_none() && shown.pkg.as_deref() == Some(pkg.as_str())
            })
            .map(|(w, shown)| (*w, matches!(shown.phase, Phase::Asking | Phase::Showing)));
        if let Some((window, open)) = existing {
            *s.raised.entry(window).or_default() += 1;
            if open {
                return None;
            }
        }
        record_recent(s, &device, &pkg);
        let window = existing.map_or_else(
            || Window { device, session: NEXT_SESSION.fetch_add(1, Ordering::Relaxed) },
            |(window, _)| window,
        );
        s.reset_screen_off(&device);
        let shown = Shown { phase: Phase::Asking, app: Some(label), pkg: Some(pkg.clone()), agent: None };
        s.windows.insert(window, shown);
        Some((window, power(s, &device)))
    });
    let Some((window, (stay_awake, screen_off))) = window else {
        core_host::host().hub.changed(Changes::MIRROR);
        return;
    };
    let options = app_options(crate::settings::mirror_quality(), on_relay(&device));
    ffi::video_clear(&window.key());
    request(
        window,
        MirrorStart {
            audio: false,
            session: window.session,
            app: Some(pkg),
            stay_awake,
            screen_off,
            ..options
        },
    );
}

/// Opens one of the phone's apps for an agent, always in a window of its own.
pub fn start_app_for_agent(device: DeviceId, pkg: String, label: String, agent: AgentUse) -> Window {
    let window = Window { device, session: NEXT_SESSION.fetch_add(1, Ordering::Relaxed) };
    let who = MirrorAgent { name: agent.agent.clone(), thread: agent.thread.clone() };
    let (stay_awake, screen_off) = state(|s| {
        s.reset_screen_off(&device);
        let shown =
            Shown { phase: Phase::Asking, app: Some(label), pkg: Some(pkg.clone()), agent: Some(agent) };
        s.windows.insert(window, shown);
        power(s, &device)
    });
    let options = app_options(crate::settings::mirror_quality(), on_relay(&device));
    ffi::video_clear(&window.key());
    request(
        window,
        MirrorStart {
            audio: false,
            session: window.session,
            app: Some(pkg),
            stay_awake,
            screen_off,
            agent: Some(who),
            ..options
        },
    );
    window
}

fn with_agent(window: Window, change: impl FnOnce(&mut AgentUse)) {
    let changed = state(|s| {
        let Some(agent) = s.windows.get_mut(&window).and_then(|w| w.agent.as_mut()) else { return false };
        let before = agent.clone();
        change(agent);
        *agent != before
    });
    if changed {
        core_host::host().hub.changed(Changes::MIRROR);
    }
}

/// The user takes the app an agent uses over, or gives it back.
pub fn set_yours(window: Window, yours: bool) {
    with_agent(window, |a| {
        if yours && !a.yours {
            a.taken = a.taken.wrapping_add(1);
        }
        a.yours = yours;
    });
    state(|s| {
        if yours && s.windows.contains_key(&window) {
            s.active_window = Some(window);
        } else if s.active_window == Some(window) {
            s.active_window = None;
        }
    });
}

/// Shows the app an agent uses in a window of its own, or beside its chat.
pub fn set_floating(window: Window, floating: bool) {
    with_agent(window, |a| a.floating = floating);
}

/// Whether the user has the app `window` shows instead of the agent that
/// opened it, and how many times they took it over; `None` once it closed or
/// is no agent's.
pub fn taken_over(window: &Window) -> Option<(bool, u32)> {
    state(|s| {
        let shown = s.windows.get(window)?;
        match shown.phase {
            Phase::Ended(_) => None,
            _ => shown.agent.as_ref().map(|a| (a.yours, a.taken)),
        }
    })
}

/// Whether `window` shows app `pkg`.
pub fn is_app(window: &Window, pkg: &str) -> bool {
    state(|s| s.windows.get(window).is_some_and(|w| w.pkg.as_deref() == Some(pkg)))
}

/// Reopens a mirroring window that ended (the screen or an app window).
pub fn reopen(window: Window) {
    if window.session == MIRROR_SCREEN {
        start(window.device);
        return;
    }
    let pkg = state(|s| {
        s.reset_screen_off(&window.device);
        let shown = s.windows.get_mut(&window)?;
        let pkg = shown.pkg.clone()?;
        shown.phase = Phase::Asking;
        // The user's own from here on.
        shown.agent = None;
        record_recent(s, &window.device, &pkg);
        Some((pkg, power(s, &window.device)))
    });
    let Some((pkg, (stay_awake, screen_off))) = pkg else { return };
    let options = app_options(crate::settings::mirror_quality(), on_relay(&window.device));
    ffi::video_clear(&window.key());
    request(
        window,
        MirrorStart {
            audio: false,
            session: window.session,
            app: Some(pkg),
            stay_awake,
            screen_off,
            ..options
        },
    );
}

/// Resizes an app window's display on the phone (`width` and `height` are the
/// window's logical dimensions on the PC).
pub fn resize(window: Window, width: u32, height: u32) {
    if window.session == MIRROR_SCREEN || width < 120 || height < 120 {
        return;
    }
    let (mut w, mut h) = (width.saturating_mul(2), height.saturating_mul(2));
    let longest = w.max(h);
    if longest > OPTIONS.max_size {
        w = (u64::from(w) * u64::from(OPTIONS.max_size) / u64::from(longest)) as u32;
        h = (u64::from(h) * u64::from(OPTIONS.max_size) / u64::from(longest)) as u32;
    }
    let w = (w & !1).clamp(240, 4096);
    let h = (h & !1).clamp(240, 4096);
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        if let Err(e) = node.mirror_resize(window.device, window.session, w, h).await {
            tracing::debug!(error = %e, "resize didn't reach the phone");
        }
    });
}

/// Each window's latest request's number, so an earlier request's timer
/// can't end a retry of the same window. Numbers never repeat, so a window's
/// entry can go when it closes.
static ATTEMPTS: Mutex<Option<HashMap<Window, u64>>> = Mutex::new(None);
static ATTEMPT_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_attempt(window: Window) -> u64 {
    let n = ATTEMPT_SEQ.fetch_add(1, Ordering::Relaxed);
    ATTEMPTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(window, n);
    n
}

fn is_latest_attempt(window: Window, attempt: u64) -> bool {
    ATTEMPTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(&window)) == Some(&attempt)
}

pub(super) fn request(window: Window, mut options: MirrorStart) {
    // An app window's start can't carry these (`MirrorStart::is_valid`), so
    // asking with them failed every app window after one was turned on
    // (#124). The phone takes them with `mirror.power` once the window shows
    // (see `on_event`).
    if options.app.is_some() {
        options.stay_awake = false;
        options.screen_off = false;
    }
    if muted() {
        options.audio = false;
    }
    let attempt = next_attempt(window);
    if window.session == MIRROR_SCREEN {
        crate::phone_sound::stop_for_window(window.device);
    }
    core_host::host().hub.changed(Changes::MIRROR);
    let Some(node) = core_host::node() else { return };
    let app = options.app.is_some();
    core_host::spawn(async move {
        if let Err(e) = node.mirror_start(window.device, options).await {
            let reason = match e {
                Error::Denied => tr!("Mirror", "Mirroring is turned off for this phone."),
                Error::Declined => tr!("Mirror", "The phone is locked. Unlock it, then try again."),
                Error::Unsupported if app => elevated_help(&window.device),
                Error::Unsupported => {
                    tr!(
                        "Mirror",
                        "This phone's app doesn't share its screen yet. Update G7 Link on the phone."
                    )
                }
                Error::Offline | Error::NotPaired => tr!("Mirror", "The phone isn't connected."),
                e => describe(&e),
            };
            set_phase(window, Phase::Ended(Some(reason)));
            return;
        }
        // An app window has no prompt to wait for on the phone: its first frame comes within
        // seconds, or the phone couldn't start it (its stream then ends with no picture).
        if app {
            // Now rather than with its picture: an app that already plays when
            // its sound is asked for makes Android start it over.
            follow_app_windows(window.device);
            tokio::time::sleep(APP_START_TIMEOUT).await;
            let stuck = is_latest_attempt(window, attempt)
                && state(|s| s.windows.get(&window).is_some_and(|w| w.phase == Phase::Asking));
            if stuck {
                tracing::warn!(session = window.session, "an app window never started on the phone");
                node.mirror_stop(window.device, window.session).await;
                set_phase(
                    window,
                    Phase::Ended(Some(tr!(
                        "Mirror",
                        "The app didn't open on the phone. Try again, or open G7 Link on the phone to check Wireless debugging."
                    ))),
                );
                follow_app_windows(window.device);
            }
        }
    });
}

/// How long an app window may take to show its first frame.
const APP_START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Stops a mirroring (its window closed).
pub fn stop(window: Window) {
    stop_recording(window);
    clear_window_buffers(&window);
    if let Some(attempts) = ATTEMPTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        attempts.remove(&window);
    }
    state(|s| {
        s.windows.remove(&window);
        s.notices.remove(&window);
        s.raised.remove(&window);
        if !s.mirroring(&window.device) {
            s.screen_off.remove(&window.device);
        }
    });
    ffi::video_clear(&window.key());
    core_host::host().hub.changed(Changes::MIRROR);
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        node.mirror_stop(window.device, window.session).await;
        // After the stop, so a screen window's sound is gone before the app
        // windows ask for it again.
        follow_app_windows(window.device);
    });
}
