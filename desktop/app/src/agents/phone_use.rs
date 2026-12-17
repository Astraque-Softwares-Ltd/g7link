// SPDX-License-Identifier: GPL-3.0-or-later
//! An agent uses an app its user is building on their phone: the host's
//! `ui.phone` event, carried out in an app window that shows beside the
//! agent's chat, says whose it is and has Stop.
//!
//! The host asks the user first and gives the agent nothing but the app's
//! picture; the phone opens only apps its user is building and touches
//! nothing but the one it opened. This passes the one on to the other, and
//! keeps the agent waiting while the user has the app.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use g7_agents::{
    api::{
        ErrorCode, PhoneAction, PhoneElement, PhoneTarget, PhoneUseError, PhoneUseEvent, UiPhoneDoneParams,
    },
    client::Client,
};
use g7link_core::{
    AppAct, AppActError, AppElement, DeviceId, DeviceKind, Error, LinkState, MirrorAct, MirrorActed,
};

use super::{lock, photo};
use crate::{
    core_host,
    mirror::{self, AgentUse, Phase, Window},
};

/// An app's window is waited for this long.
const OPEN_WAIT: Duration = Duration::from_secs(18);

/// What a thread's agent has here.
#[derive(Debug, Default)]
struct Use {
    /// The app's window.
    window: Option<Window>,
    /// How often it was closed: what was asked for before that opens nothing.
    closed: u64,
}

impl Use {
    fn close(&mut self) -> Option<Window> {
        self.closed += 1;
        self.window.take()
    }

    /// `window` is its app's now, unless it was closed since `closed`. The
    /// window before it, which makes room.
    fn replace(&mut self, window: Window, closed: u64) -> Result<Option<Window>, ()> {
        if self.closed == closed { Ok(self.window.replace(window)) } else { Err(()) }
    }
}

/// By thread.
static USES: Mutex<Option<HashMap<String, Use>>> = Mutex::new(None);

