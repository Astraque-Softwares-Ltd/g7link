// SPDX-License-Identifier: GPL-3.0-or-later
//! The Home cards' summary of each phone, and the sidebar's counts.

use std::sync::Mutex;

use cxx_qt_lib::QString;
use g7link_core::{DeviceId, FeatureState, LinkState};

use super::{any_thread::controller, qobject, shelf::is_shelf_open};
use crate::core_host;

impl qobject::AppController {
    pub fn watch_home_summary(&self, device: &QString) {
        watch_home(super::super::parse_device(device));
    }

    pub fn home_summary(&self, device: &QString) -> QString {
        let Some(id) = super::super::parse_device(device) else { return QString::default() };
        QString::from(&home_summary_json(id))
    }
}

// ---- Event-driven Home card summary (never polled) ----

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct HomeDeviceSummary {
    /// What the sidebar's Messages and Calls counts are made from.
    inbox: crate::badges::Inbox,
    sms_loaded: bool,
    sms_busy: bool,
    /// Conversations with something unread since Messages was last looked at.
    unread_messages: u32,
    unread_sender: String,
    calls_loaded: bool,
    calls_busy: bool,
    /// Missed calls since Calls was last looked at.
    missed_calls: u32,
    missed_caller: String,
    pub(super) photo_loaded: bool,
    photo_busy: bool,
    pub(super) photo_id: String,
    pub(super) photo_name: String,
    pub(super) photo_date: i64,
    pub(super) photo_thumb: String,
    photo_is_video: bool,
    pub(super) photo_is_screenshot: bool,
}

#[derive(Debug, Default)]
pub(super) struct HomeSummaryStore {
    watched: Option<DeviceId>,
    /// The page on screen, when it has a count in the sidebar.
    page: Option<crate::badges::Page>,
    /// The main window is showing.
    interactive: bool,
    pub(super) devices: std::collections::HashMap<DeviceId, HomeDeviceSummary>,
}

impl HomeSummaryStore {
    /// The phone and counted page someone is looking at.
    fn viewing(&self) -> Option<(DeviceId, crate::badges::Page)> {
        if !self.interactive {
            return None;
        }
        Some((self.watched?, self.page?))
    }
}

static HOME_SUMMARY: Mutex<Option<HomeSummaryStore>> = Mutex::new(None);

