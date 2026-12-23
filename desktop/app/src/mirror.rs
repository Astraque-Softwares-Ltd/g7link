// SPDX-License-Identifier: GPL-3.0-or-later
//! A phone's screen on this PC (docs/protocol/mirror.md): asks the phone,
//! decodes its video on a thread of its own and hands each picture to the
//! mirror window's `VideoView`. Only the newest picture is shown; when the
//! decoder falls behind or loses its place, the phone is asked for a
//! keyframe. The phone's sound, when it sends it, plays on the PC's
//! speakers.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, MIRROR_SCREEN, MirrorStart, NodeEvent};

use crate::{core_host, i18n::tr, state::Changes};

mod apps;
mod capture;
mod gamepad;
mod input;
mod open;
mod power;
mod quality;
#[cfg(test)]
mod tests;
mod video;

use apps::SavedWindows;
pub use apps::{
    Apps, apps, elevated_problem, geometry, load_apps, palette_apps, recent_apps, retry_elevated,
    save_geometry,
};
use capture::{clear_window_buffers, stop_recording};
pub use capture::{
    is_recording, recording_started_ms, screenshot_clipboard, screenshot_file, toggle_recording,
};
use gamepad::ensure_gamepad_loop;
pub use input::{
    drop_files, enter_window, input, keyboard_device, keyboard_paste, keyboard_press, keyboard_text,
    leave_window, note_remote_clipboard, request_control, set_remote_keyboard, sync_clipboard_for_device,
    sync_clipboard_on_focus, toggle_remote_keyboard,
};
use open::request;
pub use open::{
    is_app, reopen, resize, set_floating, set_yours, start, start_app, start_app_for_agent, stop, taken_over,
};
use power::power;
pub use power::{
    follow_app_windows, has_sound, muted, remember_screen_off, screen_off, set_muted, set_screen_off,
    set_stay_awake, stay_awake,
};
pub use quality::Quality;
use quality::{OPTIONS, retry_at_balanced, set_unproven};
pub use video::{sink, stop_decoders};

/// How long an in-window status notice stays visible.
const NOTICE_DURATION: Duration = Duration::from_secs(3);

/// A mirroring on this PC: a phone and the session, 0 for its screen,
/// others for its apps in windows of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Window {
    pub device: DeviceId,
    pub session: u32,
}

impl Window {
    pub fn screen(device: DeviceId) -> Window {
        Window { device, session: MIRROR_SCREEN }
    }

    /// Its name for QML and for `VideoView`'s stream: `<device>/<session>`.
    pub fn key(&self) -> String {
        format!("{}/{}", self.device, self.session)
    }

    pub fn parse(key: &str) -> Option<Window> {
        let (device, session) = key.split_once('/')?;
        Some(Window { device: device.parse().ok()?, session: session.parse().ok()? })
    }
}

/// Where a mirroring stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for the phone (its user agreeing to share the screen, or the
    /// app starting).
    Asking,
    Showing,
    /// It ended; the reason for the window, if any.
    Ended(Option<String>),
}

/// A mirroring the PC asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub phase: Phase,
    /// For an app window: the app's name, and its package.
    pub app: Option<String>,
    pub pkg: Option<String>,
    /// An agent opened it and uses it.
    pub agent: Option<AgentUse>,
}

/// The agent that uses an app window. It shows beside the agent's chat, not
/// in a window of its own, until the user asks for one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentUse {
    /// "Claude".
    pub agent: String,
    /// Its thread on the agent host.
    pub thread: String,
    /// The user took the app over; the agent waits until they give it back.
    pub yours: bool,
    /// How many times they did.
    pub taken: u32,
    /// In a window of its own.
    pub floating: bool,
}

impl AgentUse {
    pub fn new(agent: &str, thread: &str) -> Self {
        Self { agent: agent.to_owned(), thread: thread.to_owned(), yours: false, taken: 0, floating: false }
    }
}

impl Shown {
    /// An agent uses it, so the PC's mouse, keyboard and gamepad don't.
    fn is_agents(&self) -> bool {
        self.agent.as_ref().is_some_and(|a| !a.yours)
    }

    /// It shows, and the user may use it.
    fn usable(&self) -> bool {
        matches!(self.phase, Phase::Showing) && !self.is_agents()
    }
}

