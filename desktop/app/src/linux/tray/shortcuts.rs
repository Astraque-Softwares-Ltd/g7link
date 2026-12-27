// SPDX-License-Identifier: GPL-3.0-or-later
//! The shortcuts that work anywhere, and where they come from on Wayland: the
//! desktop has them, through its portal. It asks the user once, keeps the keys,
//! and says when they're pressed.

use std::{
    collections::HashMap,
    convert::Infallible,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio::sync::Notify;
use zbus::{
    Connection, MatchRule, Message, MessageStream,
    export::futures_core::Stream,
    message::Type,
    zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

use super::{
    SharedHandler, TrayEvent,
    hotkeys::{Hotkeys, canonical, hotkey_to_portal_trigger, hotkeys, run_x11_hotkey_loop, update_hotkeys},
    windows::record_foreground_window,
};
use crate::{
    atomic_file,
    bridge::native::ffi::linux_set_activation_token,
    core_host,
    settings::Settings,
    state::Changes,
    sys::{launch_feedback, toast::is_activation_token},
};

mod answers;
#[cfg(test)]
mod tests;

use answers::{Answers, Bound, Keys, Plan, Wanted, id_of, keys_said};

/// Something a shortcut is offered for.
pub(super) struct Kind {
    /// The desktop knows it by this name, and people bind keys to it.
    pub(super) id: &'static str,
    /// What the desktop's own question and settings call it.
    about: &'static str,
    pub(super) event: TrayEvent,
    pub(super) keys: fn(&Hotkeys) -> &str,
    set: fn(&mut Hotkeys, String),
}

macro_rules! kind {
    ($id:literal, $about:literal, $event:ident, $field:ident) => {
        Kind {
            id: $id,
            about: $about,
            event: TrayEvent::$event,
            keys: |hotkeys| &hotkeys.$field,
            set: |hotkeys, keys| hotkeys.$field = keys,
        }
    };
}

pub(super) const KINDS: [Kind; 9] = [
    kind!("take-photo", "Take photo with phone", TakePhoto, photo),
    kind!("scan-document", "Scan document with phone", ScanDocument, scan),
    kind!("command-palette", "Open Command Palette", CommandPalette, palette),
    kind!("shelf", "Open File Shelf", Shelf, shelf),
    kind!("record-screen", "Record the screen, or stop", Record, record),
    kind!("pause-recording", "Pause or resume the recording", PauseRecording, record_pause),
    kind!("mute-recording", "Switch the recording's microphone off or on", MuteRecording, record_mute),
    kind!("recording-camera", "Show the recording's camera another way", NextCamera, record_camera),
    kind!("draw-recording", "Draw on the screen while recording", Draw, record_draw),
];

fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.id == id)
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
/// The desktop entry's name.
const APP: &str = "g7link";

/// How long the desktop may take to answer a call. At sign-in the first one
/// starts its portal.
const PATIENCE: Duration = Duration::from_secs(60);
/// The first pause before asking again, when the desktop's portal is away.
const RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);
/// A failure that takes this long was a person saying no: GNOME calls a closed
/// question a failure as well.
const A_PERSON: Duration = Duration::from_millis(700);

/// How long a window may take to come up after its keys. GNOME shows a busy
/// pointer until it's told that none will.
const A_WINDOW: Duration = Duration::from_millis(600);

type Options<'a> = HashMap<&'static str, Value<'a>>;

/// Why the shortcuts end.
#[derive(Debug)]
enum End {
    Stopped,
    /// This desktop has no shortcuts for apps.
    Unsupported,
    Lost(String),
}

fn lost(error: impl std::fmt::Display) -> End {
    End::Lost(error.to_string())
}

