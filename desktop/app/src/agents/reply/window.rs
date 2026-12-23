// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the window and the tab a session runs in, and proving it.

use std::time::Duration;

use super::*;
use crate::sys::text_focus::{TabRoute, TabSpot};

// ---- Finding the window (§1.3, §1.4, §1.5, §2.2) ----

/// A terminal G7 knows how to paste into: its executable, its window
/// classes, the name shown when its desktop entry can't be read, and how
/// its tabs are switched.
#[derive(Debug)]
pub(super) struct Terminal {
    pub(super) exe: &'static str,
    classes: &'static [&'static str],
    pub(super) name: &'static str,
    pub(super) tabs: TabRoute,
}

/// v1 (§9.1): the VTE terminals, where Shift+Insert pastes PRIMARY.
pub(super) const TERMINALS: [Terminal; 2] = [
    Terminal {
        exe: "ptyxis",
        classes: &["org.gnome.Ptyxis", "org.gnome.Ptyxis.Devel", "ptyxis"],
        name: "Ptyxis",
        tabs: TabRoute::AdwPages,
    },
    Terminal {
        exe: "gnome-terminal-server",
        classes: &["org.gnome.Terminal", "gnome-terminal", "gnome-terminal-server"],
        name: "Terminal",
        tabs: TabRoute::Notebook,
    },
];

/// Above the agent, these keep G7 from the window: a multiplexer, a remote
/// shell or an editor's terminal panel (§1.3).
const IN_BETWEEN: [&str; 11] = [
    "tmux",
    "zellij",
    "screen",
    "sshd",
    "sshd-session",
    "mosh-server",
    "code",
    "code-insiders",
    "codium",
    "cursor",
    "windsurf",
];

/// The program of [`IN_BETWEEN`] an ancestor is.
fn in_between(ancestor: &Ancestor) -> Option<&'static str> {
    let comm = ancestor.comm.split(':').next().unwrap_or_default().trim();
    IN_BETWEEN.iter().copied().find(|name| ancestor.exe_name == *name || comm == *name)
}

/// The editors of [`IN_BETWEEN`]: their terminal is a panel of an app.
const EDITORS: [&str; 5] = ["code", "code-insiders", "codium", "cursor", "windsurf"];

/// How the phone names a program of [`IN_BETWEEN`] that has no window of
/// its own to name it by.
fn program_name(program: &str) -> &'static str {
    match program {
        "tmux" => "tmux",
        "zellij" => "Zellij",
        "screen" => "Screen",
        "sshd" | "sshd-session" => "SSH",
        "mosh-server" => "Mosh",
        "code" => "VS Code",
        "code-insiders" => "VS Code Insiders",
        "codium" => "VSCodium",
        "cursor" => "Cursor",
        _ => "Windsurf",
    }
}

fn known_terminal(exe_name: &str, class: &str) -> Option<&'static Terminal> {
    TERMINALS.iter().find(|t| t.exe == exe_name && t.classes.iter().any(|c| c.eq_ignore_ascii_case(class)))
}

/// Whether the terminal's text shows one of the session's marks. Both are
/// compared without whitespace, so line wrapping can't break a match.
pub(crate) fn shows_a_mark(screen: &str, marks: &[String]) -> bool {
    let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
    marks.iter().any(|mark| {
        let mark: String = mark.chars().filter(|c| !c.is_whitespace()).collect();
        mark.chars().count() >= MIN_MARK_CHARS && flat.contains(&mark)
    })
}

/// The terminal that holds the session, and when it can only be showing
/// the session's terminal (§1.4), its one window.
#[derive(Debug, Clone)]
pub(super) struct Resolved {
    /// `Some` only for the structural proof; else the title finds it.
    pub(super) window: Option<u64>,
    /// Its first window's class.
    pub(super) class: String,
    pub(super) emulator: Ancestor,
    pub(super) terminal: &'static Terminal,
    pub(super) target: Target,
}

/// Claude with a live status file: the host found the session exactly,
/// not by a command line that may have switched sessions inside.
pub(super) fn by_status_file(place: &Place) -> bool {
    place.agent == Agent::Claude && place.state_exact
}

