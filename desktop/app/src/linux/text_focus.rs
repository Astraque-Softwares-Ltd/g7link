// SPDX-License-Identifier: GPL-3.0-or-later
//! What has the keyboard focus, from the desktop's accessibility bus
//! (AT-SPI), for a phone's typing box:
//!
//! - whether it takes text (a focused object with the `EDITABLE` state), so
//!   the phone can open its keyboard, and whether it's a terminal, which
//!   pastes with Ctrl+Shift+V;
//! - while a phone watches, the focused field (`input.text_state`): which
//!   field it is, and for a field whose app shares its text, the text around
//!   the caret, so the phone's box mirrors it.
//!
//! Apps that don't publish accessibility (kitty, Alacritty) aren't seen; for
//! those the focused window, from G7 Linux's Shell extension, is what the
//! phone is told. Chromium and Electron apps publish their windows but build
//! the rest only when asked: while a phone watches, the app that has the
//! focus is asked once ([`wake`]), unless the user turned that off.
//!
//! For a phone's reply into a session (`agents::reply`), it also finds a
//! terminal app's tab by a title G7 wrote on it and selects that tab (by the
//! window's `page.next` / `page.previous` actions, or a tab list's
//! `Selection`; never a key or a click), and reads the text of the focused
//! terminal, bounded in size and time, to prove which session is on screen.
//! Titles and text are compared and dropped: never kept, logged or sent.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use g7link_core::{RemoteTextState, TextFieldKind};

use super::field_identity::FieldTable;
use super::shell_windows::{self, Window};

mod bus;
mod follow;
mod read;
mod state;
mod tabs;
mod terminal;
#[cfg(test)]
mod tests;
mod typing;
mod wake;

use follow::{focused_window, follow, sync_text_events, window_focused};
pub use read::{caret_offset, select, set_caret};
use state::send_states;
pub use tabs::{MAX_TABS, TabError, TabRoute, TabSpot, select_tab, select_tab_at, tab_titled};
pub use terminal::focused_terminal_text;
use typing::Bursts;
pub use typing::{free_in, injecting, phone_typing};
use wake::wake;

/// The watcher tries the accessibility bus again after this when it can't reach it.
const RETRY: Duration = Duration::from_secs(60);
/// Edits a phone meant for a window still run in the field found in it this
/// soon after.
const ALIAS_FOR: Duration = Duration::from_secs(2);
/// How far up from a field its web document is looked for.
const MAX_ANCESTORS: usize = 30;

/// The object that has the focus.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Object {
    sender: String,
    path: String,
}

/// What phones are told about the focus.
struct Focus {
    /// Changes on every focus move.
    id: u32,
    object: Option<Object>,
    kind: TextFieldKind,
    multiline: bool,
    app: Option<String>,
    label: Option<String>,
    window: bool,
    field: u64,
    /// When the accessibility bus last told of a focus.
    told_at: Option<Instant>,
    /// A window that got the focus and whose app hasn't told of a field yet.
    window_pending: Option<(Instant, Window)>,
    /// Activity at the PC from this time on doubts the field's draft.
    watched_since: Option<Instant>,
    /// The objects a rich field's text was read from, whose text events count.
    pieces: Vec<Object>,
    /// The window's own focus id, when this field was found in a window that
    /// was the field until then, and since when.
    alias: Option<(u32, Instant)>,
}

