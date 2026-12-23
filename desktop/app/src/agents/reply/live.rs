// SPDX-License-Identifier: GPL-3.0-or-later
//! This PC: its host, windows, keys and desk, and what it offers phones.

use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use g7_agents::{
    api::{self, ErrorCode, PlaceRefusal, SessionPlaceResult, SessionSource, SessionState, cap},
    client::{Client, ClientError},
};
use g7link_core::{AgentFailure, AgentReply, AgentReplyTarget, AgentSessionReplied, DeviceId};

use super::*;
use crate::sys::text_focus::{TabError, TabRoute, TabSpot};

// ---- This PC ----

/// A session's place as the host's `session.place` answers it.
fn found(result: SessionPlaceResult, folder: &str) -> Found {
    let place = match result {
        SessionPlaceResult::Place(place) => place,
        SessionPlaceResult::Refused(refused) => {
            return match refused.reason {
                PlaceRefusal::Ended => Found::Ended,
                PlaceRefusal::Ambiguous => Found::Ambiguous,
                // A word a newer host sends is a refusal too.
                PlaceRefusal::Place | PlaceRefusal::Unknown => Found::Elsewhere,
            };
        }
    };
    let state = match place.state {
        SessionState::Idle => Now::Idle,
        SessionState::Working => Now::Working,
        SessionState::NeedsYou if place.state_exact => Now::NeedsYou,
        SessionState::NeedsYou | SessionState::NeedsYouGuess => Now::MayNeedYou,
        SessionState::Ended => Now::Ended,
    };
    Found::Place(Place {
        agent: match place.agent {
            api::AgentId::Claude => Agent::Claude,
            api::AgentId::Codex => Agent::Codex,
        },
        source: match place.source {
            SessionSource::Terminal => Source::Terminal,
            SessionSource::DesktopApp => Source::DesktopApp,
            SessionSource::Other => Source::Other,
        },
        state,
        state_exact: place.state_exact,
        pid: place.pid,
        start_ticks: place.start_ticks,
        tty: place.tty,
        foreground: place.foreground,
        ptys_under: place.chain.iter().filter_map(|a| Some((a.pid, a.ptys_under?))).collect(),
        chain: place
            .chain
            .into_iter()
            .map(|a| Ancestor {
                pid: a.pid,
                start_ticks: a.start_ticks,
                comm: a.comm,
                exe_name: a.exe_name.unwrap_or_default(),
            })
            .collect(),
        marks: place.marks,
        folder: folder.to_owned(),
        continue_block: place.continue_block.map(|block| match block {
            api::ContinueBlock::Open => Blocked::Open,
            api::ContinueBlock::Folder => Blocked::Folder,
            api::ContinueBlock::Agent => Blocked::Agent,
        }),
    })
}

/// The agent host, asked from the reply's own thread.
#[derive(Debug)]
pub(super) struct LiveHost {
    pub(super) client: Client,
    pub(super) runtime: tokio::runtime::Handle,
    folder: String,
}

impl LiveHost {
    /// For `session`, asked from a thread of its own. `folder` is the
    /// session's folder label when the page's list has it.
    pub(super) async fn new(client: &Client, folder: Option<String>, session: &str) -> Self {
        let folder = match folder {
            Some(folder) => folder,
            None => client
                .sessions_list(Some(g7link_core::agent::MAX_SESSIONS as u32))
                .await
                .ok()
                .and_then(|list| list.into_iter().find(|s| s.id == session).map(|s| s.folder_label))
                .unwrap_or_default(),
        };
        LiveHost { client: client.clone(), runtime: tokio::runtime::Handle::current(), folder }
    }
}

impl Host for LiveHost {
    fn place(&self, session: &str) -> Result<Found, HostDown> {
        match self.runtime.block_on(self.client.session_place(session.to_owned())) {
            Ok(result) => Ok(found(result, &self.folder)),
            Err(ClientError::Remote(e)) if e.code == ErrorCode::NotFound => Ok(Found::Unknown),
            Err(error) => {
                tracing::info!(%error, "the agent host didn't place a session");
                Err(HostDown)
            }
        }
    }
}

/// The answer as the core passes it to the phone.
fn wire(answer: Answer) -> AgentSessionReplied {
    AgentSessionReplied {
        result: answer.outcome.result().to_owned(),
        reason: answer.outcome.reason().map(str::to_owned),
        target: answer.target.map(wire_target),
        nonce: answer.nonce,
        retry_ms: answer.retry_ms.map(u64::from),
    }
}

pub(super) fn wire_target(target: Target) -> AgentReplyTarget {
    AgentReplyTarget {
        app: target.app,
        agent: target.agent,
        folder: target.folder,
        kind: target.kind.to_owned(),
    }
}

