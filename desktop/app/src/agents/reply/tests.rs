// SPDX-License-Identifier: GPL-3.0-or-later
//! The reply sequence on a fake PC: one world plays the host, the windows
//! and their tabs, the terminal's title, the keyboard and the desk, and
//! records every call, so each test says which keys were pressed and which
//! titles were written and put back. No real window, pty, session,
//! accessibility bus, clipboard or keyboard. A move to G7 runs on the same
//! world (`move_tests.rs`), which also plays the host's `session.close` and
//! `session.continue`.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::*;

mod confirmation;
mod focus;
#[path = "../move_tests.rs"]
mod moves;
mod refusals;
mod tabs;
mod way_through;
mod window;

const PHONE: &str = "phone-a";
const SESSION: &str = "sc0123";
const MARK: &str = "Thequickbrownfoxjumpsoverthelazydog";
/// Ptyxis (pid 100) with one window (7); the agent (pid 300) under bash
/// (200) and ptyxis-agent (150), on pts/0; the owner's file manager (pid 50,
/// window 1) in front.
const EMULATOR: u32 = 100;
const WINDOW: u64 = 7;
/// The session's terminal (`/dev/pts/0`), and other tabs' (pts/1, pts/2).
const TTY: u32 = 34816;
const OTHER_TTY: u32 = 34817;
const THIRD_TTY: u32 = 34818;
/// The session's tab as Ptyxis titles it.
const CLAUDE_TITLE: &str = "✳ Claude Code — claude ";

type Hook = Box<dyn Fn(&World)>;

/// A terminal tab: its pty, its title, and the titles pushed under it.
#[derive(Debug, Clone)]
struct Tab {
    tty: u32,
    title: String,
    pushed: Vec<String>,
}

struct World {
    log: RefCell<Vec<String>>,
    places: RefCell<VecDeque<Result<Found, HostDown>>>,
    /// What each `place` answered, in order: `place`, `ended`, `elsewhere`,
    /// `ambiguous`, `unknown` or `down`.
    found: RefCell<Vec<&'static str>>,
    /// The host closes sessions (`cap::MOVE`).
    host_moves: Cell<bool>,
    closes: RefCell<VecDeque<Result<move_here::Closing, HostDown>>>,
    continues: RefCell<VecDeque<Result<move_here::Continued, HostDown>>>,
    windows_ready: Cell<bool>,
    wins: RefCell<Option<Vec<Win>>>,
    /// Per window: its tabs and the selected one; the window's title is
    /// the selected tab's.
    tabs: RefCell<Vec<(u64, Vec<Tab>, usize)>>,
    activate_ok: Cell<bool>,
    activate_focuses: Cell<bool>,
    /// Windows that don't take the focus when activated.
    stuck: RefCell<Vec<u64>>,
    screen: RefCell<Option<String>>,
    primary: RefCell<Option<String>>,
    primary_ok: Cell<bool>,
    app: RefCell<Option<String>>,
    /// The pty can be written to.
    title_ok: Cell<bool>,
    /// The terminal shows a title written to it (false: a fixed title).
    title_shows: Cell<bool>,
    /// The titles G7 wrote, to look for them where they mustn't be.
    written: RefCell<Vec<String>>,
    tabs_readable: Cell<bool>,
    select_ok: Cell<bool>,
    keys_ready: Cell<bool>,
    paste_ok: Cell<bool>,
    enter_ok: Cell<bool>,
    locked: RefCell<VecDeque<Option<bool>>>,
    free: Cell<Option<Duration>>,
    typing: Cell<bool>,
    /// The window comes forward after this many looks.
    focus_after_waits: Cell<Option<usize>>,
    after_primary: RefCell<Option<Hook>>,
    after_paste: RefCell<Option<Hook>>,
    after_enter: RefCell<Option<Hook>>,
    after_select: RefCell<Option<Hook>>,
    after_mark: RefCell<Option<Hook>>,
    start: Instant,
    /// Time passed on the fake clock: every wait, and what hooks add.
    clock: Cell<Duration>,
}

fn ancestor(pid: u32, name: &str) -> Ancestor {
    Ancestor { pid, start_ticks: u64::from(pid) * 10, comm: name.into(), exe_name: name.into() }
}

fn place() -> Place {
    Place {
        agent: Agent::Claude,
        source: Source::Terminal,
        state: Now::Idle,
        state_exact: true,
        pid: 300,
        start_ticks: 3000,
        tty: Some(TTY),
        foreground: true,
        chain: vec![
            ancestor(200, "bash"),
            ancestor(150, "ptyxis-agent"),
            ancestor(EMULATOR, "ptyxis"),
            ancestor(2, "systemd"),
        ],
        ptys_under: vec![(200, 1), (150, 1), (EMULATOR, 1), (2, 4)],
        marks: vec![MARK.into()],
        folder: "g7linux".into(),
        continue_block: None,
    }
}

