// SPDX-License-Identifier: GPL-3.0-or-later
//! Hears from logind that the PC is about to sleep, or woke, and has the sleep
//! wait a moment so that the phones can be told first.

use std::{
    os::fd::OwnedFd,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};

use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, connection::Builder},
    message::Type,
    zvariant,
};

use super::TrayEvent;

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// The longest a sleep waits for [`TrayEvent::Sleeping`] to be handled.
pub(crate) const HOLD_FOR: Duration = Duration::from_millis(300);

/// Listens until dropped.
pub(super) struct Listener(Arc<Mutex<Line>>);

#[derive(Default)]
struct Line {
    /// Closing it ends the thread that listens on it.
    conn: Option<Connection>,
    stopped: bool,
}

impl Listener {
    pub(super) fn start(emit: impl Fn(TrayEvent) + Send + 'static) -> Self {
        let system = || Builder::system()?.method_timeout(CALL_TIMEOUT).build();
        Self::on(system, HOLD_FOR, emit)
    }

    fn on(
        connect: impl FnOnce() -> zbus::Result<Connection> + Send + 'static,
        hold: Duration,
        emit: impl Fn(TrayEvent) + Send + 'static,
    ) -> Self {
        let listener = Self(Arc::default());
        let line = Arc::clone(&listener.0);
        let thread = std::thread::Builder::new().name("tray-login1-monitor".into()).spawn(move || {
            let ended = connect().and_then(|conn| {
                {
                    let mut line = locked(&line);
                    if line.stopped {
                        return Ok(());
                    }
                    line.conn = Some(conn.clone());
                }
                listen(&conn, hold, emit)
            });
            if let Err(error) = ended {
                tracing::debug!(%error, "can't hear when the PC sleeps");
            }
        });
        if let Err(error) = thread {
            tracing::warn!(%error, "can't hear when the PC sleeps");
        }
        listener
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let conn = {
            let mut line = locked(&self.0);
            line.stopped = true;
            line.conn.take()
        };
        if let Some(conn) = conn {
            let _ = conn.close();
        }
    }
}

fn locked(line: &Mutex<Line>) -> MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reports each sleep and each wake until the connection closes.
fn listen(conn: &Connection, hold: Duration, emit: impl Fn(TrayEvent)) -> zbus::Result<()> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(LOGIND)?
        .path(MANAGER_PATH)?
        .interface(MANAGER)?
        .member("PrepareForSleep")?
        .build();
    // Only these signals wait in it: a reply kept there would keep the lock it carries.
    let signals = MessageIterator::for_match_rule(rule, conn, None)?;
    let mut lock = delay_sleep(conn);
    for signal in signals {
        match signal?.body().deserialize::<bool>() {
            Ok(true) => {
                let handling = lock.take().map(|lock| let_go_soon(lock, hold));
                emit(TrayEvent::Sleeping);
                drop(handling);
            }
            Ok(false) => {
                emit(TrayEvent::Resumed);
                lock = delay_sleep(conn);
            }
            Err(error) => tracing::debug!(%error, "logind said something else about sleep"),
        }
    }
    Ok(())
}

/// Lets go of `lock` when the returned sender is dropped, or after `hold`,
/// whichever comes first.
fn let_go_soon(lock: OwnedFd, hold: Duration) -> mpsc::Sender<()> {
    let (handling, handled) = mpsc::channel();
    // Without the thread, the lock goes at once.
    let _ = std::thread::Builder::new().name("sleep-lock".into()).spawn(move || {
        let _ = handled.recv_timeout(hold);
        drop(lock);
    });
    handling
}

/// Asks logind to wait with a sleep until the returned lock is closed. `None`
/// if it won't: the PC then sleeps as if G7 Link weren't there.
fn delay_sleep(conn: &Connection) -> Option<OwnedFd> {
    let why = "Tells your phone this PC is going to sleep";
    conn.call_method(
        Some(LOGIND),
        MANAGER_PATH,
        Some(MANAGER),
        "Inhibit",
        &("sleep", "G7 Link", why, "delay"),
    )
    .and_then(|reply| reply.body().deserialize::<zvariant::OwnedFd>())
    .inspect_err(|error| tracing::debug!(%error, "sleep doesn't wait for G7 Link"))
    .ok()
    .map(OwnedFd::from)
}

#[cfg(test)]
mod tests {
    use std::{io::Read, os::unix::net::UnixStream};

    use super::*;
    use crate::sys::tests::TestBus;

    const PATIENCE: Duration = Duration::from_secs(10);