pub(super) fn wire_error(error: Error) -> AgentFailure {
    match error {
        Error::BadMessage => AgentFailure::BadMessage,
        Error::NotFound => AgentFailure::NotFound,
        Error::Busy => AgentFailure::Busy,
        Error::Internal => AgentFailure::Internal,
    }
}

/// A phone's `agent.session.reply` (`text: None` is a check), after the
/// core checked the capability, the toggles and the limits. `folder` is
/// the session's folder label when the page's list has it. Runs on a
/// thread of its own: it waits on windows, the accessibility bus and the
/// keyboard, and asks the host from there.
pub(crate) async fn phone(
    from: DeviceId,
    client: &Client,
    folder: Option<String>,
    session: String,
    text: Option<String>,
    confirm: Option<String>,
) -> Result<AgentReply, AgentFailure> {
    // A host older than `session.place` can't say where a session runs.
    if !client.host().has(cap::PLACE) {
        return Ok(AgentReply::Replied(wire(Answer::refused(Refused::Setup))));
    }
    let host = LiveHost::new(client, folder, &session).await;
    let ask = Ask { session, check: text.is_none(), text, confirm };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let spawned = std::thread::Builder::new().name("agent-reply".into()).spawn(move || {
        let pc = Pc { host: &host, windows: &LiveWindows, keys: &LiveKeys, desk: &LiveDesk };
        let _ = tx.send(answer(&pc, replies(), &from.to_string(), &ask));
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "can't enter a phone's reply");
        return Err(AgentFailure::Internal);
    }
    match rx.await {
        Ok(Ok(answer)) => Ok(AgentReply::Replied(wire(answer))),
        Ok(Err(error)) => Err(wire_error(error)),
        Err(_) => Err(AgentFailure::Internal),
    }
}

/// Offers `agent.reply`, or says what it needs, again when that comes or
/// goes (the extension enabled after login, or updated). One thread for the
/// app's lifetime.
pub(crate) fn watch_setup() {
    const EVERY: Duration = Duration::from_secs(60);
    let spawned = std::thread::Builder::new().name("agent-reply-setup".into()).spawn(|| {
        loop {
            std::thread::sleep(EVERY);
            // Locked, the extension is off: the phone shows "unlock", not "set up".
            if !super::super::host_installed() || crate::sys::input::lock_state() != Some(false) {
                continue;
            }
            let before = *SETUP.lock().unwrap_or_else(|e| e.into_inner());
            if before != Some(offered()) {
                crate::core_host::refresh_capabilities();
            }
        }
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "can't follow what replies need");
    }
}

static REPLIES: OnceLock<Replies> = OnceLock::new();

/// The PC's one ledger.
pub(crate) fn replies() -> &'static Replies {
    REPLIES.get_or_init(Replies::default)
}

/// GNOME Shell's companion extension, the accessibility bus, the session's
/// terminal device and the desktop entries.
#[derive(Debug)]
pub(crate) struct LiveWindows;

impl Windows for LiveWindows {
    fn ready(&self) -> bool {
        crate::sys::shell_clipboard::has_primary() && crate::sys::shell_windows::has_states()
    }

    fn list(&self) -> Option<Vec<Win>> {
        let listed = crate::sys::shell_windows::list()?;
        Some(
            listed
                .into_iter()
                .map(|w| Win {
                    id: w.id,
                    pid: w.pid,
                    class: w.class,
                    title: w.title,
                    focused: w.focused,
                    fullscreen: w.fullscreen,
                    minimized: w.minimized,
                    normal: w.normal,
                    workspace: w.workspace,
                })
                .collect(),
        )
    }

    fn activate(&self, id: u64) -> bool {
        crate::sys::shell_windows::activate(id)
    }

    fn minimize(&self, id: u64) -> bool {
        crate::sys::shell_windows::minimize(id)
    }

    fn set_primary(&self, text: &str) -> bool {
        crate::sys::shell_clipboard::set_primary(text)
    }

    fn clear_primary(&self, expected: &str) {
        crate::sys::shell_clipboard::clear_primary(expected);
    }

    fn terminal_text(&self, pid: u32) -> Option<String> {
        crate::sys::text_focus::focused_terminal_text(pid)
    }

    fn app_name(&self, class: &str, pid: u32) -> Option<String> {
        crate::sys::app_entry::identify(class, pid).map(|app| app.name.clone())
    }

    fn title_mark(&self, tty: u32, title: &str) -> bool {
        crate::sys::tty_title::mark(tty, title)
    }

    fn title_unmark(&self, tty: u32) {
        if !crate::sys::tty_title::unmark(tty) {
            tracing::info!("a terminal's title couldn't be put back after a phone's reply");
        }
    }