fn uses<T>(f: impl FnOnce(&mut HashMap<String, Use>) -> T) -> T {
    f(USES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

fn window_of(thread: &str) -> Option<Window> {
    uses(|u| u.get(thread).and_then(|u| u.window))
}

/// Whether the user has the app in `window`.
fn is_yours(window: &Window) -> bool {
    mirror::taken_over(window).is_some_and(|(yours, _)| yours)
}

// ---- Rules (pure) ----

/// The phone's word for why nothing happened, as the host knows it.
fn refusal(error: AppActError) -> PhoneUseError {
    match error {
        AppActError::NotElevated => PhoneUseError::NotElevated,
        AppActError::Locked => PhoneUseError::Locked,
        AppActError::NoApp => PhoneUseError::NoApp,
        AppActError::OtherApp => PhoneUseError::OtherApp,
        AppActError::Closed => PhoneUseError::Closed,
        AppActError::Failed => PhoneUseError::Failed,
    }
}

fn failure(error: &Error) -> PhoneUseError {
    match error {
        Error::Offline | Error::NotPaired => PhoneUseError::NoPhone,
        Error::Unsupported => PhoneUseError::Update,
        Error::Denied => PhoneUseError::Off,
        _ => PhoneUseError::Failed,
    }
}

/// Of several phones' reasons, the one that says most about what to do.
fn worth(error: PhoneUseError) -> u8 {
    match error {
        PhoneUseError::NoApp => 6,
        PhoneUseError::Locked => 5,
        PhoneUseError::NotElevated => 4,
        PhoneUseError::Off => 3,
        PhoneUseError::Update => 2,
        PhoneUseError::NoPhone => 0,
        _ => 1,
    }
}

/// What the phone does for `action`; `None` for what isn't done in a window.
fn act(action: &PhoneAction) -> Option<AppAct> {
    // Fractions the host worked out: 32 bits place a tap well within a pixel.
    let place = |v: f64| v as f32;
    Some(match action {
        PhoneAction::Look => AppAct::Look,
        PhoneAction::Tap { x, y, long } => AppAct::Tap { x: place(*x), y: place(*y), long: *long },
        PhoneAction::Type { text } => AppAct::Type { text: text.clone() },
        PhoneAction::Scroll { x, y, dx, dy } => {
            AppAct::Scroll { x: place(*x), y: place(*y), dx: place(*dx), dy: place(*dy) }
        }
        PhoneAction::Back => AppAct::Back,
        PhoneAction::Find { .. }
        | PhoneAction::Open { .. }
        | PhoneAction::Log { .. }
        | PhoneAction::Close => return None,
    })
}

fn element(e: AppElement) -> PhoneElement {
    PhoneElement {
        role: e.role,
        text: e.text,
        state: e.state,
        x: e.x.into(),
        y: e.y.into(),
        w: e.w.into(),
        h: e.h.into(),
    }
}

// ---- From the host ----

/// The host's `ui.phone`.
pub(crate) fn request(event: PhoneUseEvent) {
    // At once, so nothing that's still opening stays; only the user keeps it.
    if event.action == PhoneAction::Close && !window_of(&event.thread_id).is_some_and(|w| is_yours(&w)) {
        close(&event.thread_id);
    }
    let Some(client) = lock().client.clone() else { return };
    let closed = uses(|u| u.entry(event.thread_id.clone()).or_default().closed);
    core_host::spawn(async move {
        let request = event.request.clone();
        let done = match run(&client, event, closed).await {
            Ok(done) => UiPhoneDoneParams { request, ..done },
            Err(error) => UiPhoneDoneParams { request, error: Some(error), ..Default::default() },
        };
        if let Err(e) = client.ui_phone_done(done).await {
            tracing::debug!(error = %e, "an agent's phone action wasn't answered");
        }
    });
}

/// `closed` is the thread's [`Use::closed`] when the host asked.
async fn run(client: &Client, event: PhoneUseEvent, closed: u64) -> Result<UiPhoneDoneParams, PhoneUseError> {
    let theirs = window_of(&event.thread_id).filter(is_yours);
    let window = match &event.action {
        PhoneAction::Find { app } => return find(app).await,
        PhoneAction::Close => {
            // Once they're done with it. When the host doesn't wait for this,
            // the agent is gone or was stopped, and it closes now.
            if let Some(window) = theirs
                && wait_for_user(client, &event.request, &window).await != Err(PhoneUseError::Closed)
                && window_of(&event.thread_id) == Some(window)
            {
                close(&event.thread_id);
            }
            return Err(PhoneUseError::Closed);
        }
        PhoneAction::Log { device_id, package } => {
            // Nothing is read while the user has the app.
            if let Some(window) = theirs {
                wait_for_user(client, &event.request, &window).await?;
            }
            let device: DeviceId = device_id.parse().map_err(|_| PhoneUseError::Failed)?;
            let acted =
                ask(device, MirrorAct { session: 0, act: AppAct::Log { app: package.clone() } }).await?;
            return match acted {
                MirrorActed { log: Some(log), .. } => {
                    Ok(UiPhoneDoneParams { log: Some(log), ..Default::default() })
                }
                MirrorActed { error: Some(error), .. } => Err(refusal(error)),
                _ => Err(PhoneUseError::Failed),
            };
        }
        PhoneAction::Open { device_id, package, name } => {
            let device: DeviceId = device_id.parse().map_err(|_| PhoneUseError::Failed)?;
            match theirs {
                // It is open, and the user has it: the agent goes on from how they leave it.
                Some(window) if window.device == device && mirror::is_app(&window, package) => window,
                other => {
                    if let Some(window) = other {
                        wait_for_user(client, &event.request, &window).await?;
                    }
                    show(&event, closed, device, package.clone(), name.clone()).await?
                }
            }
        }
        _ => window_of(&event.thread_id).ok_or(PhoneUseError::Closed)?,
    };
    let (acted, given_back) = act_in(client, &event, window).await?;
    let picture = acted.picture.ok_or(PhoneUseError::Failed)?;
    let ext = if picture.starts_with(b"\x89PNG") { "png" } else { "jpg" };
    let file = photo::write(picture, ext).await.map_err(|_| PhoneUseError::Failed)?;
    let added = photo::add(client, file.path().to_string_lossy().into_owned()).await;
    // The file goes now that the host has read it (or refused it).
    drop(file);
    let image = added.map_err(|_| PhoneUseError::Failed)?;
    let elements = acted.elements.into_iter().map(element).collect();
    Ok(UiPhoneDoneParams { image: Some(image.id), elements, given_back, ..Default::default() })
}

/// Does it in `window`, once the user doesn't have the app; and whether they
/// had it. Then the agent gets how they left it, not what it asked for: its
/// tap was meant for another picture.
async fn act_in(
    client: &Client,
    event: &PhoneUseEvent,
    window: Window,
) -> Result<(MirrorActed, bool), PhoneUseError> {
    let mut given_back = false;
    loop {
        let (_, taken) = mirror::taken_over(&window).ok_or(PhoneUseError::Closed)?;
        given_back |= wait_for_user(client, &event.request, &window).await?;
        let act = act(&event.action).filter(|_| !given_back).unwrap_or(AppAct::Look);
        let acted = ask(window.device, MirrorAct { session: window.session, act }).await;
        match mirror::taken_over(&window) {
            Some(now) if now == (false, taken) => return Ok((acted?, given_back)),
            // Taken over meanwhile: what came back may show what the user did,
            // and the action is done already.
            Some(_) => given_back = true,
            None => return Err(acted.err().unwrap_or(PhoneUseError::Closed)),
        }
    }
}

/// Waits while the user has the app, and has the host wait too. Whether it
/// had to; an error once the app closed.
async fn wait_for_user(client: &Client, request: &str, window: &Window) -> Result<bool, PhoneUseError> {
    let users = || mirror::taken_over(window).map(|(yours, _)| yours).ok_or(PhoneUseError::Closed);
    if !users()? {
        return Ok(false);
    }
    client.ui_phone_hold(request.to_owned()).await.map_err(|_| PhoneUseError::Failed)?;
    while users()? {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(true)
}

async fn ask(device: DeviceId, act: MirrorAct) -> Result<MirrorActed, PhoneUseError> {
    let node = core_host::node().ok_or(PhoneUseError::Failed)?;
    let acted = node.mirror_act(device, act).await.map_err(|e| failure(&e))?;
    match acted.error {
        Some(error) if error != AppActError::NoApp => Err(refusal(error)),
        _ => Ok(acted),
    }
}

/// Which connected phone has the app, and its name there.
async fn find(app: &str) -> Result<UiPhoneDoneParams, PhoneUseError> {
    let phones: Vec<(DeviceId, String)> = core_host::host().hub.read(|s| {
        s.devices
            .iter()
            .filter(|d| d.info.kind == DeviceKind::Phone && matches!(d.link, LinkState::Online { .. }))
            .map(|d| (d.id, s.name_of(&d.id).unwrap_or_else(|| d.info.name.clone())))
            .collect()
    });
    let (mut why, mut apps) = (PhoneUseError::NoPhone, Vec::new());
    for (device, device_name) in phones {
        let error =
            match ask(device, MirrorAct { session: 0, act: AppAct::Find { app: app.to_owned() } }).await {
                Ok(MirrorActed { app: Some(found), error: None, .. }) => {
                    let target = PhoneTarget {
                        device_id: device.to_string(),
                        device_name,
                        package: found.pkg,
                        name: found.label,
                    };
                    return Ok(UiPhoneDoneParams { target: Some(target), ..Default::default() });
                }
                Ok(acted) => {
                    apps.extend(acted.apps);
                    PhoneUseError::NoApp
                }
                Err(error) => error,
            };
        if worth(error) > worth(why) {
            why = error;
        }
    }
    Ok(UiPhoneDoneParams { error: Some(why), apps, ..Default::default() })
}

/// Opens the app's window and waits until it shows.
async fn show(
    event: &PhoneUseEvent,
    closed: u64,
    device: DeviceId,
    pkg: String,
    label: String,
) -> Result<Window, PhoneUseError> {
    let by = AgentUse::new(event.agent.display_name(), &event.thread_id);
    let window = mirror::start_app_for_agent(device, pkg, label, by);
    match uses(|u| u.entry(event.thread_id.clone()).or_default().replace(window, closed)) {
        Ok(before) => {
            if let Some(before) = before {
                mirror::stop(before);
            }
        }
        // Closed or stopped before it opened.
        Err(()) => {
            mirror::stop(window);
            return Err(PhoneUseError::Closed);
        }
    }
    let until = Instant::now() + OPEN_WAIT;
    loop {
        match mirror::phase(&window) {
            Some(Phase::Showing) => return Ok(window),
            Some(Phase::Asking) if Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            // Its window says why; the agent hears that it didn't open.
            Some(_) => return Err(PhoneUseError::Failed),
            None => return Err(PhoneUseError::Closed),
        }
    }
}

/// The thread is done with the app: its window goes.
fn close(thread: &str) {
    if let Some(window) = uses(|u| u.entry(thread.to_owned()).or_default().close()) {
        mirror::stop(window);
    }
}

/// The host went away, and its agents with it.
pub(crate) fn disconnected() {
    let windows: Vec<Window> = uses(|u| u.values_mut().filter_map(Use::close).collect());
    for window in windows {
        mirror::stop(window);
    }
}

// ---- From the user ----

/// The user closed `window` or pressed its Stop: an agent using it stops,
/// and must ask again.
pub(crate) fn closed(window: Window) {
    let thread = uses(|u| {
        let (thread, used) = u.iter_mut().find(|(_, u)| u.window == Some(window))?;
        used.close();
        Some(thread.clone())
    });
    let (Some(thread), Some(client)) = (thread, lock().client.clone()) else { return };
    core_host::spawn(async move {
        if let Err(e) = client.ui_phone_stop(thread).await
            && e.code() != Some(ErrorCode::NotFound)
        {
            tracing::warn!(error = %e, "the agent wasn't told to stop using the phone");
        }
    });
}

/// The user no longer lets agents use apps on `device`: the ones open close.
pub(crate) fn switched_off(device: DeviceId) {
    let windows: Vec<Window> =
        uses(|u| u.values().filter_map(|u| u.window).filter(|w| w.device == device).collect());
    for window in windows {
        mirror::stop(window);
        closed(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_actions_are_the_phones() {
        assert_eq!(
            act(&PhoneAction::Tap { x: 0.5, y: 0.25, long: true }),
            Some(AppAct::Tap { x: 0.5, y: 0.25, long: true })
        );
        assert_eq!(act(&PhoneAction::Back), Some(AppAct::Back));
        assert_eq!(act(&PhoneAction::Close), None);
        assert_eq!(act(&PhoneAction::Find { app: "a".into() }), None);
    }

    #[test]
    fn what_was_closed_meanwhile_doesnt_open() {
        let device = DeviceId([1; 32]);
        let window = |session| Window { device, session };
        let mut used = Use::default();
        let asked = used.closed;
        assert_eq!(used.replace(window(1), asked), Ok(None));
        assert_eq!(used.replace(window(2), asked), Ok(Some(window(1))), "one app at a time");
        assert_eq!(used.close(), Some(window(2)));
        assert_eq!(used.replace(window(3), asked), Err(()));
        assert_eq!(used.window, None);
        assert_eq!(used.replace(window(3), used.closed), Ok(None));
    }

    #[test]
    fn the_reason_that_helps_most_is_told() {
        assert_eq!(failure(&Error::Offline), PhoneUseError::NoPhone);
        assert_eq!(failure(&Error::Unsupported), PhoneUseError::Update);
        assert_eq!(failure(&Error::Denied), PhoneUseError::Off);
        assert!(worth(PhoneUseError::Off) > worth(PhoneUseError::Failed));
        assert!(worth(PhoneUseError::NoApp) > worth(PhoneUseError::Locked));
        assert!(worth(PhoneUseError::NotElevated) > worth(PhoneUseError::Failed));
        assert!(worth(PhoneUseError::Failed) > worth(PhoneUseError::NoPhone));
    }
}