static FOCUS: Mutex<Focus> = Mutex::new(Focus {
    id: 0,
    object: None,
    kind: TextFieldKind::None,
    multiline: false,
    app: None,
    label: None,
    window: false,
    field: 0,
    told_at: None,
    window_pending: None,
    watched_since: None,
    pieces: Vec::new(),
    alias: None,
});
/// The window that has the focus, from the Shell extension.
static FOCUSED_WINDOW: Mutex<Option<Window>> = Mutex::new(None);
static FIELDS: Mutex<Option<FieldTable>> = Mutex::new(None);
static IN_TERMINAL: AtomicBool = AtomicBool::new(false);
static WATCHING: AtomicBool = AtomicBool::new(false);
/// The next state goes out even if it's the one sent last: a phone just
/// started watching.
static RESEND: AtomicBool = AtomicBool::new(false);
/// Wakes the state thread: something changed, or the watch did.
static DIRTY: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();
/// The phone's input being typed, and the last burst of it.
static BURSTS: Mutex<Bursts> = Mutex::new(Bursts { active: 0, started: None, ended: None });
/// The connection used to read and place text, apart from the listener's,
/// and whether it asked apps for text events.
static READER: Mutex<Option<(zbus::blocking::Connection, bool)>> = Mutex::new(None);
/// Whether Chromium and Electron apps are asked to publish their fields.
static WAKE_CHROMIUM: AtomicBool = AtomicBool::new(true);
/// Apps (accessibility bus names) already asked.
static WOKEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Failed reads of the focused field: its focus id, how many in a row, and
/// until when it's not read.
static READ_TROUBLE: Mutex<(u32, u32, Option<Instant>)> = Mutex::new((0, 0, None));
/// Whether the focus takes text, as last told, and who to tell.
static EDITABLE: AtomicBool = AtomicBool::new(false);
static EDITABLE_CHANGED: OnceLock<fn(bool)> = OnceLock::new();
static SEND_STATE: OnceLock<fn(RemoteTextState)> = OnceLock::new();
/// Hands phones' app icons to the core to serve, and the last one handed.
static KEEP_ICON: OnceLock<fn(String, Vec<u8>)> = OnceLock::new();
static KEPT_ICON: Mutex<Option<String>> = Mutex::new(None);

fn focus() -> std::sync::MutexGuard<'static, Focus> {
    FOCUS.lock().unwrap_or_else(|e| e.into_inner())
}

fn with_fields<T>(f: impl FnOnce(&mut FieldTable) -> T) -> T {
    let mut fields = FIELDS.lock().unwrap_or_else(|e| e.into_inner());
    f(fields.get_or_insert_with(FieldTable::default))
}

/// Whether a terminal has the keyboard focus, as far as the accessibility bus
/// tells.
pub fn in_terminal() -> bool {
    IN_TERMINAL.load(Ordering::Relaxed)
}

/// Whether a new line typed from the phone is a plain Enter: in a terminal,
/// a password field or a one-line field. Elsewhere (a chat box, a field the
/// PC can't see into) it's Shift+Enter, a line break where Enter would send.
pub fn plain_enter() -> bool {
    let focus = focus();
    in_terminal()
        || focus.kind == TextFieldKind::Secret
        || (focus.object.is_some() && focus.kind != TextFieldKind::None && !focus.multiline)
}

/// Whether a phone's edit or caret move for focus `id` is for what has the
/// focus now: the current focus, or the window it was found in just before.
pub fn accepts_focus(id: u32) -> bool {
    let focus = focus();
    id == focus.id || focus.alias.is_some_and(|(alias, since)| alias == id && since.elapsed() < ALIAS_FOR)
}

/// Whether Chromium and Electron apps are asked to publish their fields
/// while a phone watches (Settings).
pub fn set_wake_chromium(on: bool) {
    WAKE_CHROMIUM.store(on, Ordering::SeqCst);
}

/// A phone started (`true`) or stopped (`false`, with no phone left)
/// watching: states go out only while one does, and one goes out at once.
pub fn set_watching(on: bool) {
    let was = WATCHING.swap(on, Ordering::SeqCst);
    if on {
        focus().watched_since = Some(Instant::now());
        RESEND.store(true, Ordering::SeqCst);
    }
    if on != was {
        let window = on.then(|| focus().window.then(focused_window).flatten()).flatten();
        let _ = std::thread::Builder::new().name("text-events".into()).spawn(move || {
            sync_text_events();
            if let Some(window) = window {
                wake(&window);
            }
        });
    }
    mark_dirty();
}

/// Something about the focused field may have changed: a state follows.
pub fn mark_dirty() {
    *DIRTY.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.notify_one();
}

/// Calls `editable` with whether the focus takes text each time that
/// changes, `state` with the focused field while a phone watches, and
/// `keep_icon` with the icon of the app a state names, to serve phones.
/// Threads for the app's lifetime.
pub fn watch(editable: fn(bool), state: fn(RemoteTextState), keep_icon: fn(String, Vec<u8>)) {
    let _ = SEND_STATE.set(state);
    let _ = KEEP_ICON.set(keep_icon);
    let _ = EDITABLE_CHANGED.set(editable);
    let _ = std::thread::Builder::new().name("text-focus".into()).spawn(move || {
        loop {
            follow();
            std::thread::sleep(RETRY);
        }
    });
    let _ = std::thread::Builder::new().name("text-state".into()).spawn(send_states);
    shell_windows::follow(window_focused);
}