    /// logind, which hands out one end of a socket pair as the lock and the
    /// other to the test. `None`: it refused.
    struct FakeLogind {
        refuses: bool,
        asked: Mutex<mpsc::Sender<Option<UnixStream>>>,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl FakeLogind {
        fn inhibit(
            &self,
            what: &str,
            who: &str,
            _why: &str,
            mode: &str,
        ) -> zbus::fdo::Result<zvariant::OwnedFd> {
            assert_eq!((what, who, mode), ("sleep", "G7 Link", "delay"));
            let asked = self.asked.lock().unwrap();
            if self.refuses {
                asked.send(None).unwrap();
                return Err(zbus::fdo::Error::AccessDenied("not you".into()));
            }
            let (ours, theirs) = UnixStream::pair().unwrap();
            asked.send(Some(ours)).unwrap();
            Ok(OwnedFd::from(theirs).into())
        }
    }

    /// A listener on a bus of its own, whose handler of `Sleeping` is busy until `handled`.
    struct Rig {
        listener: Listener,
        events: mpsc::Receiver<TrayEvent>,
        asked: mpsc::Receiver<Option<UnixStream>>,
        handled: mpsc::Sender<()>,
        logind: Connection,
        _bus: TestBus,
    }

    impl Rig {
        fn start(refuses: bool, hold: Duration) -> Option<Self> {
            let Some(bus) = TestBus::start() else {
                eprintln!("skipped: dbus-daemon isn't installed");
                return None;
            };
            let (ask, asked) = mpsc::channel();
            let fake = FakeLogind { refuses, asked: Mutex::new(ask) };
            let logind = bus.connect().name(LOGIND).unwrap().serve_at(MANAGER_PATH, fake).unwrap();
            let logind = logind.build().unwrap();
            let (event, events) = mpsc::channel();
            let (handled, busy) = mpsc::channel();
            let builder = bus.connect();
            let listener = Listener::on(
                move || builder.build(),
                hold,
                move |heard| {
                    let _ = event.send(heard);
                    if heard == TrayEvent::Sleeping {
                        let _ = busy.recv_timeout(PATIENCE);
                    }
                },
            );
            Some(Self { listener, events, asked, handled, logind, _bus: bus })
        }

        fn say(&self, sleeping: bool) {
            self.logind
                .emit_signal(None::<&str>, MANAGER_PATH, MANAGER, "PrepareForSleep", &sleeping)
                .unwrap();
        }

        fn heard(&self) -> TrayEvent {
            self.events.recv_timeout(PATIENCE).unwrap()
        }

        /// The test's end of the lock asked for next. Listening has started once one was asked for.
        fn lock(&self) -> Option<UnixStream> {
            self.asked.recv_timeout(PATIENCE).unwrap()
        }
    }

    /// Whether the other end of the lock is closed by then.
    fn let_go_within(mut lock: &UnixStream, time: Duration) -> bool {
        lock.set_read_timeout(Some(time)).unwrap();
        matches!(lock.read(&mut [0]), Ok(0))
    }

    #[test]
    fn the_sleep_waits_while_the_phones_are_told_and_no_longer() {
        let Some(rig) = Rig::start(false, 6 * PATIENCE) else { return };
        let lock = rig.lock().unwrap();
        rig.say(true);
        assert_eq!(rig.heard(), TrayEvent::Sleeping);
        assert!(!let_go_within(&lock, Duration::from_millis(100)), "still telling them");
        rig.handled.send(()).unwrap();
        assert!(let_go_within(&lock, PATIENCE));

        // Awake: there is a lock for the next sleep.
        rig.say(false);
        assert_eq!(rig.heard(), TrayEvent::Resumed);
        let next = rig.lock().unwrap();
        assert!(!let_go_within(&next, Duration::from_millis(100)));
    }

    #[test]
    fn the_sleep_doesnt_wait_for_a_slow_answer() {
        let Some(rig) = Rig::start(false, Duration::from_millis(50)) else { return };
        let lock = rig.lock().unwrap();
        rig.say(true);
        assert_eq!(rig.heard(), TrayEvent::Sleeping);
        // Nobody says it was handled, and the handler is busy for longer than this waits.
        assert!(let_go_within(&lock, PATIENCE / 2));
    }

    #[test]
    fn sleep_is_heard_without_a_lock_too() {
        let Some(rig) = Rig::start(true, HOLD_FOR) else { return };
        for _ in 0..2 {
            assert!(rig.lock().is_none());
            rig.say(true);
            assert_eq!(rig.heard(), TrayEvent::Sleeping);
            rig.handled.send(()).unwrap();
            rig.say(false);
            assert_eq!(rig.heard(), TrayEvent::Resumed);
        }
    }

    #[test]
    fn dropping_the_listener_ends_it_and_frees_the_lock() {
        let Some(rig) = Rig::start(false, HOLD_FOR) else { return };
        let lock = rig.lock().unwrap();
        let Rig { listener, events, logind: _logind, _bus, .. } = rig;
        drop(listener);
        assert!(let_go_within(&lock, PATIENCE));
        // The thread has dropped its handler.
        assert_eq!(events.recv_timeout(PATIENCE), Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
