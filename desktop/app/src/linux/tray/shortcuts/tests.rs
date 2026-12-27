// SPDX-License-Identifier: GPL-3.0-or-later
//! The shortcuts against a desktop that does as GNOME does, on a private bus.

use std::{
    sync::{Mutex, MutexGuard},
    thread,
};

use zbus::blocking::{Connection as Bus, MessageIterator};

use super::*;
use crate::sys::tests::TestBus;

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap()
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "never: {what}");
        thread::sleep(Duration::from_millis(3));
    }
}

type Has = Vec<(String, String)>;

/// A bind the desktop asks the user about.
struct Question {
    request: String,
    session: String,
    asked: Has,
}

#[derive(Default)]
struct Desk {
    who: Vec<String>,
    /// What it knows for the app, with the keys it goes by.
    has: Has,
    question: Option<Question>,
    /// Every bind, by the names in it.
    binds: Vec<Vec<String>>,
    session: String,
    to: String,
}

struct Desktop {
    bus: Bus,
    desk: Mutex<Desk>,
    has_shortcuts: bool,
}

impl Desktop {
    fn answer(&self, request: &str, code: u32, results: HashMap<&str, Value<'_>>) {
        let to = lock(&self.desk).to.clone();
        self.bus.emit_signal(Some(to.as_str()), request, REQUEST, "Response", &(code, results)).unwrap();
    }

    fn describe(has: &Has) -> Vec<(String, HashMap<String, Value<'static>>)> {
        let about = |keys: &String| HashMap::from([("trigger_description".to_owned(), keys.clone().into())]);
        has.iter().map(|(name, keys)| (name.clone(), about(keys))).collect()
    }

    fn serve(&self, messages: MessageIterator) {
        for message in messages {
            let Ok(message) = message else { return };
            let header = message.header();
            if header.message_type() != Type::MethodCall {
                continue;
            }
            let (Some(member), Some(from)) = (header.member(), header.sender()) else { continue };
            let ours = from.trim_start_matches(':').replace('.', "_");
            let body = message.body();
            match member.as_str() {
                "Register" => {
                    let (app, _): (String, HashMap<String, OwnedValue>) = body.deserialize().unwrap();
                    lock(&self.desk).who.push(app);
                    self.bus.reply(&header, &()).unwrap();
                }
                "Get" if self.has_shortcuts => self.bus.reply(&header, &Value::from(1u32)).unwrap(),
                "Get" => {
                    let none = "org.freedesktop.DBus.Error.UnknownInterface";
                    self.bus.reply_error(&header, none, &"no such interface").unwrap();
                }
                "CreateSession" => {
                    let (options,): (HashMap<String, OwnedValue>,) = body.deserialize().unwrap();
                    let token = |name: &str| String::try_from(options[name].clone()).unwrap();
                    let request = format!("{PORTAL_PATH}/request/{ours}/{}", token("handle_token"));
                    let session = format!("{PORTAL_PATH}/session/{ours}/{}", token("session_handle_token"));
                    lock(&self.desk).to = from.to_string();
                    self.bus.reply(&header, &ObjectPath::try_from(request.as_str()).unwrap()).unwrap();
                    self.answer(&request, 0, HashMap::from([("session_handle", session.into())]));
                }
                "BindShortcuts" => {
                    let (session, shortcuts, _, options): (
                        OwnedObjectPath,
                        Described,
                        String,
                        HashMap<String, OwnedValue>,
                    ) = body.deserialize().unwrap();
                    let token = String::try_from(options["handle_token"].clone()).unwrap();
                    let request = format!("{PORTAL_PATH}/request/{ours}/{token}");
                    self.bus.reply(&header, &ObjectPath::try_from(request.as_str()).unwrap()).unwrap();
                    let trigger = |about: &HashMap<String, OwnedValue>| {
                        String::try_from(about["preferred_trigger"].clone()).unwrap()
                    };
                    let asked: Has =
                        shortcuts.iter().map(|(name, about)| (name.clone(), trigger(about))).collect();
                    let mut desk = lock(&self.desk);
                    desk.binds.push(asked.iter().map(|(name, _)| name.clone()).collect());
                    let knows = |desk: &Desk, name: &str| desk.has.iter().any(|(known, _)| known == name);
                    let known = asked.iter().all(|(name, _)| knows(&desk, name));
                    desk.question = Some(Question { request, session: session.to_string(), asked });
                    drop(desk);
                    // What it knows keeps its keys, and it asks about nothing.
                    if known {
                        self.yes();
                    }
                }
                _ => {
                    // The user's question goes with its request.
                    let path = header.path().map(ToString::to_string).unwrap_or_default();
                    lock(&self.desk).question.take_if(|question| question.request == path);
                    let _ = self.bus.reply(&header, &());
                }
            }
        }
    }