pub(super) fn cut(text: &str, max: usize) -> String {
    let end = (0..=max.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    text[..end].to_owned()
}

/// A folder's label for the phone: never a path.
fn folder_label(folder: &str) -> String {
    cut(folder.rsplit('/').find(|part| !part.is_empty()).unwrap_or_default(), MAX_TARGET_BYTES)
}

/// Steps 2 and 4's checks of the session itself: open, one process, in
/// a terminal, at a prompt.
pub(super) fn session_allows(place: &Place) -> Result<(), Refused> {
    if place.source != Source::Terminal {
        return Err(Refused::Place);
    }
    match place.state {
        Now::Ended => return Err(Refused::Ended),
        Now::NeedsYou | Now::MayNeedYou => return Err(Refused::NeedsYou),
        Now::Idle => {}
        // Claude queues a message sent mid-turn (O2), when its status file
        // says it's working; a guessed state is idle only (§9.1, S5). Codex
        // reports nothing a file reader can trust mid-turn.
        Now::Working if place.agent == Agent::Claude && place.state_exact => {}
        Now::Working => return Err(Refused::Busy),
    }
    if place.tty.is_none() {
        return Err(Refused::Place);
    }
    if !place.foreground {
        return Err(Refused::NoProcess);
    }
    Ok(())
}

/// Step 2: the session's one process, or why there's none.
pub(super) fn placed<H: Host>(host: &H, session: &str) -> Result<Result<Place, Answer>, Error> {
    Ok(match host.place(session).map_err(|HostDown| Error::Internal)? {
        Found::Place(place) => Ok(place),
        Found::Unknown => return Err(Error::NotFound),
        Found::Ended => Err(Answer::refused(Refused::Ended)),
        Found::Ambiguous => Err(Answer::refused(Refused::Ambiguous)),
        Found::Elsewhere => Err(Answer::refused(Refused::Place)),
    })
}

/// Nobody at the PC, nothing in front that mustn't be covered. `Err` is
/// `in_use` with how long until waiting may help; `None`: it won't.
pub(super) fn pc_allows<D: Desk>(
    desk: &D,
    windows: &[Win],
    target_pid: Option<u32>,
) -> Result<(), Option<Duration>> {
    if desk.phone_typing() {
        return Err(Some(PHONE_TYPING_WAIT));
    }
    match desk.free_in() {
        None => return Err(None),
        Some(free) if !free.is_zero() => return Err(Some(free + IN_USE_MARGIN)),
        Some(_) => {}
    }
    // A film, a presentation or a call; a fullscreen terminal holding the
    // session is fine.
    if windows.iter().any(|w| w.focused && w.fullscreen && Some(w.pid) != target_pid) {
        return Err(Some(FULLSCREEN_WAIT));
    }
    Ok(())
}

/// `retry_ms` for an `in_use` that waiting may end.
pub(super) fn in_use_ms(wait: Duration) -> u32 {
    u32::try_from(wait.as_millis().clamp(MIN_IN_USE_MS, MAX_IN_USE_MS)).unwrap_or(u32::MAX)
}

/// The emulator above the agent, a terminal G7 knows, and its one window
/// when that can only be showing the session. Reads nothing from the screen.
pub(super) fn resolve<W: Windows>(windows: &W, place: &Place, listed: &[Win]) -> Result<Resolved, Refused> {
    let mut emulator = None;
    for ancestor in &place.chain {
        if in_between(ancestor).is_some() {
            return Err(Refused::Place);
        }
        if listed.iter().any(|w| w.pid == ancestor.pid) {
            emulator = Some(ancestor.clone());
            break;
        }
    }
    let emulator = emulator.ok_or(Refused::NoWindow)?;
    let own: Vec<&Win> = listed.iter().filter(|w| w.pid == emulator.pid && w.normal).collect();
    let first = own.first().ok_or(Refused::NoWindow)?;
    let terminal = known_terminal(&emulator.exe_name, &first.class).ok_or(Refused::Place)?;
    if own.iter().any(|w| known_terminal(&emulator.exe_name, &w.class).is_none()) {
        return Err(Refused::Place);
    }
    let ptys = place.ptys_under.iter().find(|(pid, _)| *pid == emulator.pid).map(|(_, n)| *n);
    // A process found by its command line may have switched sessions inside
    // (Codex's `/resume`, a Claude without its status file): the title says
    // which terminal, and only the screen which session it shows.
    let structural = by_status_file(place) && own.len() == 1 && ptys == Some(1);
    let class = first.class.clone();
    let app = windows
        .app_name(&class, emulator.pid)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| terminal.name.to_owned());
    let target = target(place, &app, "terminal");
    Ok(Resolved { window: structural.then_some(first.id), class, emulator, terminal, target })
}

pub(super) fn target(place: &Place, app: &str, kind: &'static str) -> Target {
    Target {
        app: cut(app, MAX_TARGET_BYTES),
        agent: place.agent.name().to_owned(),
        folder: folder_label(&place.folder),
        kind,
    }
}

/// A `place` refusal, naming where the session runs when something was
/// found above it: the app whose window that is (VS Code, a terminal G7
/// doesn't type into), or the program in between that has none (tmux,
/// SSH). The phone words its answer by it.
pub(super) fn refused_place<W: Windows>(windows: &W, place: &Place, listed: Option<&[Win]>) -> Answer {
    let listed = match listed {
        Some(listed) => listed.to_vec(),
        None => windows.list().unwrap_or_default(),
    };
    Answer { target: place_target(windows, place, &listed), ..Answer::refused(Refused::Place) }
}

pub(super) fn place_target<W: Windows>(windows: &W, place: &Place, listed: &[Win]) -> Option<Target> {
    let mut between = None;
    for ancestor in &place.chain {
        between = between.or(in_between(ancestor));
        let Some(window) = listed.iter().find(|w| w.pid == ancestor.pid && w.normal) else { continue };
        let app = windows
            .app_name(&window.class, window.pid)
            .filter(|name| !name.trim().is_empty())
            .or_else(|| between.map(|program| program_name(program).to_owned()))
            .unwrap_or_else(|| ancestor.exe_name.clone());
        let editor = between.is_some_and(|program| EDITORS.contains(&program))
            || EDITORS.contains(&ancestor.exe_name.as_str());
        return (!app.trim().is_empty())
            .then(|| target(place, &app, if editor { "app" } else { "terminal" }));
    }
    let program = between?;
    let kind = if EDITORS.contains(&program) { "app" } else { "terminal" };
    Some(target(place, program_name(program), kind))
}

