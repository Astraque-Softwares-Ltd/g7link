// SPDX-License-Identifier: GPL-3.0-or-later
//! The focused terminal of a window, and the end of its text for a reply's proof.

use std::time::{Duration, Instant};

use super::Object;
use super::bus::{
    ACCESSIBLE, ROLE_TERMINAL, STATE_ACTIVE, STATE_FOCUSED, STATE_SHOWING, TEXT, a11y_bus_waiting, app_of,
    call, children, has_state, property, role,
};
use super::read::cut_front;

/// A terminal's text read for a reply's proof: at most this many bytes of
/// its end, the windows looked at, the objects walked, and how long it may
/// all take.
const TERMINAL_TEXT_BYTES: usize = 64 * 1024;
const TERMINAL_TEXT_CHARS: i32 = 64 * 1024;
pub(super) const TERMINAL_FRAMES: usize = 16;
pub(super) const TERMINAL_NODES: usize = 4000;
pub(super) const TERMINAL_DEPTH: usize = 40;
const TERMINAL_TIME: Duration = Duration::from_millis(500);
/// Each call of that look: an app that takes longer isn't waited for.
pub(super) const TERMINAL_CALL: Duration = Duration::from_millis(150);
/// Terminals looked at in one window (GNOME Terminal keeps every tab's).
const TERMINALS_SEEN: usize = 32;
/// Between looks for the focused terminal of a window just brought forward.
pub(super) const TERMINAL_RETRY: Duration = Duration::from_millis(100);

/// The end of the text of the focused terminal in the active window of the
/// app with `pid`, at most 64 KiB, within 500 ms. `None` when no window of
/// it is active, the active one doesn't show exactly one terminal, the
/// keyboard isn't in it, or it can't be read.
pub fn focused_terminal_text(pid: u32) -> Option<String> {
    let deadline = Instant::now() + TERMINAL_TIME;
    super::super::non_tokio(move || {
        let conn = a11y_bus_waiting(TERMINAL_CALL)?;
        let app = app_of(&conn, pid)?;
        // A window just brought forward tells its toolkit a moment later.
        loop {
            if let Some(text) = focused_terminal_in(&conn, &app, deadline) {
                return Some(text);
            }
            if Instant::now() + TERMINAL_RETRY > deadline {
                return None;
            }
            std::thread::sleep(TERMINAL_RETRY);
        }
    })
}

fn focused_terminal_in(conn: &zbus::blocking::Connection, app: &Object, deadline: Instant) -> Option<String> {
    let frame = children(conn, app)?.into_iter().take(TERMINAL_FRAMES).find(|frame| {
        call::<Vec<u32>>(conn, frame, ACCESSIBLE, "GetState", &())
            .is_some_and(|states| has_state(&states, STATE_ACTIVE))
    })?;
    let found = one_terminal(conn, &frame, deadline)?;
    has_state(&found.states, STATE_FOCUSED).then_some(())?;
    terminal_tail(conn, &found.terminal)
}

#[derive(Debug)]
pub(super) struct FoundTerminal {
    pub(super) terminal: Object,
    pub(super) states: Vec<u32>,
}

/// The one terminal `frame` shows, with its states: the only terminal under
/// it, or of several (GNOME Terminal's tabs), the only one showing. `None`
/// for none, two showing, or a walk that ran out of objects or time.
fn one_terminal(
    conn: &zbus::blocking::Connection,
    frame: &Object,
    deadline: Instant,
) -> Option<FoundTerminal> {
    let mut found: Vec<FoundTerminal> = Vec::new();
    let mut stack = vec![(frame.clone(), 0usize)];
    let mut seen = 0;
    while let Some((object, depth)) = stack.pop() {
        seen += 1;
        if seen > TERMINAL_NODES || Instant::now() > deadline {
            return None;
        }
        if role(conn, &object) == Some(ROLE_TERMINAL) {
            if found.len() >= TERMINALS_SEEN {
                return None;
            }
            let states = call::<Vec<u32>>(conn, &object, ACCESSIBLE, "GetState", &()).unwrap_or_default();
            found.push(FoundTerminal { terminal: object, states });
            continue;
        }
        if depth < TERMINAL_DEPTH
            && let Some(kids) = children(conn, &object)
        {
            stack.extend(kids.into_iter().rev().map(|kid| (kid, depth + 1)));
        }
    }
    shown_terminal(found)
}

pub(super) fn shown_terminal(mut found: Vec<FoundTerminal>) -> Option<FoundTerminal> {
    if found.len() > 1 {
        found.retain(|t| has_state(&t.states, STATE_SHOWING));
    }
    if found.len() == 1 { found.pop() } else { None }
}

/// The last characters of a terminal's text, cut to [`TERMINAL_TEXT_BYTES`].
fn terminal_tail(conn: &zbus::blocking::Connection, terminal: &Object) -> Option<String> {
    let count = property::<i32>(conn, terminal, TEXT, "CharacterCount")?.max(0);
    let from = count.saturating_sub(TERMINAL_TEXT_CHARS).max(0);
    let text: String = call(conn, terminal, TEXT, "GetText", &(from, count))?;
    Some(cut_front(&text, TERMINAL_TEXT_BYTES).0)
}