#[derive(Debug)]
struct State {
    windows: HashMap<Window, Shown>,
    /// Most recently focused or interacted-with mirror window.
    active_window: Option<Window>,
    /// Last clipboard text synced on window focus so unchanged text isn't resent.
    last_focus_clip: Option<String>,
    /// Phones whose sound is coming in.
    sound: HashSet<DeviceId>,
    /// Phones kept awake while mirroring (their screen or app windows).
    stay_awake: HashSet<DeviceId>,
    /// Phones whose physical screen is turned off while mirroring (their
    /// screen or app windows); cleared when the last window closes.
    screen_off: HashSet<DeviceId>,
    /// Phone currently receiving PC keyboard input without screen mirroring.
    keyboard_device: Option<DeviceId>,
    /// Short transient feedback notices per mirror window: `(text, shown_until, token)`.
    notices: HashMap<Window, (String, Instant, u64)>,
    /// How many times each open window was asked for again: its window comes
    /// to the front each time this goes up.
    raised: HashMap<Window, u64>,
    apps: HashMap<DeviceId, Apps>,
    saved: SavedWindows,
}

impl State {
    /// Sets what `device`'s screen starts as, unless a window is already open.
    fn reset_screen_off(&mut self, device: &DeviceId) {
        if self.mirroring(device) {
            return;
        }
        if crate::settings::keep_screen_off_phones().contains(&device.to_string()) {
            self.screen_off.insert(*device);
        } else {
            self.screen_off.remove(device);
        }
    }

    /// Whether `device` has a window open or opening (the screen or an app).
    fn mirroring(&self, device: &DeviceId) -> bool {
        self.windows
            .iter()
            .any(|(w, shown)| w.device == *device && matches!(shown.phase, Phase::Asking | Phase::Showing))
    }

    /// Whether `device` has an app window open (asked for or showing), or
    /// its screen's window when `screen`.
    fn has_window(&self, device: &DeviceId, screen: bool) -> bool {
        self.windows.iter().any(|(w, shown)| {
            w.device == *device
                && (w.session == MIRROR_SCREEN) == screen
                && matches!(shown.phase, Phase::Asking | Phase::Showing)
        })
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            windows: HashMap::new(),
            active_window: None,
            last_focus_clip: None,
            sound: HashSet::new(),
            stay_awake: HashSet::new(),
            screen_off: HashSet::new(),
            keyboard_device: None,
            notices: HashMap::new(),
            raised: HashMap::new(),
            apps: HashMap::new(),
            saved: SavedWindows::load(),
        }
    }
}
/// The next app window's session.
static NEXT_SESSION: AtomicU32 = AtomicU32::new(1);
/// Monotonic token for auto-clearing window notices.
static NOTICE_SEQ: AtomicU64 = AtomicU64::new(1);

/// The status banner for `window`, while it's up.
pub fn last_notice(window: &Window) -> String {
    state(|s| {
        s.notices
            .get(window)
            .filter(|(_, until, _)| Instant::now() < *until)
            .map(|(text, _, _)| text.clone())
            .unwrap_or_default()
    })
}

fn set_notice(window: Window, text: impl Into<String>) {
    set_notice_for(window, text, NOTICE_DURATION);
}