fn win(id: u64, pid: u32, class: &str, title: &str) -> Win {
    Win {
        id,
        pid,
        class: class.into(),
        title: title.into(),
        focused: false,
        fullscreen: false,
        minimized: false,
        normal: true,
        workspace: Some(0),
    }
}

fn files_in_front() -> Win {
    Win { focused: true, ..win(1, 50, "org.gnome.Nautilus", "Home") }
}

fn tab(tty: u32, title: &str) -> Tab {
    Tab { tty, title: title.into(), pushed: Vec::new() }
}

impl World {
    fn new() -> Self {
        World {
            log: RefCell::new(Vec::new()),
            places: RefCell::new(VecDeque::from([Ok(Found::Place(place()))])),
            found: RefCell::new(Vec::new()),
            host_moves: Cell::new(true),
            closes: RefCell::new(VecDeque::from([Ok(move_here::Closing::Closed)])),
            continues: RefCell::new(VecDeque::from([Ok(move_here::Continued::Refused)])),
            windows_ready: Cell::new(true),
            wins: RefCell::new(Some(vec![
                files_in_front(),
                win(WINDOW, EMULATOR, "org.gnome.Ptyxis", CLAUDE_TITLE),
            ])),
            tabs: RefCell::new(vec![(WINDOW, vec![tab(TTY, CLAUDE_TITLE)], 0)]),
            activate_ok: Cell::new(true),
            activate_focuses: Cell::new(true),
            stuck: RefCell::new(Vec::new()),
            screen: RefCell::new(None),
            primary: RefCell::new(Some("the owner's selection".into())),
            primary_ok: Cell::new(true),
            app: RefCell::new(Some("Terminal".into())),
            title_ok: Cell::new(true),
            title_shows: Cell::new(true),
            written: RefCell::new(Vec::new()),
            tabs_readable: Cell::new(true),
            select_ok: Cell::new(true),
            keys_ready: Cell::new(true),
            paste_ok: Cell::new(true),
            enter_ok: Cell::new(true),
            locked: RefCell::new(VecDeque::from([Some(false)])),
            free: Cell::new(Some(Duration::ZERO)),
            typing: Cell::new(false),
            focus_after_waits: Cell::new(None),
            after_primary: RefCell::new(None),
            after_paste: RefCell::new(None),
            after_enter: RefCell::new(None),
            after_select: RefCell::new(None),
            after_mark: RefCell::new(None),
            start: Instant::now(),
            clock: Cell::new(Duration::ZERO),
        }
    }

    /// The host answers these in turn, the last one from then on.
    fn places(&self, answers: Vec<Result<Found, HostDown>>) {
        *self.places.borrow_mut() = answers.into();
    }

    fn place_is(&self, place: Place) {
        self.places(vec![Ok(Found::Place(place))]);
    }

    fn locked_is(&self, answers: Vec<Option<bool>>) {
        *self.locked.borrow_mut() = answers.into();
    }

    /// The terminal's windows: each with its tabs and the selected one.
    fn tabbed(&self, layout: Vec<(u64, Vec<Tab>, usize)>) {
        *self.tabs.borrow_mut() = layout;
        self.titles_follow();
    }

    /// Each window's title is its selected tab's.
    fn titles_follow(&self) {
        let tabs = self.tabs.borrow();
        if let Some(wins) = self.wins.borrow_mut().as_mut() {
            for w in wins.iter_mut() {
                if let Some((_, tabs, selected)) = tabs.iter().find(|(id, ..)| *id == w.id) {
                    w.title = tabs[*selected].title.clone();
                }
            }
        }
    }

    /// The tab selected in `window`.
    fn selected(&self, window: u64) -> usize {
        self.tabs.borrow().iter().find(|(id, ..)| *id == window).map(|(_, _, s)| *s).expect("a window")
    }

    /// The title of the tab on `tty`.
    fn title_of(&self, tty: u32) -> String {
        let tabs = self.tabs.borrow();
        let tab = tabs.iter().flat_map(|(_, tabs, _)| tabs).find(|t| t.tty == tty).expect("a tab");
        tab.title.clone()
    }

    fn focus(&self, id: u64) {
        if let Some(wins) = self.wins.borrow_mut().as_mut() {
            for w in wins {
                w.focused = w.id == id;
            }
        }
    }

    fn note(&self, what: impl Into<String>) {
        self.log.borrow_mut().push(what.into());
    }

    fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    /// The log entries whose first word is one of `names`, in order.
    fn events(&self, names: &[&str]) -> Vec<String> {
        self.log().into_iter().filter(|e| names.contains(&e.split(' ').next().unwrap_or_default())).collect()
    }