pub(super) fn home_store<T>(f: impl FnOnce(&mut HomeSummaryStore) -> T) -> T {
    f(HOME_SUMMARY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

fn bump_home_summary() {
    if let Some(qt) = controller() {
        let _ = qt.queue(|mut object| {
            let rev = object.home_summary_revision.wrapping_add(1);
            object.as_mut().set_home_summary_revision(rev);
            if object.shelf_open {
                object.prepare_shelf();
            }
        });
    }
}

pub(super) fn release_home_summary() {
    home_store(|s| {
        s.watched = None;
        s.devices.clear();
    });
}

fn home_summary_json(device: DeviceId) -> String {
    home_store(|s| {
        let Some(d) = s.devices.get(&device) else { return String::new() };
        serde_json::json!({
            "smsReady": d.sms_loaded,
            "unreadMessages": d.unread_messages,
            "unreadSender": d.unread_sender,
            "callsReady": d.calls_loaded,
            "missedCalls": d.missed_calls,
            "missedCaller": d.missed_caller,
            "photoReady": d.photo_loaded,
            "photoId": d.photo_id,
            "photoName": d.photo_name,
            "photoDate": d.photo_date,
            "photoThumb": d.photo_thumb,
            "photoIsVideo": d.photo_is_video,
            "photoIsScreenshot": d.photo_is_screenshot,
        })
        .to_string()
    })
}

fn watch_home(device: Option<DeviceId>) {
    crate::command_palette::set_preferred_device(device);
    change_view(|s| s.watched = device);
    if let Some(id) = device {
        refresh_home_if_needed(id, false, false, false);
        refresh_home_chats(id);
    }
}

/// Changes what's on screen; a counted page that was or is now looked at
/// is seen up to now.
fn change_view(f: impl FnOnce(&mut HomeSummaryStore)) {
    let (before, after) = home_store(|s| {
        let before = s.viewing();
        f(s);
        (before, s.viewing())
    });
    if before != after {
        for (device, page) in [before, after].into_iter().flatten() {
            settle_badges(device, Some(page));
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Recounts `device`'s sidebar counts; `opened` is a page just opened or left.
fn settle_badges(device: DeviceId, opened: Option<crate::badges::Page>) {
    use crate::badges::Page;
    let now = now_ms();
    let key = device.to_string();
    let (changed, save) = home_store(|s| {
        let showing = s.viewing().filter(|(d, _)| *d == device).map(|(_, page)| page);
        let d = s.devices.entry(device).or_default();
        let (seen, save) = crate::settings::update_pages_seen(|map| {
            let (seen, new) = crate::badges::entry(map, &key, now);
            let moved = crate::badges::settle(seen, &d.inbox, now, opened, showing);
            (*seen, new || moved)
        });
        let (unread, sender) = d.inbox.count(Page::Messages, &seen);
        let (missed, caller) = d.inbox.count(Page::Calls, &seen);
        let changed = (d.unread_messages, &d.unread_sender, d.missed_calls, &d.missed_caller)
            != (unread, &sender, missed, &caller);
        d.unread_messages = unread;
        d.unread_sender = sender;
        d.missed_calls = missed;
        d.missed_caller = caller;
        (changed, save)
    });
    if save {
        save_pages_seen();
    }
    if changed {
        bump_home_summary();
    }
}

/// Writes [`crate::settings::pages_seen`] off the calling thread: as they are
/// once it's their turn, so the latest is last.
fn save_pages_seen() {
    let spawned = std::thread::Builder::new().name("save-pages-seen".into()).spawn(|| {
        let dir = &core_host::host().data_dir;
        let saved = crate::settings::Settings::update(dir, |s| s.pages_seen = crate::settings::pages_seen());
        if let Err(e) = saved {
            tracing::warn!(error = %e, "can't save when Messages and Calls were looked at");
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "can't save when Messages and Calls were looked at");
    }
}

/// The current page changed (`AppController.currentPage`).
pub(super) fn note_page(name: &str) {
    let page = crate::badges::Page::named(name);
    change_view(|s| s.page = page);
}

/// The main window was shown or hidden.
pub(super) fn note_interactive(on: bool) {
    change_view(|s| s.interactive = on);
}

pub(crate) fn update_home_sms(device: DeviceId, threads: &[g7link_core::SmsThread]) {
    let texts = threads
        .iter()
        .filter(|t| t.unread > 0)
        .map(|t| crate::badges::Arrival { date: t.date, from: crate::messages::title_of(t) })
        .collect();
    let loaded = home_store(|s| {
        let entry = s.devices.entry(device).or_default();
        let loaded = !entry.sms_loaded;
        entry.sms_loaded = true;
        entry.sms_busy = false;
        entry.inbox.texts = texts;
        loaded
    });
    settle_badges(device, None);
    if loaded {
        bump_home_summary();
    }
}

/// Chat-app conversations (kept on this PC), for the Messages count.
pub(crate) fn update_home_chats(device: DeviceId, chats: &[g7link_core::ChatThreadRecord]) {
    let chats = chats
        .iter()
        .filter(|c| c.unread > 0)
        .map(|c| crate::badges::Arrival { date: c.updated_ms, from: c.title.clone() })
        .collect();
    home_store(|s| s.devices.entry(device).or_default().inbox.chats = chats);
    settle_badges(device, None);
}

/// Reads the chat-app conversations again, off the calling thread.
fn refresh_home_chats(device: DeviceId) {
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let chats = node.chat_threads(device);
        update_home_chats(device, &chats);
    });
}

pub(crate) fn update_home_calls(device: DeviceId, entries: &[g7link_core::CallLogEntry]) {
    let missed = entries
        .iter()
        .filter(|e| e.direction == "missed")
        .map(|e| crate::badges::Arrival {
            date: e.date,
            from: e.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| e.number.clone()),
        })
        .collect();
    let loaded = home_store(|s| {
        let entry = s.devices.entry(device).or_default();
        let loaded = !entry.calls_loaded;
        entry.calls_loaded = true;
        entry.calls_busy = false;
        entry.inbox.missed = missed;
        loaded
    });
    settle_badges(device, None);
    if loaded {
        bump_home_summary();
    }
}

pub(crate) fn on_home_event(event: &g7link_core::NodeEvent) {
    use g7link_core::NodeEvent;
    let watched = home_store(|s| s.watched);
    let shelf_active = is_shelf_open();
    match event {
        NodeEvent::LinkChanged { device, link: LinkState::Online { .. } } if watched == Some(*device) => {
            refresh_home_if_needed(*device, true, true, true);
        }
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } => {
            home_store(|s| {
                if let Some(d) = s.devices.get_mut(device) {
                    d.sms_busy = false;
                    d.calls_busy = false;
                    d.photo_busy = false;
                }
            });
        }
        NodeEvent::Capabilities(matrix) if watched == Some(matrix.device) => {
            refresh_home_if_needed(matrix.device, false, false, false);
        }
        NodeEvent::SmsChanged { device, .. } if watched == Some(*device) => {
            refresh_home_if_needed(*device, true, false, false);
        }
        NodeEvent::CallLogChanged { device } if watched == Some(*device) => {
            refresh_home_if_needed(*device, false, true, false);
        }
        NodeEvent::NotificationPosted { device, notification }
            if watched == Some(*device) && notification.conversation.is_some() =>
        {
            refresh_home_chats(*device);
        }
        NodeEvent::NotificationRemoved { device, .. } | NodeEvent::NotificationsReset { device, .. }
            if watched == Some(*device) =>
        {
            refresh_home_chats(*device);
        }
        NodeEvent::Call { device, call } if watched == Some(*device) && call.state == "ended" => {
            let dev = *device;
            core_host::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(650)).await;
                refresh_home_if_needed(dev, false, true, false);
            });
        }
        NodeEvent::PhotoAdded { device, photo } if watched == Some(*device) || shelf_active => {
            let thumb_url = crate::photos::write_thumb(*device, &photo.id, &photo.thumb)
                .or_else(|| {
                    let p = crate::photos::thumb_path(*device, &photo.id);
                    p.exists().then_some(p)
                })
                .map(|p| crate::icons::file_url(&p))
                .unwrap_or_default();
            home_store(|s| {
                let entry = s.devices.entry(*device).or_default();
                entry.photo_loaded = true;
                entry.photo_busy = false;
                entry.photo_id.clone_from(&photo.id);
                entry.photo_name.clone_from(&photo.name);
                entry.photo_date = photo.taken;
                entry.photo_thumb = thumb_url;
                entry.photo_is_video = photo.id.starts_with("video:");
                entry.photo_is_screenshot = photo.screenshot;
            });
            bump_home_summary();
        }
        NodeEvent::PhotosChanged { device } if watched == Some(*device) || shelf_active => {
            if watched == Some(*device) {
                refresh_home_if_needed(*device, false, false, true);
            } else {
                refresh_shelf_photo_if_needed(*device, true);
            }
        }
        NodeEvent::DeviceRemoved(device) => {
            home_store(|s| {
                s.devices.remove(device);
                if s.watched == Some(*device) {
                    s.watched = None;
                }
            });
            if crate::settings::update_pages_seen(|seen| seen.remove(&device.to_string()).is_some()) {
                save_pages_seen();
            }
        }
        _ => {}
    }
}