/// The window a reply goes into.
#[derive(Debug, Clone)]
pub(super) struct Front {
    pub(super) id: u64,
    pub(super) pid: u32,
    pub(super) class: String,
}

impl Front {
    pub(super) fn of(window: &Win) -> Self {
        Front { id: window.id, pid: window.pid, class: window.class.clone() }
    }

    /// The same window: its id, and the same pid and class (an id reused
    /// by another window isn't it).
    pub(super) fn is(&self, window: &Win) -> bool {
        window.id == self.id && window.pid == self.pid && window.class == self.class
    }
}

/// What was in front before a reply, and what it brought forward: for
/// giving the focus back (`plans/move-and-focus.md` §3).
#[derive(Debug, Default)]
pub(super) struct Shown {
    /// The window that had the focus before anything was brought forward.
    pub(super) prior: Option<Front>,
    /// The windows that were minimized then.
    pub(super) minimized: Vec<u64>,
    /// The window G7 brought forward, once it had the focus.
    pub(super) front: Option<Front>,
    /// Someone used the PC between the first look and G7's keys.
    pub(super) touched: bool,
}

/// Whether `front` has the focus, and, when G7 wrote a title, shows it.
pub(super) fn focused_on<W: Windows>(windows: &W, front: &Front, mark: Option<&str>) -> bool {
    windows.list().is_some_and(|list| {
        list.iter().any(|w| {
            w.id == front.id
                && w.focused
                && w.pid == front.pid
                && w.class == front.class
                && mark.is_none_or(|mark| w.title.contains(mark))
        })
    })
}

/// Puts the terminal's title back on the way out, whichever way that is.
pub(super) struct Titled<'a, W: Windows> {
    pub(super) windows: &'a W,
    pub(super) tty: u32,
}

impl<W: Windows> Drop for Titled<'_, W> {
    fn drop(&mut self) {
        self.windows.title_unmark(self.tty);
    }
}

impl<W: Windows> std::fmt::Debug for Titled<'_, W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Titled").finish_non_exhaustive()
    }
}

/// After G7 switched tabs, selects the tab that was selected before on the
/// way out, unless the reply was pasted: then the pasted text stays in view
/// (§3.3). Once, best effort.
pub(super) struct Back<'a, W: Windows> {
    pub(super) windows: &'a W,
    pub(super) pid: u32,
    pub(super) mark: String,
    pub(super) at: usize,
    pub(super) route: TabRoute,
    pub(super) armed: std::cell::Cell<bool>,
}

impl<W: Windows> Back<'_, W> {
    /// The tab stays: the reply is being pasted into it.
    pub(super) fn keep(&self) {
        self.armed.set(false);
    }
}

impl<W: Windows> Drop for Back<'_, W> {
    fn drop(&mut self) {
        if self.armed.get() {
            self.windows.select_tab_at(self.pid, &self.mark, self.at, self.route);
        }
    }
}

impl<W: Windows> std::fmt::Debug for Back<'_, W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Back").field("at", &self.at).field("armed", &self.armed.get()).finish_non_exhaustive()
    }
}

/// What the title proof leaves until the reply is entered. Fields drop in
/// order: the old tab is selected again while its title still names it,
/// then the title is put back.
pub(super) struct Proven<'a, W: Windows> {
    pub(super) front: Front,
    pub(super) mark: String,
    pub(super) back: Option<Back<'a, W>>,
    pub(super) _titled: Titled<'a, W>,
}

impl<W: Windows> std::fmt::Debug for Proven<'_, W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proven")
            .field("front", &self.front)
            .field("back", &self.back)
            .field("titled", &self._titled)
            .finish_non_exhaustive()
    }
}

/// Where a title G7 wrote showed up.
#[derive(Debug)]
pub(super) enum Seen {
    /// On this window: its selected tab is the session's.
    Window(Win),
    /// On a tab of a window, maybe in the background.
    Tab(TabSpot),
    /// On more than one.
    Several,
    Nowhere,
}

/// A one-time title: "G7 " and 16 hex digits, never logged.
pub(super) fn new_mark() -> String {
    format!("G7 {}", data_encoding::HEXLOWER.encode(&rand::random::<[u8; 8]>()))
}

/// Clears PRIMARY on the way out, if it still holds the reply.
pub(super) struct Primary<'a, W: Windows> {
    pub(super) windows: &'a W,
    pub(super) text: &'a str,
}

impl<W: Windows> Drop for Primary<'_, W> {
    fn drop(&mut self) {
        self.windows.clear_primary(self.text);
    }
}

impl<W: Windows> std::fmt::Debug for Primary<'_, W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Primary").finish_non_exhaustive()
    }
}