    fn asks(&self) -> bool {
        lock(&self.desk).question.is_some()
    }

    /// The user adds what's asked for.
    fn yes(&self) {
        let mut desk = lock(&self.desk);
        let question = desk.question.take().unwrap();
        let kept = |name: &str, keys: String| {
            desk.has.iter().find(|(known, _)| known == name).map_or(keys, |(_, keys)| keys.clone())
        };
        let has: Has =
            question.asked.into_iter().map(|(name, keys)| (name.clone(), kept(&name, keys))).collect();
        desk.has.clone_from(&has);
        desk.session = question.session;
        drop(desk);
        self.answer(&question.request, 0, HashMap::from([("shortcuts", Self::describe(&has).into())]));
    }

    /// The user closes the question.
    fn no(&self) {
        let question = lock(&self.desk).question.take().unwrap();
        self.answer(&question.request, 2, HashMap::new());
    }

    fn signal(&self, member: &str, body: &(impl Serialize + DynamicType)) {
        let to = lock(&self.desk).to.clone();
        self.bus.emit_signal(Some(to.as_str()), PORTAL_PATH, SHORTCUTS, member, body).unwrap();
    }

    fn press(&self, session: &str, name: &str) {
        let session = ObjectPath::try_from(session).unwrap();
        for (member, token) in [("Activated", "for-the-window"), ("Deactivated", "for-nothing")] {
            let about = HashMap::from([("activation_token", Value::from(token))]);
            self.signal(member, &(&session, name, 1u64, about));
        }
    }

    /// The user picks other keys in the desktop's settings.
    fn settings(&self, name: &str, keys: &str) {
        let mut desk = lock(&self.desk);
        desk.has.iter_mut().filter(|(known, _)| known == name).for_each(|(_, own)| *own = keys.into());
        let session = desk.session.clone();
        let has = Self::describe(&desk.has);
        drop(desk);
        self.signal("ShortcutsChanged", &(ObjectPath::try_from(session).unwrap(), has));
    }

    fn session(&self) -> String {
        lock(&self.desk).session.clone()
    }

    fn binds(&self) -> usize {
        lock(&self.desk).binds.len()
    }

    fn last_bind(&self) -> Vec<String> {
        lock(&self.desk).binds.last().cloned().unwrap_or_default()
    }
}

