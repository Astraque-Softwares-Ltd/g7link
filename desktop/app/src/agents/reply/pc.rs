// SPDX-License-Identifier: GPL-3.0-or-later
//! What the sequence asks of the PC: the host, the windows, the keys and the
//! desk, as traits the tests stand in for.

use std::time::{Duration, Instant};

use crate::sys::text_focus::{TabError, TabRoute, TabSpot};

// ---- What the sequence asks of the PC ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub(super) fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude",
            Agent::Codex => "Codex",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Terminal,
    DesktopApp,
    Other,
}

/// The session's state as followed (§2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Now {
    Idle,
    Working,
    /// The agent reported it waits for the user.
    NeedsYou,
    /// Guessed from the file.
    MayNeedYou,
    Ended,
}

/// A process above the agent: its parent, grandparent, and so on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ancestor {
    pub pid: u32,
    pub start_ticks: u64,
    pub comm: String,
    /// The file name of its executable, never a path.
    pub exe_name: String,
}

/// Where a session's process runs, from the host's `session.place`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub agent: Agent,
    pub source: Source,
    pub state: Now,
    /// The state came from Claude's status file, not a guess.
    pub state_exact: bool,
    pub pid: u32,
    pub start_ticks: u64,
    /// The agent's terminal (`tty_nr`); `None`: it has none.
    pub tty: Option<u32>,
    /// The agent is its terminal's foreground job.
    pub foreground: bool,
    /// Parent first, up to 32.
    pub chain: Vec<Ancestor>,
    /// Per ancestor pid: how many distinct terminals its descendants hold.
    pub ptys_under: Vec<(u32, u32)>,
    /// Runs of the session's newest text, whitespace removed. Never logged.
    pub marks: Vec<String>,
    /// The folder's label, never a path.
    pub folder: String,
    /// What would still stop continuing it once this process is gone, from
    /// a host that says (`cap::MOVE`).
    pub continue_block: Option<Blocked>,
}

/// Why a session couldn't be continued as a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blocked {
    /// Something keeps it open with no trace (a session of the Codex app).
    Open,
    /// Its folder isn't one of the agent folders.
    Folder,
    /// The agent isn't installed or signed in.
    Agent,
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Place")
            .field("agent", &self.agent)
            .field("source", &self.source)
            .field("state", &self.state)
            .field("state_exact", &self.state_exact)
            .field("pid", &self.pid)
            .field("tty", &self.tty)
            .field("foreground", &self.foreground)
            .field("chain", &self.chain.len())
            .field("marks", &self.marks.len())
            .field("continue_block", &self.continue_block)
            .finish_non_exhaustive()
    }
}

/// What the host says about a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    Place(Place),
    /// No session with this id.
    Unknown,
    /// No process has it.
    Ended,
    /// Two live processes have it.
    Ambiguous,
    /// It runs somewhere G7 can't reply into: the Claude or Codex app, or a
    /// Codex that doesn't name its session.
    Elsewhere,
}

/// The agent host couldn't be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HostDown;

pub(crate) trait Host {
    fn place(&self, session: &str) -> Result<Found, HostDown>;
}

/// A window as the window backend lists it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Win {
    pub id: u64,
    pub pid: u32,
    pub class: String,
    /// Compared in memory to find a window, never logged.
    pub title: String,
    pub focused: bool,
    pub fullscreen: bool,
    pub minimized: bool,
    /// A normal window, not a dialog or a menu.
    pub normal: bool,
    /// Its workspace's index, -1 on every workspace; `None` when not said.
    pub workspace: Option<i64>,
}

impl std::fmt::Debug for Win {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Win")
            .field("id", &self.id)
            .field("pid", &self.pid)
            .field("class", &self.class)
            .field("focused", &self.focused)
            .field("fullscreen", &self.fullscreen)
            .field("minimized", &self.minimized)
            .field("normal", &self.normal)
            .field("workspace", &self.workspace)
            .finish_non_exhaustive()
    }
}

/// The window backend: windows, focus, PRIMARY, a terminal's title, its
/// tabs and its text.
pub(crate) trait Windows {
    /// Lists windows with `fullscreen` and `minimized`, and writes PRIMARY
    /// alone (the companion extension's additions).
    fn ready(&self) -> bool;
    /// `None` when the backend didn't answer.
    fn list(&self) -> Option<Vec<Win>>;
    fn activate(&self, id: u64) -> bool;
    fn minimize(&self, id: u64) -> bool;
    fn set_primary(&self, text: &str) -> bool;
    /// Clears PRIMARY if it still holds `expected`.
    fn clear_primary(&self, expected: &str);
    /// The text of the focused terminal in the active window of the app
    /// with `pid`; `None` when there's no such terminal or it can't be read.
    fn terminal_text(&self, pid: u32) -> Option<String>;
    /// The app's name from its desktop entry.
    fn app_name(&self, class: &str, pid: u32) -> Option<String>;
    /// Sets `title` on the terminal `tty` (written to its device, the output
    /// side), pushing the old one; false when it couldn't.
    fn title_mark(&self, tty: u32, title: &str) -> bool;
    /// Puts back the title [`Windows::title_mark`] pushed.
    fn title_unmark(&self, tty: u32);
    /// Turns off the mouse reporting an agent that exited may have left on
    /// the terminal `tty`, and shows its cursor (written to its device, the
    /// output side); false when it couldn't.
    fn terminal_reset(&self, tty: u32) -> bool;
    /// Where tabs titled with `mark` are among the windows of the app with
    /// `pid`, read without changing anything; `None` when it can't be read.
    fn tab_titled(&self, pid: u32, mark: &str, route: TabRoute) -> Option<Vec<TabSpot>>;
    /// In the app's active window, selects the tab titled with `mark`;
    /// `Ok` holds the tab selected before.
    fn select_tab(&self, pid: u32, mark: &str, route: TabRoute) -> Result<usize, TabError>;
    /// Selects tab `at` again in the window whose tab is titled with `mark`.
    fn select_tab_at(&self, pid: u32, mark: &str, at: usize, route: TabRoute) -> bool;
}

/// The keys a reply presses.
pub(crate) trait Keys {
    /// The virtual keyboard exists (made now when it doesn't).
    fn ready(&self) -> bool;
    /// Shift+Insert: pastes PRIMARY in the terminal.
    fn paste(&self) -> bool;
    fn enter(&self) -> bool;
}

/// The PC around the window: the lock, the owner, the clock.
pub(crate) trait Desk {
    /// `None` when logind didn't say.
    fn locked(&self) -> Option<bool>;
    /// How long until nobody will have used this PC's keyboard or mouse for
    /// [`OWNER_AWAY`], if nobody touches them: zero when nobody has (a
    /// phone's own input doesn't count); `None` when the desktop didn't say.
    fn free_in(&self) -> Option<Duration>;
    /// A phone's input is being typed now.
    fn phone_typing(&self) -> bool;
    fn wait(&self, how_long: Duration);
    /// The clock a reply's deadline runs on.
    fn now(&self) -> Instant;
}

/// The four, together.
#[derive(Debug)]
pub(crate) struct Pc<'a, H, W, K, D> {
    pub host: &'a H,
    pub windows: &'a W,
    pub keys: &'a K,
    pub desk: &'a D,
}