    /// The keys pressed, in order.
    fn keys(&self) -> Vec<String> {
        self.events(&["paste", "enter"])
    }

    fn activated(&self) -> bool {
        self.log().iter().any(|e| e.starts_with("activate"))
    }

    fn count(&self, what: &str) -> usize {
        self.log().iter().filter(|e| *e == what).count()
    }

    fn pass(&self, how_long: Duration) {
        self.clock.set(self.clock.get() + how_long);
    }

    fn pc(&self) -> Pc<'_, World, World, World, World> {
        Pc { host: self, windows: self, keys: self, desk: self }
    }
}

fn next<T: Clone>(queue: &RefCell<VecDeque<T>>) -> T {
    let mut queue = queue.borrow_mut();
    if queue.len() > 1 {
        queue.pop_front().expect("not empty")
    } else {
        queue.front().cloned().expect("an answer")
    }
}

impl Host for World {
    fn place(&self, _session: &str) -> Result<Found, HostDown> {
        self.note("place");
        let answer = next(&self.places);
        self.found.borrow_mut().push(match &answer {
            Ok(Found::Place(_)) => "place",
            Ok(Found::Ended) => "ended",
            Ok(Found::Elsewhere) => "elsewhere",
            Ok(Found::Ambiguous) => "ambiguous",
            Ok(Found::Unknown) => "unknown",
            Err(HostDown) => "down",
        });
        answer
    }
}

impl Windows for World {
    fn ready(&self) -> bool {
        self.windows_ready.get()
    }

    fn list(&self) -> Option<Vec<Win>> {
        self.wins.borrow().clone()
    }

    fn activate(&self, id: u64) -> bool {
        self.note(format!("activate {id}"));
        if self.activate_ok.get() && self.activate_focuses.get() && !self.stuck.borrow().contains(&id) {
            self.focus(id);
        }
        self.activate_ok.get()
    }

    fn minimize(&self, id: u64) -> bool {
        self.note(format!("minimize {id}"));
        if let Some(wins) = self.wins.borrow_mut().as_mut() {
            for w in wins.iter_mut().filter(|w| w.id == id) {
                w.minimized = true;
                w.focused = false;
            }
        }
        true
    }

    fn set_primary(&self, text: &str) -> bool {
        self.note("primary");
        if self.primary_ok.get() {
            *self.primary.borrow_mut() = Some(text.to_owned());
        }
        if let Some(hook) = self.after_primary.borrow().as_ref() {
            hook(self);
        }
        self.primary_ok.get()
    }

    fn clear_primary(&self, expected: &str) {
        self.note("clear");
        let mut primary = self.primary.borrow_mut();
        if primary.as_deref() == Some(expected) {
            *primary = None;
        }
    }

    fn terminal_text(&self, pid: u32) -> Option<String> {
        self.note("read");
        (pid == EMULATOR).then(|| self.screen.borrow().clone()).flatten()
    }

    fn app_name(&self, class: &str, _pid: u32) -> Option<String> {
        match class {
            "code" => Some("Visual Studio Code".into()),
            "kitty" => Some("kitty".into()),
            _ => self.app.borrow().clone(),
        }
    }

    fn title_mark(&self, tty: u32, title: &str) -> bool {
        self.note("mark");
        if let Some(hook) = self.after_mark.borrow().as_ref() {
            hook(self);
        }
        if !self.title_ok.get() {
            return false;
        }
        self.written.borrow_mut().push(title.to_owned());
        for (_, tabs, _) in self.tabs.borrow_mut().iter_mut() {
            for tab in tabs.iter_mut().filter(|t| t.tty == tty) {
                tab.pushed.push(tab.title.clone());
                if self.title_shows.get() {
                    // Ptyxis adds the foreground command.
                    tab.title = format!("{title} — claude ");
                }
            }
        }
        self.titles_follow();
        true
    }

    fn title_unmark(&self, tty: u32) {
        self.note("unmark");
        for (_, tabs, _) in self.tabs.borrow_mut().iter_mut() {
            for tab in tabs.iter_mut().filter(|t| t.tty == tty) {
                if let Some(old) = tab.pushed.pop() {
                    tab.title = old;
                }
            }
        }
        self.titles_follow();
    }

    fn terminal_reset(&self, tty: u32) -> bool {
        self.note(format!("reset {tty}"));
        true
    }

    fn tab_titled(&self, pid: u32, mark: &str, _route: TabRoute) -> Option<Vec<TabSpot>> {
        self.note("tabs");
        if pid != EMULATOR || !self.tabs_readable.get() {
            return None;
        }
        let wins = self.wins.borrow().clone().unwrap_or_default();
        let mut spots = Vec::new();
        for (id, tabs, selected) in self.tabs.borrow().iter() {
            let frame_title = wins.iter().find(|w| w.id == *id).map(|w| w.title.clone()).unwrap_or_default();
            for (at, _) in tabs.iter().enumerate().filter(|(_, t)| t.title.contains(mark)) {
                spots.push(TabSpot {
                    frame_title: frame_title.clone(),
                    at,
                    selected: *selected,
                    tabs: tabs.len(),
                });
            }
        }
        Some(spots)
    }