/// What the shortcuts need of the app.
trait App {
    fn wanted(&self) -> Hotkeys;
    /// A window it opens or raises may take the focus with `token`.
    fn pressed(&self, event: TrayEvent, token: Option<String>);
    /// No window comes for `token`.
    fn unused(&self, token: String);
    /// The user chose these keys in the desktop: empty for none.
    fn take_over(&self, chosen: &[(&'static str, String)]);
    /// Whether some of them aren't in use.
    fn left_out(&self, some: bool);
    fn may_ask(&self) -> bool;
    /// Whether the user wants to be asked again, once.
    fn ask_again(&self) -> bool;
    fn stopped(&self) -> bool;
    /// Notified after any of that changed.
    fn changed(&self) -> &Notify;
}

/// The connection to the desktop's portal.
struct Portal {
    conn: Connection,
    stream: MessageStream,
    /// Whoever is the portal, and the only one that's listened to.
    owner: String,
    /// This connection's part of the paths of what it asks for.
    ours: String,
    count: u32,
}

async fn call<B: Serialize + DynamicType>(
    conn: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<Message> {
    let call = conn.call_method(Some(PORTAL), path, Some(interface), method, body);
    match tokio::time::timeout(PATIENCE, call).await {
        Ok(answer) => answer,
        Err(_) => Err(zbus::Error::Failure(format!("{method} wasn't answered"))),
    }
}

impl Portal {
    async fn open(conn: Connection) -> Result<Self, End> {
        // Newer portals are told which app this is. The others go by how it was
        // started, and have no such call.
        let who = (APP, Options::new());
        if let Err(error) =
            call(&conn, PORTAL_PATH, "org.freedesktop.host.portal.Registry", "Register", &who).await
        {
            tracing::debug!(%error, "the portal wasn't told which app this is");
        }
        let version = (SHORTCUTS, "version");
        if let Err(error) = call(&conn, PORTAL_PATH, "org.freedesktop.DBus.Properties", "Get", &version).await
        {
            return Err(if has_none(&error) { End::Unsupported } else { lost(error) });
        }
        let bus = zbus::fdo::DBusProxy::new(&conn).await.map_err(lost)?;
        let name = zbus::names::BusName::try_from(PORTAL).map_err(lost)?;
        let owner = bus.get_name_owner(name).await.map_err(lost)?.to_string();
        let signals = || MatchRule::builder().msg_type(Type::Signal);
        let from_portal = signals().sender(PORTAL).map_err(lost)?.build();
        let its_owner = signals()
            .sender("org.freedesktop.DBus")
            .and_then(|rule| rule.member("NameOwnerChanged"))
            .and_then(|rule| rule.add_arg(PORTAL))
            .map_err(lost)?
            .build();
        for rule in [from_portal, its_owner] {
            bus.add_match_rule(rule).await.map_err(lost)?;
        }
        let ours = conn.unique_name().map(|name| name.trim_start_matches(':').replace('.', "_"));
        let stream = MessageStream::from(&conn);
        Ok(Self { conn, stream, owner, ours: ours.unwrap_or_default(), count: 0 })
    }

    /// The portal's next signal.
    async fn next(&mut self) -> Result<Message, End> {
        loop {
            let next = std::future::poll_fn(|cx| Pin::new(&mut self.stream).poll_next(cx)).await;
            let message = next.ok_or_else(|| lost("the session bus went away"))?.map_err(lost)?;
            let header = message.header();
            let from = header.sender().map(|name| name.as_str());
            if header.message_type() != Type::Signal {
                continue;
            }
            if from == Some("org.freedesktop.DBus")
                && header.member().is_some_and(|member| member == "NameOwnerChanged")
                && message.body().deserialize::<(&str, &str, &str)>().is_ok_and(|(name, ..)| name == PORTAL)
            {
                return Err(lost("the desktop's portal went away"));
            }
            if from == Some(self.owner.as_str()) {
                drop(header);
                return Ok(message);
            }
        }
    }

    /// A name for the next request or session, and the path of a request with it.
    fn name(&mut self) -> (String, String) {
        self.count += 1;
        let name = format!("g7link_keys_{}", self.count);
        let path = format!("{PORTAL_PATH}/request/{}/{name}", self.ours);
        (name, path)
    }

    async fn create(&mut self) -> Result<OwnedObjectPath, End> {
        let (name, request) = self.name();
        let options = Options::from([
            ("handle_token", name.as_str().into()),
            ("session_handle_token", name.as_str().into()),
        ]);
        call(&self.conn, PORTAL_PATH, SHORTCUTS, "CreateSession", &(options,)).await.map_err(lost)?;
        let answer = async {
            loop {
                if let Some(answer) = answer_to(&self.next().await?, &request) {
                    return Ok(answer);
                }
            }
        };
        let answer = tokio::time::timeout(PATIENCE, answer).await;
        let (code, results) = answer.map_err(|_| lost("no session was opened"))??;
        let session = results.get("session_handle").and_then(|value| {
            let text = String::try_from(value.clone()).ok();
            text.or_else(|| OwnedObjectPath::try_from(value.clone()).ok().map(|path| path.to_string()))
        });
        match session.map(OwnedObjectPath::try_from) {
            Some(Ok(session)) if code == 0 => Ok(session),
            _ => Err(lost(format!("no session was opened: {code}"))),
        }
    }

    async fn close(&self, path: &str, interface: &str) {
        let _ = call(&self.conn, path, interface, "Close", &()).await;
    }
}

/// Whether the error says that there's no portal, or none with shortcuts.
fn has_none(error: &zbus::Error) -> bool {
    let zbus::Error::MethodError(name, ..) = error else { return false };
    let kinds = ["UnknownInterface", "UnknownMethod", "UnknownProperty", "InvalidArgs", "ServiceUnknown"];
    name.strip_prefix("org.freedesktop.DBus.Error.").is_some_and(|kind| kinds.contains(&kind))
}

/// What the portal answered to the request at `path`, if `message` is that.
fn answer_to(message: &Message, path: &str) -> Option<(u32, HashMap<String, OwnedValue>)> {
    let header = message.header();
    let ours = header.interface().is_some_and(|interface| interface == REQUEST)
        && header.member().is_some_and(|member| member == "Response")
        && header.path().is_some_and(|at| at.as_str() == path);
    ours.then(|| message.body().deserialize().ok()).flatten()
}

type Described = Vec<(String, HashMap<String, OwnedValue>)>;

fn read(shortcuts: Described) -> Vec<(String, Keys)> {
    let keys = |about: HashMap<String, OwnedValue>| {
        let said = about.get("trigger_description").and_then(|said| <&str>::try_from(said).ok());
        keys_said(said.unwrap_or_default())
    };
    shortcuts.into_iter().map(|(name, about)| (name, keys(about))).collect()
}

/// How the desktop took a request for shortcuts.
enum Reply {
    Has(OwnedObjectPath, Vec<(String, Keys)>),
    Refused,
    /// Something else is wanted by now.
    Outdated,
}

struct Client<'a> {
    app: &'a dyn App,
    /// Another bus than the session's, for tests.
    bus: Option<&'a str>,
    /// Where the user's answers are kept.
    file: PathBuf,
    /// This desktop asks the user, and then goes on with a shortcut's first keys
    /// whatever it's told.
    keeps_keys: bool,
    /// What GNOME already has for this app.
    gnome_has: fn() -> Option<String>,
}

impl Client<'_> {
    /// Keeps the shortcuts until the app ends. False where there are none.
    async fn run(&self) -> bool {
        let mut pause = RETRY;
        loop {
            match self.serve(&mut pause).await {
                Err(End::Stopped) => return true,
                Err(End::Unsupported) => return false,
                Err(End::Lost(error)) => tracing::info!(%error, "no shortcuts from the desktop now"),
                Ok(never) => match never {},
            }
            let stopped = async {
                while !self.app.stopped() {
                    self.app.changed().notified().await;
                }
            };
            if tokio::time::timeout(pause, stopped).await.is_ok() {
                return true;
            }
            pause = (pause * 2).min(LONGEST_RETRY);
        }
    }

    fn load(&self) -> Answers {
        if !self.file.exists()
            && let Some(setting) = (self.gnome_has)()
        {
            return Answers::from_gnome(&setting, KINDS.iter().map(|kind| kind.id));
        }
        atomic_file::read_json(&self.file)
    }

    fn save(&self, answers: &Answers) {
        if let Err(error) = atomic_file::write_json(&self.file, answers) {
            tracing::warn!(%error, "can't save what the desktop answered about shortcuts");
        }
    }

    fn plan(&self, answers: &Answers) -> Plan {
        let hotkeys = self.app.wanted();
        let wanted: Vec<_> = KINDS
            .iter()
            .filter_map(|kind| Some(Wanted { id: kind.id, keys: canonical((kind.keys)(&hotkeys))? }))
            .collect();
        answers.plan(&wanted, self.app.may_ask() || !self.keeps_keys, self.keeps_keys)
    }

    async fn serve(&self, pause: &mut Duration) -> Result<Infallible, End> {
        let conn = match self.bus {
            Some(address) => zbus::connection::Builder::address(address).map_err(lost)?.build().await,
            None => Connection::session().await,
        };
        let mut portal = Portal::open(conn.map_err(lost)?).await?;
        let mut answers = self.load();
        // One session binds once: other shortcuts need another.
        let mut session: Option<OwnedObjectPath> = None;
        let mut bound: Vec<Bound> = Vec::new();
        loop {
            if self.app.stopped() {
                if let Some(session) = &session {
                    portal.close(session, SESSION).await;
                }
                return Err(End::Stopped);
            }
            if self.app.ask_again() {
                answers.ask_again();
            }
            let plan = self.plan(&answers);
            if plan.bind != bound {
                if let Some(session) = session.take() {
                    portal.close(&session, SESSION).await;
                }
                bound.clear();
                if !plan.bind.is_empty() {
                    match self.bind(&mut portal, &answers, &plan).await? {
                        Reply::Has(path, has) => {
                            *pause = RETRY;
                            let chosen = answers.bound(&plan.bind, &has, self.keeps_keys);
                            self.save(&answers);
                            bound = plan.bind;
                            bound.retain(|one| {
                                !self.keeps_keys || has.iter().any(|(name, _)| *name == one.name)
                            });
                            self.take_over(&mut bound, &chosen);
                            session = Some(path);
                        }
                        Reply::Refused => {
                            answers.refused(&plan);
                            self.save(&answers);
                        }
                        Reply::Outdated => {}
                    }
                    continue;
                }
            }
            self.app.left_out(plan.left_out);
            tokio::select! {
                message = portal.next() => {
                    let message = message?;
                    let Some(session) = &session else { continue };
                    if let Some(has) = self.heard(&message, session)? {
                        let chosen = answers.changed(&bound, &has, self.keeps_keys);
                        if !chosen.is_empty() {
                            self.save(&answers);
                            self.take_over(&mut bound, &chosen);
                        }
                    }
                }
                () = self.app.changed().notified() => {}
            }
        }
    }

    fn take_over(&self, bound: &mut Vec<Bound>, chosen: &[(&'static str, String)]) {
        for (id, keys) in chosen {
            for one in bound.iter_mut().filter(|one| one.id == *id) {
                one.keys.clone_from(keys);
            }
        }
        bound.retain(|one| !one.keys.is_empty());
        if !chosen.is_empty() {
            self.app.take_over(chosen);
        }
    }

    async fn bind(&self, portal: &mut Portal, answers: &Answers, plan: &Plan) -> Result<Reply, End> {
        let session = portal.create().await?;
        let (name, request) = portal.name();
        let triggers: Vec<_> =
            plan.bind.iter().map(|one| hotkey_to_portal_trigger(&one.keys).unwrap_or_default()).collect();
        let shortcuts: Vec<(&str, Options<'_>)> = plan
            .bind
            .iter()
            .zip(&triggers)
            .map(|(one, trigger)| {
                let about = kind(one.id).map_or(one.id, |kind| kind.about);
                let about = [("description", about.into()), ("preferred_trigger", trigger.as_str().into())];
                (one.name.as_str(), Options::from(about))
            })
            .collect();
        let options = Options::from([("handle_token", name.as_str().into())]);
        let asked = Instant::now();
        call(&portal.conn, PORTAL_PATH, SHORTCUTS, "BindShortcuts", &(&session, shortcuts, "", options))
            .await
            .map_err(lost)?;
        let reply = loop {
            tokio::select! {
                message = portal.next() => {
                    let Some((code, mut results)) = answer_to(&message?, &request) else { continue };
                    if code == 0 {
                        let has = results.remove("shortcuts").and_then(|has| Described::try_from(has).ok());
                        if has.is_none() && self.keeps_keys {
                            return Err(lost("the desktop didn't say which shortcuts it has"));
                        }
                        return Ok(Reply::Has(session, read(has.unwrap_or_default())));
                    }
                    if code != 1 && asked.elapsed() < A_PERSON {
                        return Err(lost(format!("the shortcuts weren't bound: {code}")));
                    }
                    break Reply::Refused;
                }
                () = self.app.changed().notified() => {
                    if self.app.stopped() || self.plan(answers) != *plan {
                        portal.close(&request, REQUEST).await;
                        break Reply::Outdated;
                    }
                }
            }
        };
        portal.close(&session, SESSION).await;
        Ok(reply)
    }

    /// Passes a press on. Returns the shortcuts when the desktop says they changed.
    fn heard(&self, message: &Message, session: &ObjectPath<'_>) -> Result<Option<Vec<(String, Keys)>>, End> {
        let header = message.header();
        let (Some(interface), Some(member)) = (header.interface(), header.member()) else { return Ok(None) };
        match (interface.as_str(), member.as_str()) {
            (SHORTCUTS, "Activated" | "Deactivated") => {
                let body = message.body();
                let press = body.deserialize::<(ObjectPath<'_>, &str, u64, HashMap<&str, Value<'_>>)>();
                let Ok((of, name, _, mut about)) = press else { return Ok(None) };
                if of != *session {
                    return Ok(None);
                }
                let token = about.remove("activation_token").and_then(|token| String::try_from(token).ok());
                let token = token.filter(|token| is_activation_token(token));
                match (kind(id_of(name)), token) {
                    (Some(kind), token) if member == "Activated" => self.app.pressed(kind.event, token),
                    (_, Some(token)) => self.app.unused(token),
                    _ => {}
                }
            }
            (SHORTCUTS, "ShortcutsChanged") => {
                if let Ok((of, has)) = message.body().deserialize::<(OwnedObjectPath, Described)>()
                    && *of == *session
                {
                    return Ok(Some(read(has)));
                }
            }
            (SESSION, "Closed") if header.path() == Some(session) => {
                return Err(lost("the desktop ended the shortcuts"));
            }
            _ => {}
        }
        Ok(None)
    }
}

static CHANGED: Notify = Notify::const_new();
/// The main window has been open: a question about shortcuts isn't out of the blue.
static MAY_ASK: AtomicBool = AtomicBool::new(false);
static ASK_AGAIN: AtomicBool = AtomicBool::new(false);
static NOTE: AtomicU8 = AtomicU8::new(ALL_IN_USE);
const ALL_IN_USE: u8 = 0;
const SOME_LEFT_OUT: u8 = 1;
const NO_SHORTCUTS: u8 = 2;

pub(super) fn wake() {
    CHANGED.notify_one();
}

/// The main window opened, so the desktop may ask about new shortcuts now.
pub fn offer_shortcuts() {
    MAY_ASK.store(true, Ordering::Release);
    wake();
}

/// The user wants to be asked about the ones they said no to.
pub fn ask_for_shortcuts_again() {
    ASK_AGAIN.store(true, Ordering::Release);
    offer_shortcuts();
}

/// What the settings page says about the shortcuts: "ask" when the desktop
/// hasn't let G7 Link use some, "none" where it has none for apps.
pub fn shortcuts_note() -> &'static str {
    match NOTE.load(Ordering::Acquire) {
        SOME_LEFT_OUT => "ask",
        NO_SHORTCUTS => "none",
        _ => "",
    }
}

fn note(now: u8) {
    if NOTE.swap(now, Ordering::AcqRel) != now
        && let Some(host) = core_host::try_host()
    {
        host.hub.changed(Changes::PREFS);
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    handler: Arc<SharedHandler>,
}

impl App for Running {
    fn wanted(&self) -> Hotkeys {
        hotkeys()
    }

    fn pressed(&self, event: TrayEvent, token: Option<String>) {
        record_foreground_window();
        let windowless =
            matches!(event, TrayEvent::PauseRecording | TrayEvent::MuteRecording | TrayEvent::NextCamera);
        if let Some(token) = token {
            if !windowless {
                linux_set_activation_token(&token);
            }
            // The same keys may as well close a window.
            tokio::spawn(async move {
                tokio::time::sleep(if windowless { Duration::ZERO } else { A_WINDOW }).await;
                launch_feedback::done(token);
            });
        }
        self.handler.emit(event);
    }

    fn unused(&self, token: String) {
        launch_feedback::done(token);
    }

    fn take_over(&self, chosen: &[(&'static str, String)]) {
        let set = |hotkeys: &mut Hotkeys| {
            for (kind, keys) in chosen.iter().filter_map(|(id, keys)| Some((kind(id)?, keys))) {
                (kind.set)(hotkeys, keys.clone());
            }
        };
        let mut now = hotkeys();
        set(&mut now);
        update_hotkeys(now);
        let Some(host) = core_host::try_host() else { return };
        let saved = Settings::update(&host.data_dir, |settings| {
            let mut own = settings.hotkeys();
            set(&mut own);
            settings.set_hotkeys(own);
        });
        if let Err(error) = saved {
            tracing::warn!(%error, "can't save settings");
        }
        host.hub.changed(Changes::PREFS);
    }

    fn left_out(&self, some: bool) {
        note(if some { SOME_LEFT_OUT } else { ALL_IN_USE });
    }

    fn may_ask(&self) -> bool {
        MAY_ASK.load(Ordering::Acquire)
    }

    fn ask_again(&self) -> bool {
        ASK_AGAIN.swap(false, Ordering::AcqRel)
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn changed(&self) -> &Notify {
        &CHANGED
    }
}

/// Whether the desktops named (as in `XDG_CURRENT_DESKTOP`) are known to ask the
/// user, and to go on with a shortcut's first keys. Others just take them.
fn keeps_keys(desktops: &str) -> bool {
    desktops.split(':').any(|name| ["GNOME", "KDE"].iter().any(|one| name.eq_ignore_ascii_case(one)))
}

/// What GNOME has for G7 Link, from its settings.
fn gnome_has() -> Option<String> {
    let place = "org.gnome.settings-daemon.global-shortcuts.application:\
                 /org/gnome/settings-daemon/global-shortcuts/g7link/";
    let answer = std::process::Command::new("gsettings").args(["get", place, "shortcuts"]).output().ok()?;
    answer.status.success().then(|| String::from_utf8_lossy(&answer.stdout).into_owned())
}

/// Takes the shortcuts from the desktop, on a thread of their own. Where it has
/// none they're grabbed on X11, which works in the apps that still use it.
pub(super) fn spawn(stop: Arc<AtomicBool>, handler: Arc<SharedHandler>) {
    let keep = move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        let app = Running { stop, handler };
        let client = Client {
            app: &app,
            bus: None,
            file: core_host::host().data_dir.join("shortcuts.json"),
            keeps_keys: keeps_keys(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()),
            gnome_has,
        };
        if !runtime.block_on(client.run()) && !app.stopped() {
            tracing::info!("this desktop has no shortcuts for apps");
            note(NO_SHORTCUTS);
            run_x11_hotkey_loop(&app.stop, &app.handler);
        }
    };
    let _ = std::thread::Builder::new().name("tray-wayland-shortcuts".into()).spawn(keep);
}