pub(super) fn refresh_shelf_photo_if_needed(device: DeviceId, force_photo: bool) {
    let (online, photos_avail) = core_host::host().hub.read(|s| {
        let online = s.devices.iter().any(|d| d.id == device && matches!(d.link, LinkState::Online { .. }));
        let avail = s.matrices.get(&device).and_then(|m| m.state("files.recent_photos"))
            == Some(FeatureState::Available);
        (online, avail)
    });
    if !online || !photos_avail {
        return;
    }
    let do_photo = home_store(|s| {
        let d = s.devices.entry(device).or_default();
        let should = !d.photo_busy && (force_photo || !d.photo_loaded);
        if should {
            d.photo_busy = true;
        }
        should
    });
    if do_photo {
        spawn_home_photo_fetch(device);
    }
}

fn spawn_home_photo_fetch(device: DeviceId) {
    let Some(node) = core_host::node() else {
        home_store(|s| {
            if let Some(d) = s.devices.get_mut(&device) {
                d.photo_busy = false;
            }
        });
        return;
    };
    core_host::spawn(async move {
        let Ok(items) = node.photo_list(device, None, None, 1).await else {
            home_store(|s| {
                if let Some(d) = s.devices.get_mut(&device) {
                    d.photo_busy = false;
                }
            });
            return;
        };
        let Some(item) = items.into_iter().next() else {
            home_store(|s| {
                let d = s.devices.entry(device).or_default();
                d.photo_loaded = true;
                d.photo_busy = false;
                d.photo_id.clear();
                d.photo_name.clear();
                d.photo_date = 0;
                d.photo_thumb.clear();
            });
            bump_home_summary();
            return;
        };
        let mut disk_path = crate::photos::thumb_path(device, &item.id);
        if !disk_path.exists()
            && let Ok(thumbs) = node.photo_thumbs(device, vec![item.id.clone()]).await
            && let Some(first) = thumbs.into_iter().next()
            && let Some(saved) = crate::photos::write_thumb(device, &first.id, &first.data)
        {
            disk_path = saved;
        }
        let thumb_url = if disk_path.exists() { crate::icons::file_url(&disk_path) } else { String::new() };
        let lower_name = item.name.to_ascii_lowercase();
        let is_screenshot = lower_name.contains("screenshot")
            || item.album.as_deref().is_some_and(|a| a.to_ascii_lowercase().contains("screenshot"));
        let is_video = item.duration.is_some() || item.id.starts_with("video:");
        home_store(|s| {
            let d = s.devices.entry(device).or_default();
            d.photo_loaded = true;
            d.photo_busy = false;
            d.photo_id = item.id;
            d.photo_name = item.name;
            d.photo_date = item.date;
            d.photo_thumb = thumb_url;
            d.photo_is_video = is_video;
            d.photo_is_screenshot = is_screenshot;
        });
        bump_home_summary();
    });
}