    fn select_tab(&self, pid: u32, mark: &str, _route: TabRoute) -> Result<usize, TabError> {
        self.note("select");
        if !self.select_ok.get() {
            return Err(TabError::CantSwitch);
        }
        let front =
            self.wins.borrow().clone().unwrap_or_default().into_iter().find(|w| w.focused && w.pid == pid);
        let front = front.ok_or(TabError::NotFound)?;
        let before = {
            let mut all = self.tabs.borrow_mut();
            let (_, tabs, selected) =
                all.iter_mut().find(|(id, ..)| *id == front.id).ok_or(TabError::NotFound)?;
            let at = tabs.iter().position(|t| t.title.contains(mark)).ok_or(TabError::NotFound)?;
            std::mem::replace(selected, at)
        };
        self.titles_follow();
        if let Some(hook) = self.after_select.borrow().as_ref() {
            hook(self);
        }
        Ok(before)
    }

    fn select_tab_at(&self, _pid: u32, mark: &str, at: usize, _route: TabRoute) -> bool {
        self.note(format!("back {at}"));
        let done = {
            let mut all = self.tabs.borrow_mut();
            match all.iter_mut().find(|(_, tabs, _)| tabs.iter().any(|t| t.title.contains(mark))) {
                Some((_, tabs, selected)) if at < tabs.len() => {
                    *selected = at;
                    true
                }
                _ => false,
            }
        };
        self.titles_follow();
        done
    }
}

impl Keys for World {
    fn ready(&self) -> bool {
        self.keys_ready.get()
    }

    fn paste(&self) -> bool {
        self.note("paste");
        if let Some(hook) = self.after_paste.borrow().as_ref() {
            hook(self);
        }
        self.paste_ok.get()
    }

    fn enter(&self) -> bool {
        self.note("enter");
        if let Some(hook) = self.after_enter.borrow().as_ref() {
            hook(self);
        }
        self.enter_ok.get()
    }
}

impl Desk for World {
    fn locked(&self) -> Option<bool> {
        next(&self.locked)
    }

    fn free_in(&self) -> Option<Duration> {
        self.free.get()
    }

    fn phone_typing(&self) -> bool {
        self.typing.get()
    }

    fn wait(&self, how_long: Duration) {
        self.note(format!("wait {}", how_long.as_millis()));
        self.pass(how_long);
        let looks = self.log().iter().filter(|e| *e == "wait 50").count();
        if self.focus_after_waits.get() == Some(looks) {
            self.focus(WINDOW);
        }
    }

    fn now(&self) -> Instant {
        self.start + self.clock.get()
    }
}

/// The session in a Ptyxis with two terminals.
fn tabs_place() -> Place {
    Place { ptys_under: vec![(200, 1), (150, 2), (EMULATOR, 2)], ..place() }
}

/// Ptyxis window 7 with two tabs, a shell on pts/1 and the session on
/// pts/0, `selected` in front: only the title can tell them apart.
fn two_tabs(selected: usize) -> World {
    let world = World::new();
    world.place_is(tabs_place());
    world.tabbed(vec![(WINDOW, vec![tab(OTHER_TTY, "~/src — bash "), tab(TTY, CLAUDE_TITLE)], selected)]);
    world
}

fn reply(text: &str) -> Ask {
    Ask { session: SESSION.into(), text: Some(text.into()), check: false, confirm: None }
}

fn check_ask() -> Ask {
    Ask { session: SESSION.into(), text: None, check: true, confirm: None }
}

/// A ledger that already confirmed this run of the agent in this Ptyxis,
/// for this phone and session.
fn confirmed() -> Replies {
    let replies = Replies::default();
    let bound = Bound {
        phone: PHONE.into(),
        session: SESSION.into(),
        agent: 300,
        agent_start: 3000,
        emulator: EMULATOR,
        emulator_start: u64::from(EMULATOR) * 10,
    };
    let now = Instant::now();
    let nonce = replies.ledger().mint(bound.clone(), now);
    assert!(replies.ledger().redeem(&nonce, &bound, now));
    replies
}

fn send(world: &World, replies: &Replies, text: &str) -> Result<Answer, Error> {
    answer(&world.pc(), replies, PHONE, &reply(text))
}

fn sent(world: &World) -> Answer {
    send(world, &confirmed(), "Looks good, ship it").expect("an answer")
}

fn outcome(world: &World) -> Outcome {
    sent(world).outcome
}

const NOTHING: [&str; 0] = [];
