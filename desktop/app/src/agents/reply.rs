// SPDX-License-Identifier: GPL-3.0-or-later
//! A phone's reply entered into a session started on this PC
//! (`plans/reply-on-pc.md`, `plans/reply-tabs-idle.md`, docs/protocol/agents.md
//! §9): the PC finds the session's terminal, brings its window and tab
//! forward, proves that the terminal in front is the session's, pastes the
//! text as one bracketed paste (PRIMARY and Shift+Insert) and presses Enter.
//!
//! Refusing is the default: each step is a check that must pass, and what
//! isn't known is a refusal with a reason the phone can show. Nothing is
//! typed before the proof; nothing but the paste chord and Enter is ever
//! pressed, and nothing is clicked or typed as a probe. When the terminal
//! may show another tab or window, G7 writes a one-time title to the
//! session's own terminal device (the output side: the agent never reads
//! it), finds the window or tab showing that title, and selects that tab
//! through the accessibility bus. The title is put back on every way out.
//! Someone at the PC is `in_use` with how long to wait, so a phone can send
//! the reply again once the PC is free. Once the reply is in, the focus goes
//! back to the window that had it, when nobody touched the PC meanwhile
//! (`plans/move-and-focus.md` §3). Moving a session to G7 ([`move_here`])
//! types nothing at all: the agent host ends the session's proven process.
//!
//! The sequence runs over four small traits ([`Host`], [`Windows`],
//! [`Keys`], [`Desk`]) so every refusal is tested on fakes; the live ones
//! are at the end. The text is never logged or stored: it lives in memory
//! for one request, and on PRIMARY until Enter.

use std::time::Duration;

#[cfg(test)]
use crate::sys::text_focus::{TabError, TabRoute, TabSpot};

mod ledger;
mod live;
#[path = "move_here.rs"]
pub(crate) mod move_here;
mod pc;
mod sequence;
#[cfg(test)]
mod tests;
mod window;

#[cfg(test)]
use ledger::Ledger;
use ledger::{Bound, Replies, wait_ms};
#[cfg(test)]
use live::Setup;
use live::{LiveHost, LiveWindows, replies, wire_error, wire_target};
pub(crate) use live::{capabilities, offered, phone, setup, watch_setup};
use pc::{Agent, Ancestor, Blocked, Desk, Host, HostDown, Keys, Now, Pc, Windows};
pub(crate) use pc::{Found, Place, Source, Win};
pub(crate) use sequence::answer;
use window::{
    Back, Front, Primary, Proven, Resolved, Seen, Shown, TERMINALS, Titled, by_status_file, cut, focused_on,
    in_use_ms, new_mark, pc_allows, place_target, placed, refused_place, resolve, session_allows,
    shows_a_mark, target,
};

/// Most bytes in a reply, after it's cleaned.
pub(crate) const MAX_TEXT: usize = 8192;
/// How long the window has to come forward.
const FOCUS_WAIT: Duration = Duration::from_secs(1);
const FOCUS_POLL: Duration = Duration::from_millis(50);
/// Between the paste and the checks before Enter (S5: Claude's status file
/// says `waiting` within about 50 ms of a question).
const SETTLE: Duration = Duration::from_millis(250);
/// A title G7 wrote has this long to show on a window or a tab (S6).
const TITLE_WAIT: Duration = Duration::from_millis(600);
/// The window in front has this long to show the title once its tab is selected.
const TAB_WAIT: Duration = Duration::from_millis(800);
/// From the checks before bringing anything forward to the proof's end.
const BEFORE_PASTE: Duration = Duration::from_secs(6);
/// Bytes of a window title the window backend keeps.
const WINDOW_TITLE_BYTES: usize = 256;
/// Input at the PC this recent is someone there (§3.2).
pub(crate) const OWNER_AWAY: Duration = Duration::from_secs(5);
/// `retry_ms` with `in_use`: past the owner's [`OWNER_AWAY`], while a
/// phone's input is typed, and behind a fullscreen window; within these.
const IN_USE_MARGIN: Duration = Duration::from_millis(100);
const PHONE_TYPING_WAIT: Duration = Duration::from_secs(1);
const FULLSCREEN_WAIT: Duration = Duration::from_secs(5);
const MIN_IN_USE_MS: u128 = 250;
const MAX_IN_USE_MS: u128 = 5000;
/// A confirmation nonce works once, this long.
const NONCE_LIFE: Duration = Duration::from_secs(120);
/// A confirmation is remembered this long.
const CONFIRMED_FOR: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_NONCES: usize = 32;
const MAX_CONFIRMED: usize = 256;
const MAX_PHONES: usize = 16;
/// Rate (§3.5): checks a second, one looked-at attempt a second, one entered
/// reply per session in [`SESSION_GAP`], and entered replies a minute and an hour.
const CHECKS_PER_SECOND: usize = 2;
const SESSION_GAP: Duration = Duration::from_secs(3);
const PER_MINUTE: usize = 6;
const PER_HOUR: usize = 60;
const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const MAX_RETRY_MS: u64 = 60_000;
/// A mark shorter than this, without whitespace, proves nothing.
const MIN_MARK_CHARS: usize = 16;
/// Bytes in a target's `app`, `agent` and `folder`.
const MAX_TARGET_BYTES: usize = 64;
/// After Enter, before the focus goes back: the key reaches the terminal first.
const GIVE_BACK_AFTER: Duration = Duration::from_millis(300);
/// The window that had the focus has this long to take it back.
const BACK_WAIT: Duration = Duration::from_millis(500);