fn refresh_home_if_needed(device: DeviceId, force_sms: bool, force_calls: bool, force_photo: bool) {
    let (online, sms_avail, calls_avail, photos_avail) = core_host::host().hub.read(|s| {
        let online = s.devices.iter().any(|d| d.id == device && matches!(d.link, LinkState::Online { .. }));
        let m = s.matrices.get(&device);
        let avail = |f: &str| m.and_then(|m| m.state(f)) == Some(FeatureState::Available);
        (online, avail("messages.sms"), avail("calls.log"), avail("files.recent_photos"))
    });
    let Some(node) = core_host::node().filter(|_| online) else { return };
    let (do_sms, do_calls, do_photo) = home_store(|s| {
        if s.watched != Some(device) {
            return (false, false, false);
        }
        let d = s.devices.entry(device).or_default();
        let do_sms = sms_avail && !d.sms_busy && (force_sms || !d.sms_loaded);
        let do_calls = calls_avail && !d.calls_busy && (force_calls || !d.calls_loaded);
        let do_photo = photos_avail && !d.photo_busy && (force_photo || !d.photo_loaded);
        if do_sms {
            d.sms_busy = true;
        }
        if do_calls {
            d.calls_busy = true;
        }
        if do_photo {
            d.photo_busy = true;
        }
        (do_sms, do_calls, do_photo)
    });
    if do_sms {
        let node = node.clone();
        core_host::spawn(async move {
            match node.sms_threads(device, 40).await {
                Ok(threads) => update_home_sms(device, &threads),
                Err(_) => home_store(|s| {
                    if let Some(d) = s.devices.get_mut(&device) {
                        d.sms_busy = false;
                    }
                }),
            }
        });
    }
    if do_calls {
        let node = node.clone();
        core_host::spawn(async move {
            match node.call_log(device, None, 25).await {
                Ok(entries) => update_home_calls(device, &entries),
                Err(_) => home_store(|s| {
                    if let Some(d) = s.devices.get_mut(&device) {
                        d.calls_busy = false;
                    }
                }),
            }
        });
    }
    if do_photo {
        spawn_home_photo_fetch(device);
    }
}
