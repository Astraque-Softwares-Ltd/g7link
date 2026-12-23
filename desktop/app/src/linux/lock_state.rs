// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether this session is locked, heard from logind's signals instead of
//! asked for over and over.
//!
//! A signal can be lost, and this then stays wrong until the next look. So it
//! is only for what may be late, such as holding phones' notifications.
//! Whatever lets a phone type into, control or capture this PC asks logind at
//! that moment instead: [`super::input::lock_state`], [`super::still_locked`].

use std::{
    collections::HashMap,
    sync::{
        LazyLock, Once,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::watch;
use zbus::{
    MatchRule, Message,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const BUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const LOGIND: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const SESSION: &str = "org.freedesktop.login1.Session";

/// How long the watcher waits before it listens again: this long at first,
/// then twice as long each time, up to the longest.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_LONGEST: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockState {
    /// Nobody can say: the watcher isn't listening, or logind didn't answer.
    Unknown,
    Unlocked,
    Locked,
}

impl From<Option<bool>> for LockState {
    fn from(answer: Option<bool>) -> Self {
        match answer {
            None => Self::Unknown,
            Some(false) => Self::Unlocked,
            Some(true) => Self::Locked,
        }
    }
}

/// The state everyone reads, and how often the watcher has set it.
struct Board {
    state: watch::Sender<LockState>,
    /// Changed only while `state` is locked for writing.
    heard: AtomicU64,
}

static BOARD: LazyLock<Board> = LazyLock::new(Board::new);

impl Board {
    fn new() -> Self {
        Self { state: watch::Sender::new(LockState::Unknown), heard: AtomicU64::new(0) }
    }

    /// What the watcher says.
    fn hear(&self, state: LockState) {
        self.state.send_if_modified(|now| {
            self.heard.fetch_add(1, Ordering::Relaxed);
            std::mem::replace(now, state) != state
        });
    }

    /// Asks, and keeps the answer unless the watcher spoke meanwhile: the
    /// lock may have changed after logind answered.
    fn look(&self, ask: impl FnOnce() -> Option<bool>) -> Option<bool> {
        let heard = self.heard.load(Ordering::Relaxed);
        let answer = ask();
        self.state.send_if_modified(|now| {
            let state = LockState::from(answer);
            self.heard.load(Ordering::Relaxed) == heard && std::mem::replace(now, state) != state
        });
        answer
    }
}

/// The session's lock state as logind last said it. Starts the watcher on
/// first use; it then runs for the life of the app.
pub fn watch() -> watch::Receiver<LockState> {
    static WATCHER: Once = Once::new();
    WATCHER.call_once(|| {
        if let Err(error) = std::thread::Builder::new().name("lock-watch".into()).spawn(keep_listening) {
            tracing::warn!(%error, "can't watch the lock");
        }
    });
    BOARD.state.subscribe()
}

/// Asks logind now and publishes the answer. Blocks: call it off the runtime.
pub fn read_now() -> Option<bool> {
    BOARD.look(super::input::lock_state)
}

fn keep_listening() {
    let mut wait = None;
    loop {
        let started = Instant::now();
        // A connection of its own: listening on the kept one would hold up everyone's answers.
        let ended = Connection::system().and_then(|conn| listen(&conn, &BOARD, super::input::lock_state));
        BOARD.hear(LockState::Unknown);
        match ended {
            Ok(()) => tracing::debug!("logind restarted; listening for the lock again"),
            Err(error) => tracing::debug!(%error, "can't hear about the lock; trying again"),
        }
        // Always a wait, whatever ended it: nothing that keeps failing can spin here.
        let pause = next_wait(wait, started.elapsed());
        wait = Some(pause);
        std::thread::sleep(pause);
    }
}

/// The wait after listening for `listened`, when the one before it was `last`.
fn next_wait(last: Option<Duration>, listened: Duration) -> Duration {
    match last {
        Some(last) if listened < RETRY_LONGEST => (last * 2).min(RETRY_LONGEST),
        _ => RETRY_FIRST,
    }
}

/// Puts what logind says about this session's lock on `board` until logind
/// restarts (`Ok`) or the connection fails.
fn listen(conn: &Connection, board: &Board, ask: impl Fn() -> Option<bool>) -> zbus::Result<()> {
    // Before anything is asked, so that nothing said meanwhile is missed. The replies below wait in it
    // too; there is room for 64 messages.
    let messages = MessageIterator::from(conn);
    let bus = DBusProxy::new(conn)?;
    let signal = || MatchRule::builder().msg_type(Type::Signal);

    let rule = signal().sender(BUS)?.interface(BUS)?.member("NameOwnerChanged")?.arg(0, LOGIND)?;
    bus.add_match_rule(rule.build())?;
    let session = own_session(conn)?;
    let logind = bus.get_name_owner(LOGIND.try_into()?)?;
    let rule = signal().sender(LOGIND)?.path(session.as_str())?.interface(PROPERTIES)?;
    bus.add_match_rule(rule.member("PropertiesChanged")?.build())?;
    let rule = signal().sender(LOGIND)?.path(MANAGER_PATH)?.interface(MANAGER)?;
    bus.add_match_rule(rule.member("PrepareForSleep")?.build())?;

    board.hear(ask().into());
    for msg in messages {
        match heard(&msg?, logind.as_str(), session.as_str()) {
            Heard::Value(locked) => board.hear(Some(locked).into()),
            Heard::ReadAgain => board.hear(ask().into()),
            Heard::Restarted => return Ok(()),
            Heard::Nothing => {}
        }
    }
    Err(zbus::Error::Failure("the bus closed the connection".into()))
}

/// This session's own object: signals come from it, never from `auto`.
fn own_session(conn: &Connection) -> zbus::Result<OwnedObjectPath> {
    let id: String = super::session_property(conn, "Id")?;
    conn.call_method(Some(LOGIND), MANAGER_PATH, Some(MANAGER), "GetSession", &(id,))?.body().deserialize()
}

#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Value(bool),
    /// The lock may have changed, but the message doesn't say to what.
    ReadAgain,
    /// Another process is logind now, or none is.
    Restarted,
    Nothing,
}

/// What a message says about the lock. `logind` is logind's own bus name and
/// `session` this session's object.
fn heard(msg: &Message, logind: &str, session: &str) -> Heard {
    let header = msg.header();
    let (Some(sender), Some(interface), Some(member)) =
        (header.sender(), header.interface(), header.member())
    else {
        return Heard::Nothing;
    };
    let body = msg.body();
    match (interface.as_str(), member.as_str()) {
        (BUS, "NameOwnerChanged") if sender.as_str() == BUS => {
            match body.deserialize::<(String, String, String)>() {
                Ok((name, _, owner)) if name == LOGIND && owner != logind => Heard::Restarted,
                _ => Heard::Nothing,
            }
        }
        // Any program may send a signal straight to this connection, whatever the match rules say.
        _ if sender.as_str() != logind => Heard::Nothing,
        (PROPERTIES, "PropertiesChanged") if header.path().is_some_and(|path| path.as_str() == session) => {
            match body.deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>() {
                Ok((interface, changed, invalidated)) => {
                    locked_from_changed(&interface, &changed, &invalidated)
                }
                Err(_) => Heard::ReadAgain,
            }
        }
        // Awake again.
        (MANAGER, "PrepareForSleep") if body.deserialize::<bool>().is_ok_and(|asleep| !asleep) => {
            Heard::ReadAgain
        }
        _ => Heard::Nothing,
    }
}

/// What a `PropertiesChanged` says about the lock.
fn locked_from_changed(
    interface: &str,
    changed: &HashMap<String, OwnedValue>,
    invalidated: &[String],
) -> Heard {
    const LOCKED_HINT: &str = "LockedHint";
    if interface != SESSION {
        return Heard::Nothing;
    }
    match changed.get(LOCKED_HINT) {
        Some(value) => bool::try_from(value).map_or(Heard::ReadAgain, Heard::Value),
        None if invalidated.iter().any(|name| name == LOCKED_HINT) => Heard::ReadAgain,
        None => Heard::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize},
    };

    use zbus::zvariant::Value;

    use super::{super::tests::TestBus, *};

    const SESSION_PATH: &str = "/org/freedesktop/login1/session/_32";

    fn changed(name: &str, value: impl Into<Value<'static>>) -> HashMap<String, OwnedValue> {
        let value: Value<'static> = value.into();
        HashMap::from([(name.to_owned(), OwnedValue::try_from(value).unwrap())])
    }

    #[test]
    fn only_the_sessions_locked_hint_says_anything() {
        let none = HashMap::new();
        let hint = ["LockedHint".to_owned()];
        assert_eq!(locked_from_changed(SESSION, &changed("LockedHint", true), &[]), Heard::Value(true));
        assert_eq!(locked_from_changed(SESSION, &changed("LockedHint", false), &[]), Heard::Value(false));
        assert_eq!(locked_from_changed(SESSION, &none, &hint), Heard::ReadAgain);
        assert_eq!(locked_from_changed(SESSION, &changed("LockedHint", "yes"), &[]), Heard::ReadAgain);
        assert_eq!(locked_from_changed(SESSION, &changed("IdleHint", true), &[]), Heard::Nothing);
        assert_eq!(locked_from_changed(SESSION, &none, &["IdleHint".to_owned()]), Heard::Nothing);
        let seat = "org.freedesktop.login1.Seat";
        assert_eq!(locked_from_changed(seat, &changed("LockedHint", true), &hint), Heard::Nothing);
    }

    #[test]
    fn an_answer_from_before_a_signal_doesnt_replace_it() {
        let board = Board::new();
        assert_eq!(board.look(|| Some(false)), Some(false));
        assert_eq!(*board.state.borrow(), LockState::Unlocked);
        // Locked just after logind answered "unlocked".
        let late = board.look(|| {
            board.hear(LockState::Locked);
            Some(false)
        });
        assert_eq!(late, Some(false));
        assert_eq!(*board.state.borrow(), LockState::Locked);
        // Even when the signal only repeated what was known.
        board.look(|| {
            board.hear(LockState::Locked);
            Some(false)
        });
        assert_eq!(*board.state.borrow(), LockState::Locked);
        // No answer isn't "unlocked".
        assert_eq!(board.look(|| None), None);
        assert_eq!(*board.state.borrow(), LockState::Unknown);
    }

    #[test]
    fn the_same_state_again_wakes_nobody() {
        let board = Board::new();
        let mut seen = board.state.subscribe();
        board.hear(LockState::Locked);
        assert!(seen.has_changed().unwrap());
        seen.mark_unchanged();
        board.hear(LockState::Locked);
        board.look(|| Some(true));
        assert!(!seen.has_changed().unwrap());
    }

    #[test]
    fn listening_again_always_waits_and_longer_each_time() {
        let mut wait = None;
        let waits: Vec<u64> = (0..6)
            .map(|_| {
                let next = next_wait(wait, Duration::ZERO);
                wait = Some(next);
                next.as_secs()
            })
            .collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
        // It worked for a good while in between: this is a new failure.
        assert_eq!(next_wait(Some(RETRY_LONGEST), Duration::from_secs(3600)), RETRY_FIRST);
    }

    struct FakeSession(Arc<AtomicBool>);

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl FakeSession {
        #[zbus(property)]
        fn id(&self) -> String {
            "2".to_owned()
        }

        #[zbus(property)]
        fn locked_hint(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    struct FakeManager;

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl FakeManager {
        fn get_session(&self, id: &str) -> zbus::fdo::Result<OwnedObjectPath> {
            match id {
                "2" => Ok(OwnedObjectPath::try_from(SESSION_PATH).unwrap()),
                _ => Err(zbus::fdo::Error::Failed("no such session".into())),
            }
        }
    }

    fn fake_logind(bus: &TestBus, locked: &Arc<AtomicBool>) -> Connection {
        bus.connect()
            .name(LOGIND)
            .unwrap()
            .serve_at("/org/freedesktop/login1/session/auto", FakeSession(locked.clone()))
            .unwrap()
            .serve_at(SESSION_PATH, FakeSession(locked.clone()))
            .unwrap()
            .serve_at(MANAGER_PATH, FakeManager)
            .unwrap()
            .build()
            .unwrap()
    }

    fn say_locked(from: &Connection, to: Option<&str>, locked: bool) {
        let changed = HashMap::from([("LockedHint", Value::from(locked))]);
        let body = (SESSION, changed, Vec::<&str>::new());
        from.emit_signal(to, SESSION_PATH, PROPERTIES, "PropertiesChanged", &body).unwrap();
    }

    /// The board once it has heard this often, or after a while.
    fn board_at(board: &Board, times: u64) -> (u64, LockState) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while board.heard.load(Ordering::SeqCst) < times && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        (board.heard.load(Ordering::SeqCst), *board.state.borrow())
    }

    #[test]
    fn the_lock_is_heard_from_logind_and_from_nobody_else() {
        let Some(bus) = TestBus::start() else {
            eprintln!("skipped: dbus-daemon isn't installed");
            return;
        };
        let locked = Arc::new(AtomicBool::new(false));
        let logind = fake_logind(&bus, &locked);
        let conn = bus.connect().build().unwrap();
        let board = Board::new();
        let asked = AtomicUsize::new(0);
        std::thread::scope(|s| {
            // Stopped when this ends, however it ends: that also ends the listening.
            let bus = bus;
            let listening = s.spawn(|| {
                listen(&conn, &board, || {
                    asked.fetch_add(1, Ordering::SeqCst);
                    Some(locked.load(Ordering::SeqCst))
                })
            });
            assert_eq!(board_at(&board, 1), (1, LockState::Unlocked));
            assert_eq!(asked.load(Ordering::SeqCst), 1);

            say_locked(&logind, None, true);
            assert_eq!(board_at(&board, 2), (2, LockState::Locked));
            assert_eq!(asked.load(Ordering::SeqCst), 1, "the signal carries the value");

            // Another program says "unlocked", straight to this connection. Then the PC wakes up, which
            // is the next thing that counts.
            let stranger = bus.connect().build().unwrap();
            say_locked(&stranger, conn.unique_name().map(|name| name.as_str()), false);
            // The bus has passed it on once it answers the stranger's next call.
            DBusProxy::new(&stranger).unwrap().get_id().unwrap();
            locked.store(true, Ordering::SeqCst);
            for asleep in [true, false] {
                logind.emit_signal(None::<&str>, MANAGER_PATH, MANAGER, "PrepareForSleep", &asleep).unwrap();
            }
            assert_eq!(board_at(&board, 3), (3, LockState::Locked));
            assert_eq!(asked.load(Ordering::SeqCst), 2);

            // logind goes away: listening ends, to start over.
            logind.close().unwrap();
            assert!(listening.join().unwrap().is_ok());
        });
    }

    #[test]
    fn listening_ends_when_the_bus_does_or_has_no_logind() {
        let Some(bus) = TestBus::start() else {
            eprintln!("skipped: dbus-daemon isn't installed");
            return;
        };
        let conn = bus.connect().build().unwrap();
        let board = Board::new();
        assert!(listen(&conn, &board, || panic!("nothing to ask")).is_err());

        let locked = Arc::new(AtomicBool::new(true));
        let _logind = fake_logind(&bus, &locked);
        let conn = bus.connect().build().unwrap();
        std::thread::scope(|s| {
            let listening = s.spawn(|| listen(&conn, &board, || Some(true)));
            let heard = board_at(&board, 1);
            drop(bus);
            assert!(listening.join().unwrap().is_err());
            assert_eq!(heard, (1, LockState::Locked));
        });
    }

    #[test]
    #[ignore = "listens to this machine's logind"]
    fn this_machines_logind_can_be_listened_to() {
        let mut state = watch();
        let known = async { state.wait_for(|state| *state != LockState::Unknown).await.map(|s| *s) };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let heard = runtime.block_on(async { tokio::time::timeout(Duration::from_secs(5), known).await });
        assert_eq!(heard.unwrap().unwrap(), super::super::input::lock_state().into());
    }
}