#[derive(Default)]
struct Fake {
    hotkeys: Mutex<Hotkeys>,
    pressed: Mutex<Vec<TrayEvent>>,
    /// What was passed on with a press, and what wasn't used.
    tokens: Mutex<(Option<String>, Option<String>)>,
    chosen: Mutex<Vec<(&'static str, String)>>,
    left_out: Mutex<Option<bool>>,
    may_ask: AtomicBool,
    again: AtomicBool,
    stopped: AtomicBool,
    changed: Notify,
}

impl App for Fake {
    fn wanted(&self) -> Hotkeys {
        lock(&self.hotkeys).clone()
    }
    fn pressed(&self, event: TrayEvent, token: Option<String>) {
        lock(&self.tokens).0 = token;
        lock(&self.pressed).push(event);
    }
    fn unused(&self, token: String) {
        lock(&self.tokens).1 = Some(token);
    }
    fn take_over(&self, chosen: &[(&'static str, String)]) {
        for (id, keys) in chosen {
            (kind(id).unwrap().set)(&mut lock(&self.hotkeys), keys.clone());
        }
        lock(&self.chosen).extend_from_slice(chosen);
    }
    fn left_out(&self, some: bool) {
        *lock(&self.left_out) = Some(some);
    }
    fn may_ask(&self) -> bool {
        self.may_ask.load(Ordering::Acquire)
    }
    fn ask_again(&self) -> bool {
        self.again.swap(false, Ordering::AcqRel)
    }
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    fn changed(&self) -> &Notify {
        &self.changed
    }
}

impl Fake {
    fn new(shelf: &str, record: &str) -> Self {
        let hotkeys = Hotkeys { shelf: shelf.into(), record: record.into(), ..Hotkeys::default() };
        Self { hotkeys: Mutex::new(hotkeys), ..Self::default() }
    }

    fn set(&self, change: impl FnOnce(&mut Hotkeys)) {
        change(&mut lock(&self.hotkeys));
        self.changed.notify_one();
    }

    fn turn(&self, flag: &AtomicBool) {
        flag.store(true, Ordering::Release);
        self.changed.notify_one();
    }

    fn is_left_out(&self) -> bool {
        *lock(&self.left_out) == Some(true)
    }
}

/// Runs the shortcuts for `app` on `bus` while `does` goes on. Returns whether there are any.
fn with(bus: &TestBus, app: &Fake, file: &std::path::Path, does: impl FnOnce()) -> bool {
    let address = bus.address();
    let client =
        || Client { app, bus: Some(address), file: file.to_owned(), keeps_keys: true, gnome_has: || None };
    thread::scope(|scope| {
        let runs = scope.spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(client().run())
        });
        does();
        app.turn(&app.stopped);
        runs.join().unwrap()
    })
}

/// A desktop on a bus of its own.
fn desktop(has_shortcuts: bool) -> Option<(TestBus, Arc<Desktop>)> {
    let bus = TestBus::start()?;
    let conn = bus.connect().name(PORTAL).unwrap().build().unwrap();
    let messages = MessageIterator::from(&conn);
    let desktop = Arc::new(Desktop { bus: conn, desk: Mutex::default(), has_shortcuts });
    let serves = Arc::clone(&desktop);
    thread::spawn(move || serves.serve(messages));
    Some((bus, desktop))
}

#[test]
fn shortcuts_are_asked_for_once_and_then_come_by_themselves() {
    let Some((bus, desktop)) = desktop(true) else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shortcuts.json");

    // Signed in: nobody is asked until the window is open.
    let app = Fake::new("Ctrl+Alt+S", "Ctrl+Alt+R");
    assert!(with(&bus, &app, &file, || {
        until("it waits", || app.is_left_out());
        assert_eq!((desktop.binds(), lock(&desktop.desk).who.clone()), (0, vec!["g7link".to_owned()]));
        app.turn(&app.may_ask);
        until("it asks", || desktop.asks());
        // Opening the window again changes nothing about the question.
        app.turn(&app.may_ask);
        desktop.yes();
        until("they're in use", || *lock(&app.left_out) == Some(false));
        assert_eq!(desktop.last_bind(), ["shelf", "record-screen"]);
        desktop.press("/org/freedesktop/portal/desktop/session/other/one", "shelf");
        desktop.press(&desktop.session(), "record-screen");
        until("a press", || !lock(&app.pressed).is_empty());
        until("the keys are let go", || lock(&app.tokens).1.is_some());
        assert_eq!(*lock(&app.pressed), [TrayEvent::Record]);
        assert_eq!(*lock(&app.tokens), (Some("for-the-window".into()), Some("for-nothing".into())));
        assert_eq!(desktop.binds(), 1);
    }));

    // The next time they come without a question or a window.
    let app = Fake::new("Ctrl+Alt+S", "Ctrl+Alt+R");
    assert!(with(&bus, &app, &file, || {
        until("they're in use", || *lock(&app.left_out) == Some(false));
        desktop.press(&desktop.session(), "shelf");
        until("a press", || *lock(&app.pressed) == [TrayEvent::Shelf]);
    }));
    assert_eq!(desktop.binds(), 2);
}

#[test]
fn a_no_leaves_the_others_and_is_not_asked_again() {
    let Some((bus, desktop)) = desktop(true) else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shortcuts.json");
    let app = Fake::new("Ctrl+Alt+S", "");
    app.turn(&app.may_ask);
    assert!(with(&bus, &app, &file, || {
        until("it asks", || desktop.asks());
        desktop.yes();
        until("the first is in use", || *lock(&app.left_out) == Some(false));

        app.set(|hotkeys| hotkeys.record = "Ctrl+Alt+R".into());
        until("it asks about the new one", || desktop.asks());
        // A person takes a moment.
        thread::sleep(A_PERSON + Duration::from_millis(50));
        desktop.no();
        until("the first is back", || app.is_left_out());
        assert_eq!(desktop.last_bind(), ["shelf"]);
        desktop.press(&desktop.session(), "shelf");
        until("a press", || *lock(&app.pressed) == [TrayEvent::Shelf]);
    }));

    let app = Fake::new("Ctrl+Alt+S", "Ctrl+Alt+R");
    app.turn(&app.may_ask);
    assert!(with(&bus, &app, &file, || {
        until("the first came alone", || app.is_left_out());
        assert!(!desktop.asks());
        app.turn(&app.again);
        until("it asks again", || desktop.asks());
        desktop.yes();
        until("both are in use", || *lock(&app.left_out) == Some(false));
    }));
}

#[test]
fn keys_changed_here_or_in_the_desktop_are_the_same_in_both() {
    let Some((bus, desktop)) = desktop(true) else { return };
    let dir = tempfile::tempdir().unwrap();
    let app = Fake::new("Ctrl+Alt+S", "Ctrl+Alt+R");
    app.turn(&app.may_ask);
    assert!(with(&bus, &app, &dir.path().join("shortcuts.json"), || {
        until("it asks", || desktop.asks());
        desktop.yes();
        until("they're in use", || *lock(&app.left_out) == Some(false));

        // Here: the desktop would keep the first keys for the same name.
        app.set(|hotkeys| hotkeys.shelf = "Ctrl+Alt+Z".into());
        until("it asks about other keys", || desktop.asks());
        // Changed once more before the answer: the question follows.
        app.set(|hotkeys| hotkeys.shelf = "Ctrl+Alt+X".into());
        until("it asks about the last ones", || {
            desktop.asks() && desktop.last_bind()[0] == "shelf:ctrl+alt+x"
        });
        desktop.yes();
        until("the new keys are in use", || lock(&desktop.desk).has[0].1 == "CTRL+ALT+x");
        until("and pressed", || {
            desktop.press(&desktop.session(), "shelf:ctrl+alt+x");
            thread::sleep(Duration::from_millis(20));
            lock(&app.pressed).last() == Some(&TrayEvent::Shelf)
        });

        // There, and one is taken away.
        let binds = desktop.binds();
        desktop.settings("record-screen", "Press <Super>F9");
        until("the desktop's keys are taken over", || lock(&app.hotkeys).record == "Super+F9");
        desktop.settings("shelf:ctrl+alt+x", "");
        until("it's off here too", || lock(&app.hotkeys).shelf.is_empty());
        app.changed.notify_one();
        thread::sleep(Duration::from_millis(50));
        assert_eq!((desktop.binds(), desktop.asks()), (binds, false), "there's nothing to ask");
    }));
}

#[test]
fn a_desktop_without_shortcuts_for_apps_says_so() {
    let Some((bus, _desktop)) = desktop(false) else { return };
    let dir = tempfile::tempdir().unwrap();
    let app = Fake::new("Ctrl+Alt+S", "Ctrl+Alt+R");
    assert!(!with(&bus, &app, &dir.path().join("shortcuts.json"), || {}));
}

#[test]
fn every_shortcut_has_its_own_setting_and_name() {
    let mut hotkeys = Hotkeys::default();
    for (n, kind) in KINDS.iter().enumerate() {
        (kind.set)(&mut hotkeys, n.to_string());
    }
    for (n, kind) in KINDS.iter().enumerate() {
        assert_eq!((kind.keys)(&hotkeys), n.to_string());
        assert_eq!(KINDS.iter().filter(|other| other.id == kind.id || other.event == kind.event).count(), 1);
    }
    let mut settings = Settings::default();
    settings.set_hotkeys(hotkeys.clone());
    assert_eq!(settings.hotkeys(), hotkeys);

    assert!(keeps_keys("ubuntu:GNOME") && keeps_keys("KDE"));
    assert!(!keeps_keys("Hyprland") && !keeps_keys(""));
}