fn set_notice_for(window: Window, text: impl Into<String>, duration: Duration) {
    let token = NOTICE_SEQ.fetch_add(1, Ordering::Relaxed);
    state(|s| {
        s.notices.insert(window, (text.into(), Instant::now() + duration, token));
    });
    core_host::host().hub.changed(Changes::MIRROR);
    core_host::spawn(async move {
        tokio::time::sleep(duration).await;
        let cleared = state(|s| {
            if s.notices.get(&window).is_some_and(|(_, _, t)| *t == token) {
                s.notices.remove(&window);
                true
            } else {
                false
            }
        });
        if cleared {
            core_host::host().hub.changed(Changes::MIRROR);
        }
    });
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

fn set_phase(window: Window, phase: Phase) {
    let showing = matches!(phase, Phase::Showing);
    state(|s| {
        if showing && s.active_window.is_none() && !s.windows.get(&window).is_some_and(Shown::is_agents) {
            s.active_window = Some(window);
        } else if !showing && s.active_window == Some(window) {
            s.active_window =
                s.windows.iter().find(|(w, shown)| **w != window && shown.usable()).map(|(w, _)| *w);
        }
        if let Some(shown) = s.windows.get_mut(&window) {
            shown.phase = phase;
        }
    });
    if showing {
        ensure_gamepad_loop();
    }
    core_host::host().hub.changed(Changes::MIRROR);
}

/// Where a mirroring stands (`None`: not asked, or closed).
pub fn phase(window: &Window) -> Option<Phase> {
    state(|s| s.windows.get(window).map(|w| w.phase.clone()))
}

/// Every mirroring the PC asked for, oldest first.
pub fn windows() -> Vec<(Window, Shown)> {
    let mut all: Vec<_> = state(|s| s.windows.iter().map(|(w, s)| (*w, s.clone())).collect());
    all.sort_by_key(|(w, _)| (w.device.to_string(), w.session));
    all
}

/// How many times an open window was asked for again (see `State::raised`).
pub fn raised(window: &Window) -> u64 {
    state(|s| s.raised.get(window).copied().unwrap_or(0))
}

pub fn on_event(event: &NodeEvent) {
    match event {
        NodeEvent::MirrorNotice { device, session, code } => {
            if code == g7link_core::MIRROR_NOTICE_INPUT_BLOCKED {
                let window = Window { device: *device, session: *session };
                set_notice_for(
                    window,
                    tr!(
                        "Mirror",
                        "The phone ignores taps from this PC. In its Developer options, turn on USB debugging (Security settings)."
                    ),
                    Duration::from_secs(12),
                );
            } else if code == g7link_core::MIRROR_NOTICE_LOCKED {
                let window = Window { device: *device, session: *session };
                set_notice_for(
                    window,
                    tr!("Mirror", "The phone is locked. It takes taps and keys again once it's unlocked."),
                    Duration::from_secs(8),
                );
            } else if code == g7link_core::MIRROR_NOTICE_STOPPED {
                // Stop in the phone's notification: the same as Stop here.
                let window = Window { device: *device, session: *session };
                if state(|s| s.windows.get(&window).is_some_and(|w| w.agent.is_some())) {
                    stop(window);
                    crate::agents::phone_use::closed(window);
                }
            }
        }
        NodeEvent::Mirroring { device, session, on: true } => {
            let window = Window { device: *device, session: *session };
            set_phase(window, Phase::Showing);
            if *session != MIRROR_SCREEN {
                follow_app_windows(*device);
                // Keep awake / screen off, as set for this phone, apply to its app windows too.
                let (stay_awake, screen_off) = state(|s| power(s, device));
                if (stay_awake || screen_off)
                    && let Some(node) = core_host::node()
                {
                    let device = *device;
                    core_host::spawn(async move {
                        if let Err(e) = node.mirror_power(device, stay_awake, screen_off).await {
                            tracing::debug!(error = %e, "mirror.power didn't reach the phone");
                        }
                    });
                }
                let saved = state(|s| {
                    // An agent's keeps the phone's shape: its taps land where its last picture showed.
                    let shown = s.windows.get(&window).filter(|w| w.agent.is_none())?;
                    let pkg = shown.pkg.as_deref()?;
                    s.saved.geometry.get(&format!("{device}/{pkg}")).copied()
                });
                if let Some(geom) = saved {
                    resize(window, geom.width, geom.height);
                }
            }
        }
        // Closed here: nothing to say. Stopped on the phone: say so.
        NodeEvent::Mirroring { device, session, on: false } => {
            let window = Window { device: *device, session: *session };
            stop_recording(window);
            clear_window_buffers(&window);
            if *session == MIRROR_SCREEN {
                let cleared_kb = state(|s| {
                    if s.keyboard_device == Some(*device) {
                        s.keyboard_device = None;
                        true
                    } else {
                        false
                    }
                });
                if cleared_kb {
                    core_host::host().hub.changed(Changes::MIRROR);
                }
            }
            let showing = matches!(phase(&window), Some(Phase::Showing));
            let unproven = *session == MIRROR_SCREEN && set_unproven(*device, false);
            if retry_at_balanced(unproven, showing) {
                tracing::warn!("the phone couldn't mirror at this quality; asking for Balanced");
                let (stay_awake, screen_off) = state(|s| power(s, device));
                set_phase(window, Phase::Asking);
                set_notice(window, "This phone can't mirror at that quality, so it's using Balanced");
                request(window, MirrorStart { stay_awake, screen_off, ..OPTIONS });
                return;
            }
            if phase(&window).is_some() {
                set_phase(window, Phase::Ended(None));
            }
            state(|s| {
                if !s.mirroring(device) {
                    s.screen_off.remove(device);
                }
            });
            // The phone's sound plays here alone with session 0 too: its own
            // ending must not ask for it again.
            if *session != MIRROR_SCREEN {
                follow_app_windows(*device);
            }
        }
        // A phone that went away takes its app list with it.
        NodeEvent::LinkChanged { device, link: g7link_core::LinkState::Offline { .. } } => {
            let cleared_kb = state(|s| {
                s.apps.remove(device);
                s.screen_off.remove(device);
                if s.keyboard_device == Some(*device) {
                    s.keyboard_device = None;
                    true
                } else {
                    false
                }
            });
            if cleared_kb {
                core_host::host().hub.changed(Changes::MIRROR);
            }
        }
        NodeEvent::DeviceRemoved(id) => {
            let cleared_kb = state(|s| {
                s.apps.remove(id);
                s.screen_off.remove(id);
                if s.keyboard_device == Some(*id) {
                    s.keyboard_device = None;
                    true
                } else {
                    false
                }
            });
            if cleared_kb {
                core_host::host().hub.changed(Changes::MIRROR);
            }
        }
        _ => {}
    }
}
