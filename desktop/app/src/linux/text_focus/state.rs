// SPDX-License-Identifier: GPL-3.0-or-later
//! The state thread: what watching phones are told of the focused field.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use g7link_core::{RemoteTextState, TextFieldKind, remote_limits};

use super::bus::{drop_reader, reader};
use super::follow::{focused_window, settle_window};
use super::read::{cut, read_text};
use super::{
    BURSTS, DIRTY, KEEP_ICON, KEPT_ICON, READ_TROUBLE, RESEND, SEND_STATE, WAKE, WATCHING, focus, with_fields,
};

/// A state goes out this long after the last change that called for it, and
/// at most once in [`MIN_GAP`].
const DEBOUNCE: Duration = Duration::from_millis(40);
const MIN_GAP: Duration = Duration::from_millis(100);
/// How often, while a phone watches a field whose text isn't shared, the PC
/// checks whether someone used its own keyboard or mouse.
const ACTIVITY_POLL: Duration = Duration::from_millis(500);
/// Reads of a shared field that may fail in a row (the app changing it under
/// the read) before it's taken as not shared for [`READ_PAUSE`].
const MAX_READ_FAILURES: u32 = 3;
const READ_PAUSE: Duration = Duration::from_secs(2);

/// The state thread: sends the focused field to watching phones when it
/// changes, at most every [`MIN_GAP`].
pub(super) fn send_states() {
    let mut sent: Option<RemoteTextState> = None;
    let mut rev: u32 = 0;
    loop {
        let wait = settle_window(Instant::now()).unwrap_or(if WATCHING.load(Ordering::SeqCst) {
            ACTIVITY_POLL
        } else {
            Duration::from_secs(5)
        });
        {
            let dirty = DIRTY.lock().unwrap_or_else(|e| e.into_inner());
            let (mut dirty, _) =
                WAKE.wait_timeout_while(dirty, wait, |dirty| !*dirty).unwrap_or_else(|e| e.into_inner());
            *dirty = false;
        }
        if !WATCHING.load(Ordering::SeqCst) {
            sent = None;
            continue;
        }
        if RESEND.swap(false, Ordering::SeqCst) {
            sent = None;
        }
        std::thread::sleep(DEBOUNCE);
        *DIRTY.lock().unwrap_or_else(|e| e.into_inner()) = false;
        let _ = settle_window(Instant::now());
        doubt_after_activity();
        let Some(mut state) = read_state() else { continue };
        if let Some(last) = &sent {
            state.rev = last.rev;
            if *last == state {
                continue;
            }
        }
        rev = rev.wrapping_add(1);
        state.rev = rev;
        if let Some(send) = SEND_STATE.get() {
            send(state.clone());
        }
        sent = Some(state);
        std::thread::sleep(MIN_GAP.saturating_sub(DEBOUNCE));
    }
}

/// For a field whose text isn't shared: whether someone used the PC's own
/// keyboard or mouse since the phone last typed, which makes the phone's
/// record of what it typed there doubtful.
fn doubt_after_activity() {
    let (field, since) = {
        let focus = focus();
        if focus.kind != TextFieldKind::Opaque || focus.field == 0 {
            return;
        }
        (focus.field, focus.watched_since)
    };
    let Some(idle) = super::super::input::idle_ms() else { return };
    let now = Instant::now();
    let Some(activity) = now.checked_sub(Duration::from_millis(idle)) else { return };
    let bursts = *BURSTS.lock().unwrap_or_else(|e| e.into_inner());
    if bursts.someone_else(activity, since) {
        with_fields(|fields| fields.doubt(field));
        focus().watched_since = Some(now);
    }
}

/// The focused field as phones are told, with its text when it's shared.
fn read_state() -> Option<RemoteTextState> {
    let (object, mut state) = {
        let focus = focus();
        let state = RemoteTextState {
            focus: focus.id,
            field: focus.field,
            epoch: if focus.field == 0 { 0 } else { with_fields(|fields| fields.epoch(focus.field)) },
            rev: 0,
            applied: 0,
            kind: focus.kind,
            app: focus.app.clone(),
            label: focus.label.clone(),
            window: focus.window,
            multiline: focus.multiline,
            start: 0,
            before: String::new(),
            after: String::new(),
            anchor: None,
            more_before: false,
            more_after: false,
            icon: None,
        };
        (focus.object.clone(), state)
    };
    if state.kind != TextFieldKind::None {
        name_app(&mut state);
    }
    if state.kind == TextFieldKind::Mirror
        && let Some(object) = object
    {
        let now = Instant::now();
        let paused = {
            let mut trouble = READ_TROUBLE.lock().unwrap_or_else(|e| e.into_inner());
            if trouble.0 != state.focus {
                *trouble = (state.focus, 0, None);
            }
            trouble.2.is_some_and(|until| now < until)
        };
        let text = if paused { None } else { reader().and_then(|conn| read_text(&conn, &object)) };
        match text {
            Some(text) => {
                state.start = text.start;
                state.before = text.before;
                state.after = text.after;
                state.anchor = text.anchor;
                state.more_before = text.more_before;
                state.more_after = text.more_after;
                *READ_TROUBLE.lock().unwrap_or_else(|e| e.into_inner()) = (state.focus, 0, None);
                let mut focus = focus();
                if focus.id == state.focus {
                    focus.pieces = text.pieces;
                }
            }
            None => {
                // A read fails now and then while the app changes the field
                // under it: nothing is said until a few fail in a row. Then
                // it's keys only for a while (the app may have stopped
                // answering), and it's read again.
                if !paused {
                    let mut trouble = READ_TROUBLE.lock().unwrap_or_else(|e| e.into_inner());
                    trouble.1 += 1;
                    if trouble.1 < MAX_READ_FAILURES {
                        return None;
                    }
                    *trouble = (state.focus, 0, Some(now + READ_PAUSE));
                    drop(trouble);
                    drop_reader();
                }
                state.kind = TextFieldKind::Opaque;
            }
        }
    }
    state.is_valid().then_some(state)
}

/// Names the app a state is about as its desktop entry does, with its icon,
/// when the Shell extension tells which window has the focus (a field the PC
/// heard of is in it: others are dropped).
fn name_app(state: &mut RemoteTextState) {
    let Some(window) = focused_window() else { return };
    let Some(app) = super::super::app_entry::identify(&window.class, window.pid) else { return };
    state.app = Some(cut(&app.name, remote_limits::MAX_STATE_APP));
    let Some(icon) = &app.icon else { return };
    state.icon = Some(icon.key.clone());
    let mut kept = KEPT_ICON.lock().unwrap_or_else(|e| e.into_inner());
    if kept.as_deref() != Some(icon.key.as_str())
        && let Some(keep) = KEEP_ICON.get()
    {
        keep(icon.key.clone(), icon.png.to_vec());
        *kept = Some(icon.key.clone());
    }
}
