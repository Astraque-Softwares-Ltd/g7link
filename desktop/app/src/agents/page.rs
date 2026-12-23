// SPDX-License-Identifier: GPL-3.0-or-later
//! The page and the host around it: whether it's on screen, starting and
//! restarting the host, folders, and the host's own switches.

use std::sync::Arc;

use g7_agents::{
    api::{self, ErrorCode, Folder, SettingsSetParams, UiViewingParams},
    client::{Client, ClientError},
};

use super::*;
use crate::{core_host, i18n::tr};

/// The timeline model is on screen: `waker` queues [`take_ui`] on the GUI
/// thread (false when it's gone). It takes every row first.
pub(crate) fn attach_ui(waker: impl Fn() -> bool + Send + Sync + 'static) {
    let bridge = bridge();
    let render = bridge.render();
    *bridge.feed() = Feed { waker: Some(Arc::new(waker)), ..Feed::default() };
    bridge.send_ui(UiUpdate::Reset(render.shown.clone()), &render.shown);
}

/// What the timeline model applies now, in order.
pub(crate) fn take_ui() -> Vec<UiUpdate> {
    bridge().feed().take()
}

/// The page is on screen (or left): it starts the host if needed, and asks
/// the agents again. Leaving closes what it showed.
pub fn page_visible(visible: bool) {
    let refresh = {
        let mut s = lock();
        s.page_open = visible;
        visible.then(|| s.client.clone()).flatten()
    };
    wake();
    if !visible {
        close();
    }
    sync_viewing();
    if let Some(client) = refresh {
        core_host::spawn(async move {
            if let Ok(agents) = client.agents_list(true).await {
                lock().agents = agents;
                changed();
            }
        });
    }
    changed();
}

/// G7 Link's window became the active one, or stopped being it (another
/// window took focus, or it was hidden).
pub fn window_active(active: bool) {
    let changed = std::mem::replace(&mut lock().window_active, active) != active;
    if changed {
        sync_viewing();
    }
}

/// What the host should hear the page shows: the open thread or session
/// while the page is on screen in the active window, else nothing. The host
/// skips "needs you" and "finished" notifications for a thread on screen.
pub(super) fn wanted_viewing(s: &BridgeState) -> UiViewingParams {
    match &s.open {
        Some(open) if s.page_open && s.window_active => match open.kind {
            OpenKind::Thread => UiViewingParams { thread_id: Some(open.id.clone()), session_id: None },
            OpenKind::Session => UiViewingParams { thread_id: None, session_id: Some(open.id.clone()) },
            OpenKind::Preview => UiViewingParams::default(),
        },
        _ => UiViewingParams::default(),
    }
}

/// Tells the host what the page shows when that changed: one call at a time,
/// each reading what's wanted when it runs, so the last one sent is the latest.
pub(super) fn sync_viewing() {
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async {
        let bridge = bridge();
        let _one = bridge.viewing.lock().await;
        let (client, conn, wanted) = {
            let s = bridge.lock();
            let Some(client) = s.client.clone() else { return };
            let wanted = wanted_viewing(&s);
            if s.viewing_sent.as_ref().is_some_and(|(conn, sent)| *conn == s.conn && *sent == wanted) {
                return;
            }
            (client, s.conn, wanted)
        };
        if client.ui_viewing_with(wanted.clone()).await.is_ok() {
            let mut s = bridge.lock();
            if s.conn == conn {
                s.viewing_sent = Some((conn, wanted));
            }
        }
    });
}

/// The user asked to start the host.
pub fn start_host() {
    lock().user_started = true;
    wake();
}

/// The user agreed to restart an outdated host now: threads running on it stop.
pub fn restart_host() {
    if lock().outdated {
        bridge().restart.notify_one();
    }
}

/// Reads the agents, folders, threads and sessions again.
pub fn refresh() {
    let Some(client) = lock().client.clone() else {
        wake();
        return;
    };
    core_host::spawn(async move {
        let agents = client.agents_list(true).await;
        let folders = client.folders_list().await;
        let threads = client.threads_list(Some(LISTED_THREADS as u32), None).await;
        let sessions = client.sessions_list(Some(api::MAX_SESSIONS as u32)).await;
        let settings = following::read(&client).await;
        {
            let mut s = lock();
            if let Ok(agents) = agents {
                s.agents = agents;
            }
            if let Ok(folders) = folders {
                s.folders = folders;
            }
            if let Ok(threads) = threads {
                s.threads = threads.into_iter().map(|t| (t.id.clone(), t)).collect();
            }
            s.sessions_unsupported = matches!(&sessions, Err(e) if e.is_unknown_method());
            if let Ok(sessions) = sessions {
                s.sessions = sessions;
            }
            if let Some(settings) = settings {
                s.following = Some(settings.follow_sessions);
                if s.control {
                    s.keep_awake = Some(settings.keep_awake);
                }
                if s.limit_alarm.is_some() {
                    s.limit_alarm = Some(settings.limit_alarm);
                }
            }
        }
        changed();
    });
}