// ---- What the request and the answer are ----

/// A phone's `agent.session.reply`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub session: String,
    pub text: Option<String>,
    pub check: bool,
    pub confirm: Option<String>,
}

impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ask")
            .field("session", &self.session)
            .field("text_len", &self.text.as_ref().map(String::len))
            .field("check", &self.check)
            .field("confirm", &self.confirm.is_some())
            .finish()
    }
}

/// Where a reply goes, as the phone shows it: "Terminal · Claude · g7linux".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub app: String,
    pub agent: String,
    pub folder: String,
    pub kind: &'static str,
}

/// Nothing was typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    Locked,
    InUse,
    Confirm,
    NeedsYou,
    Busy,
    Ended,
    NoProcess,
    NoWindow,
    Ambiguous,
    /// In a background tab G7 couldn't bring forward.
    Tab,
    /// G7 couldn't make sure which terminal is the session's.
    Unproven,
    Place,
    Text,
    Rate,
    Setup,
    /// A move's: the session's folder isn't one of the agent folders.
    Folder,
    /// A move's: the agent can't run on this PC now.
    Agent,
}

impl Refused {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Refused::Locked => "locked",
            Refused::InUse => "in_use",
            Refused::Confirm => "confirm",
            Refused::NeedsYou => "needs_you",
            Refused::Busy => "busy",
            Refused::Ended => "ended",
            Refused::NoProcess => "no_process",
            Refused::NoWindow => "no_window",
            Refused::Ambiguous => "ambiguous",
            Refused::Tab => "tab",
            Refused::Unproven => "unproven",
            Refused::Place => "place",
            Refused::Text => "text",
            Refused::Rate => "rate",
            Refused::Setup => "setup",
            Refused::Folder => "folder",
            Refused::Agent => "agent",
        }
    }
}

/// The reply didn't go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failed {
    /// The window didn't come forward: nothing was typed.
    Focus,
    /// The text was pasted and not sent.
    Interrupted,
    /// A key couldn't be pressed; the paste may have landed.
    Input,
}

impl Failed {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Failed::Focus => "focus",
            Failed::Interrupted => "interrupted",
            Failed::Input => "input",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// A check found nothing in the way.
    Ready,
    /// Enter was pressed in the proven window.
    Sent,
    Refused(Refused),
    Failed(Failed),
}

impl Outcome {
    pub(crate) fn result(self) -> &'static str {
        match self {
            Outcome::Ready => "ready",
            Outcome::Sent => "sent",
            Outcome::Refused(_) => "refused",
            Outcome::Failed(_) => "failed",
        }
    }

    pub(crate) fn reason(self) -> Option<&'static str> {
        match self {
            Outcome::Ready | Outcome::Sent => None,
            Outcome::Refused(r) => Some(r.word()),
            Outcome::Failed(f) => Some(f.word()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub outcome: Outcome,
    pub target: Option<Target>,
    pub nonce: Option<String>,
    pub retry_ms: Option<u32>,
    /// The terminal's executable, for the log line only.
    pub emulator: Option<String>,
    pub trail: Trail,
}

/// How a reply was proven and brought forward, for the log line only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Trail {
    /// `structural`, `title`, `title_text`, or empty before a proof began.
    pub proof: &'static str,
    /// `front` (its tab was in front), `switched`, or empty.
    pub tab: &'static str,
    /// Tabs moved past when switching.
    pub steps: usize,
    /// The focus afterwards: `given` back to the window that had it, `kept`
    /// on the terminal (a rule said no), `gone` (that window isn't there),
    /// `failed` (it didn't take the focus), or empty: nothing was brought
    /// forward, or nothing else had the focus.
    pub back: &'static str,
}

impl Answer {
    fn of(outcome: Outcome) -> Self {
        Answer { outcome, target: None, nonce: None, retry_ms: None, emulator: None, trail: Trail::default() }
    }

    fn refused(reason: Refused) -> Self {
        Answer::of(Outcome::Refused(reason))
    }

    fn failed(reason: Failed) -> Self {
        Answer::of(Outcome::Failed(reason))
    }

    /// Where it was for: the target, and the terminal for the log.
    fn at(mut self, resolved: &Resolved) -> Self {
        self.target = Some(resolved.target.clone());
        self.emulator = Some(resolved.emulator.exe_name.clone());
        self
    }
}

/// The request itself can't be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Error {
    /// The text breaks §2.5, or both or neither of `text` and `check`.
    BadMessage,
    /// No such session.
    NotFound,
    /// Another reply is being entered on this PC.
    Busy,
    /// The agent host couldn't be asked.
    Internal,
}

// ---- The text (§2.5) ----

/// The text cleaned for a terminal: CRLF and CR to LF, a tab to four
/// spaces, trailing whitespace trimmed. `Err(BadMessage)` for an empty or
/// too long text, a control character other than LF (no `ESC` can end the
/// paste early) or a bidirectional control; `Ok(Err(Text))` when it starts
/// with `!` or `/`, which the agent reads as a command (§9.1).
pub(crate) fn clean(text: &str) -> Result<Result<String, Refused>, Error> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
    let text = text.trim_end();
    if text.trim_start().is_empty() || text.len() > MAX_TEXT {
        return Err(Error::BadMessage);
    }
    if text.chars().any(|c| (c.is_control() && c != '\n') || is_bidi_control(c)) {
        return Err(Error::BadMessage);
    }
    if text.trim_start().starts_with(['!', '/']) {
        return Ok(Err(Refused::Text));
    }
    Ok(Ok(text.to_owned()))
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}