    fn terminal_reset(&self, tty: u32) -> bool {
        crate::sys::tty_title::restore(tty)
    }

    fn tab_titled(&self, pid: u32, mark: &str, route: TabRoute) -> Option<Vec<TabSpot>> {
        crate::sys::text_focus::tab_titled(pid, mark, route)
    }

    fn select_tab(&self, pid: u32, mark: &str, route: TabRoute) -> Result<usize, TabError> {
        crate::sys::text_focus::select_tab(pid, mark, route)
    }

    fn select_tab_at(&self, pid: u32, mark: &str, at: usize, route: TabRoute) -> bool {
        crate::sys::text_focus::select_tab_at(pid, mark, at, route)
    }
}

/// The virtual keyboard only: never the portal or a helper program.
#[derive(Debug)]
pub(crate) struct LiveKeys;

impl Keys for LiveKeys {
    fn ready(&self) -> bool {
        crate::sys::input::reply_keyboard()
    }

    fn paste(&self) -> bool {
        // Counted as a phone's input, so the idle check of the next reply
        // doesn't take it for someone at the PC.
        let _ours = crate::sys::text_focus::injecting();
        crate::sys::input::press_reply(crate::sys::input::ReplyKey::Paste)
    }

    fn enter(&self) -> bool {
        let _ours = crate::sys::text_focus::injecting();
        crate::sys::input::press_reply(crate::sys::input::ReplyKey::Enter)
    }
}

#[derive(Debug)]
pub(crate) struct LiveDesk;

impl Desk for LiveDesk {
    fn locked(&self) -> Option<bool> {
        crate::sys::input::lock_state()
    }

    fn free_in(&self) -> Option<Duration> {
        crate::sys::text_focus::free_in(OWNER_AWAY)
    }

    fn phone_typing(&self) -> bool {
        crate::sys::text_focus::phone_typing()
    }

    fn wait(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }

    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// What this PC can do about replies now (`plans/move-and-focus.md` §7.1),
/// each found by asking for it, never by the desktop's name: GNOME Shell on
/// the session bus, the companion extension's window states and PRIMARY,
/// and a virtual keyboard. Asks the desktop (blocking); the answer is kept
/// for [`setup`]. While the PC is locked GNOME turns the extension off, so
/// what was found unlocked stands.
pub(crate) fn offered() -> Setup {
    let kept = *SETUP.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(setup) = kept
        && crate::sys::input::lock_state() == Some(true)
    {
        return setup;
    }
    let shell = crate::sys::shell_windows::has_shell();
    let extension =
        shell && crate::sys::shell_clipboard::has_primary() && crate::sys::shell_windows::has_states();
    let setup = Setup::of(shell, extension, crate::sys::input::reply_keyboard_possible());
    *SETUP.lock().unwrap_or_else(|e| e.into_inner()) = Some(setup);
    setup
}

/// Whether replies can be typed on this PC, and if not, what they need first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setup {
    Ready,
    /// No window backend for this desktop: GNOME Shell isn't on the bus.
    Desktop,
    /// The companion extension is missing or too old.
    Extension,
    /// No virtual keyboard can be made.
    Keyboard,
}

impl Setup {
    /// In this order: the desktop, its extension, the keyboard.
    pub(super) fn of(shell: bool, extension: bool, keyboard: bool) -> Setup {
        match (shell, extension, keyboard) {
            (false, ..) => Setup::Desktop,
            (true, false, _) => Setup::Extension,
            (true, true, false) => Setup::Keyboard,
            (true, true, true) => Setup::Ready,
        }
    }
}

/// The capabilities a PC in `setup` offers: `agent.reply`, or the one word
/// that says what it needs (docs/protocol/agents.md §9); and `agent.move`
/// beside `agent.reply` while the agent host can close sessions.
pub(crate) fn capabilities(setup: Setup, host_moves: bool) -> Vec<&'static str> {
    use g7link_core::{
        session_move,
        session_reply::{self, needs},
    };
    match setup {
        Setup::Ready if host_moves => vec![session_reply::CAP, session_move::CAP],
        Setup::Ready => vec![session_reply::CAP],
        Setup::Desktop => vec![needs::DESKTOP],
        Setup::Extension => vec![needs::EXTENSION],
        Setup::Keyboard => vec![needs::KEYBOARD],
    }
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);

/// What [`offered`] found last, for Settings: `ready`, `desktop`,
/// `extension`, `keyboard`, or empty when it hasn't been asked.
pub(crate) fn setup() -> &'static str {
    match *SETUP.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(Setup::Ready) => "ready",
        Some(Setup::Desktop) => "desktop",
        Some(Setup::Extension) => "extension",
        Some(Setup::Keyboard) => "keyboard",
        None => "",
    }
}