pub(super) fn busy(by: i32) {
    {
        let mut s = lock();
        s.busy = s.busy.saturating_add_signed(by);
    }
    changed();
}

pub(super) fn folder_error(e: &ClientError) -> String {
    match e.code() {
        Some(ErrorCode::BadRequest) => {
            tr!("Agents", "That folder can't be used. Pick a folder you can read, other than the whole disk.")
        }
        Some(ErrorCode::Limit) => tr!("Agents", "You can add up to %1 folders.", api::MAX_FOLDERS),
        Some(ErrorCode::NotFound) => tr!("Agents", "That folder is no longer in the list."),
        _ if e.is_unreachable() => tr!("Agents", "Couldn't reach the agent host"),
        _ => tr!("Agents", "Couldn't change the folders"),
    }
}

/// Adds a folder agents may work in (after the user confirmed it).
pub fn add_folder(path: String) {
    lock().user_started = true;
    core_host::spawn(async move {
        let _ = added_folder(path).await;
    });
}

/// Adds a folder; `None` (after saying why) when it couldn't.
pub(super) async fn added_folder(path: String) -> Option<Folder> {
    let Some(client) = connected_client().await else {
        crate::bridge::app::show_message(tr!("Agents", "Couldn't reach the agent host"));
        return None;
    };
    match client.folders_add(path, None).await {
        Ok(folder) => {
            let mut s = lock();
            if !s.folders.iter().any(|f| f.id == folder.id) {
                s.folders.push(folder.clone());
            }
            drop(s);
            changed();
            Some(folder)
        }
        Err(e) => {
            crate::bridge::app::show_message(folder_error(&e));
            None
        }
    }
}

/// Removes a folder from the list; threads in it keep running.
pub fn remove_folder(id: String) {
    core_host::spawn(async move {
        let Some(client) = connected_client().await else {
            crate::bridge::app::show_message(tr!("Agents", "Couldn't reach the agent host"));
            return;
        };
        match client.folders_remove(id.clone()).await {
            Ok(()) => {
                lock().folders.retain(|f| f.id != id);
                changed();
            }
            Err(e) => crate::bridge::app::show_message(folder_error(&e)),
        }
    });
}

/// Turns following sessions started outside G7 on or off.
pub fn set_following(on: bool) {
    core_host::spawn(async move {
        let Some(client) = connected_client().await else {
            crate::bridge::app::show_message(tr!("Agents", "Couldn't reach the agent host"));
            return;
        };
        match following::set(&client, on).await {
            Ok(on) => {
                lock().following = Some(on);
                changed();
                if let Ok(sessions) = client.sessions_list(Some(api::MAX_SESSIONS as u32)).await {
                    lock().sessions = sessions;
                    lists_changed();
                }
            }
            Err(e) if e.is_unknown_method() => crate::bridge::app::show_message(outdated_host()),
            Err(e) => {
                tracing::debug!(error = %e, "following sessions wasn't changed");
                crate::bridge::app::show_message(tr!("Agents", "Couldn't change that setting"));
            }
        }
    });
}

/// The host's "Follow sessions started outside G7" switch (reconcile item 5).
pub(super) mod following {
    use super::*;

    /// `None` from a host that doesn't have the settings.
    pub(in crate::agents) async fn read(client: &Client) -> Option<api::HostSettings> {
        client.settings_get().await.ok()
    }

    pub(super) async fn set(client: &Client, on: bool) -> Result<bool, ClientError> {
        client.sessions_set_following(on).await.map(|s| s.follow_sessions)
    }
}

// ---- Setup: a folder's MCP servers, keeping the PC awake ----

/// Turns a folder's "Use my MCP servers here" on or off (from each thread's next start).
pub fn set_folder_mcp(id: String, on: bool) {
    page_request(
        Request::Setting,
        move |client| async move { client.folders_set(id, on).await },
        |folder: Folder| {
            let mut s = lock();
            if let Some(f) = s.folders.iter_mut().find(|f| f.id == folder.id) {
                *f = folder;
            }
            drop(s);
            changed();
        },
    );
}

/// Keeps this PC from sleeping while an agent works, or stops.
pub fn set_keep_awake(on: bool) {
    page_request(
        Request::Setting,
        move |client| async move {
            client.settings_set(SettingsSetParams { keep_awake: Some(on), ..Default::default() }).await
        },
        |settings: api::HostSettings| {
            lock().keep_awake = Some(settings.keep_awake);
            changed();
        },
    );
}

/// Tells the user on this PC when an agent's usage limit resets, or stops.
/// Nothing resumes on its own: the notification only opens the thread.
pub fn set_limit_alarm(on: bool) {
    page_request(
        Request::Setting,
        move |client| async move {
            client.settings_set(SettingsSetParams { limit_alarm: Some(on), ..Default::default() }).await
        },
        |settings: api::HostSettings| {
            lock().limit_alarm = Some(settings.limit_alarm);
            changed();
        },
    );
}
