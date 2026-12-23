// SPDX-License-Identifier: GPL-3.0-or-later
//! The Calls page's call log and contacts: loading them from the phone, and the
//! JSON the page shows.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use g7link_core::{CallLogEntry, CallSims, Contact, DeviceId};
use serde_json::{Value, json};

use super::{
    dial::{chosen_sim, load_sims, sim_from},
    pc_audio::refresh_hfp_cache_async,
};
use crate::{
    core_host,
    messages::{Status, digits},
    state::Changes,
};

/// Call log entries read at a time, and contacts per page.
const LOG_PAGE: u32 = 50;
const CONTACTS_PAGE: u32 = 200;
/// Up to 5,000 contacts: plenty of people have more than a few hundred.
const MAX_CONTACT_PAGES: u32 = 25;

// ---- Calls page: call log, contacts and dialing ----

#[derive(Debug, Default)]
pub(super) struct PageState {
    pub(super) device: Option<DeviceId>,
    pub(super) log_status: Status,
    pub(super) log: Vec<CallLogEntry>,
    pub(super) more_log: bool,
    pub(super) loading_older: bool,
    pub(super) contacts_status: Status,
    pub(super) contacts: Vec<Contact>,
    pub(super) dialing: bool,
    /// The phone's SIMs, to pick which one calls (#112).
    pub(super) sims: CallSims,
    /// Caller photos saved, by call log entry ID.
    pub(super) log_photos: HashMap<String, PathBuf>,
    /// Contact photos saved, by contact ID.
    pub(super) contact_photos: HashMap<String, PathBuf>,
    /// Bumped when the phone changes, so late answers are dropped.
    pub(super) generation: u64,
    /// The page's call log as JSON (it shows the contacts' names and photos too).
    pub(super) log_cache: CachedJson,
    /// The page's contacts as JSON.
    pub(super) contacts_cache: CachedJson,
}

impl PageState {
    /// The call log or its photos changed.
    pub(super) fn log_changed(&mut self) {
        self.log_cache.changed();
    }

    /// The contacts or their photos changed: the call log shows them too.
    pub(super) fn contacts_changed(&mut self) {
        self.contacts_cache.changed();
        self.log_cache.changed();
    }

    fn log_json(&mut self) -> (u64, Arc<str>) {
        let Self { log, log_photos, contacts, contact_photos, log_cache, .. } = self;
        log_cache.get(|| call_log_json(log, log_photos, contacts, contact_photos))
    }

    fn contacts_json(&mut self) -> (u64, Arc<str>) {
        let Self { contacts, contact_photos, contacts_cache, .. } = self;
        contacts_cache.get(|| contacts_to_json(contacts, contact_photos))
    }
}

/// Generations of the Calls page's JSON, never reused in a run.
static JSON_GENERATION: AtomicU64 = AtomicU64::new(0);

/// JSON made from the Calls page's data, made again only after the data
/// changed: a call ringing or being answered mustn't serialise thousands of
/// contacts again.
#[derive(Debug, Default)]
pub(super) struct CachedJson {
    /// Changes only when the JSON does.
    generation: u64,
    json: Arc<str>,
    /// `json` was made from the data as it is.
    current: bool,
}

impl CachedJson {
    fn changed(&mut self) {
        self.current = false;
    }

    fn get(&mut self, make: impl FnOnce() -> String) -> (u64, Arc<str>) {
        if !self.current {
            let json = make();
            if self.generation == 0 || *self.json != *json {
                self.generation = JSON_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
                self.json = Arc::from(json);
            }
            self.current = true;
        }
        (self.generation, self.json.clone())
    }
}

static PAGE: Mutex<Option<PageState>> = Mutex::new(None);

pub(super) fn page_state<T>(f: impl FnOnce(&mut PageState) -> T) -> T {
    f(PAGE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

pub(super) fn page_changed() {
    core_host::host().hub.changed(Changes::CALLS);
}

/// Clears an unpaired phone's call log and contacts. The saved photos don't say
/// which phone they came from, so all of them go and another open phone fetches
/// its own again.
pub(super) fn forget_page_data(device: DeviceId) {
    if let Ok(entries) = std::fs::read_dir(crate::notifications::images_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("call-") || name.starts_with("contact-") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let open = page_state(|s| s.device);
    if open == Some(device) {
        page_state(|s| *s = PageState { generation: s.generation.wrapping_add(1), ..PageState::default() });
        page_changed();
    } else if open.is_some() {
        reload();
    }
}

/// Drops in-memory call logs and contacts while the window is closed to the
/// tray; active calls (`IN_PROGRESS`) are kept for notifications.
pub fn release_idle_resources() {
    let mut released = false;
    page_state(|s| {
        if !s.dialing && (s.device.is_some() || !s.log.is_empty() || !s.contacts.is_empty()) {
            let generation = s.generation.wrapping_add(1);
            *s = PageState { generation, ..PageState::default() };
            released = true;
        }
    });
    if released {
        page_changed();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub device: Option<DeviceId>,
    pub log_status: Status,
    /// The call log as JSON.
    pub call_log: Arc<str>,
    /// Changes only when `call_log` does.
    pub log_generation: u64,
    pub more_log: bool,
    pub loading_older: bool,
    pub contacts_status: Status,
    /// The contacts as JSON.
    pub contacts: Arc<str>,
    /// Changes only when `contacts` does.
    pub contacts_generation: u64,
    pub dialing: bool,
    /// `[{ id, label }]` when the phone has more than one SIM to call with.
    pub sims: Value,
    /// The SIM calls go out on (an id from `sims`), or `""`.
    pub sim: String,
}

pub fn view() -> View {
    page_state(view_of)
}

pub(super) fn view_of(s: &mut PageState) -> View {
    let (log_generation, call_log) = s.log_json();
    let (contacts_generation, contacts) = s.contacts_json();
    View {
        device: s.device,
        log_status: s.log_status,
        call_log,
        log_generation,
        more_log: s.more_log,
        loading_older: s.loading_older,
        contacts_status: s.contacts_status,
        contacts,
        contacts_generation,
        dialing: s.dialing,
        sims: sims_json(&s.sims),
        sim: s.device.and_then(|d| sim_from(&s.sims, chosen_sim(d).as_deref())).unwrap_or_default(),
    }
}

/// The call log for the Calls page, named and pictured from the contacts
/// where the phone's log has no name or photo.
fn call_log_json(
    log: &[CallLogEntry],
    log_photos: &HashMap<String, PathBuf>,
    contacts: &[Contact],
    contact_photos: &HashMap<String, PathBuf>,
) -> String {
    // Match call log numbers to contacts for photos and fallback names.
    let mut by_digits: HashMap<String, (&str, Option<&PathBuf>)> = HashMap::new();
    for c in contacts {
        let photo = contact_photos.get(&c.id);
        for n in &c.numbers {
            let d = digits(&n.number);
            if !d.is_empty() {
                by_digits.entry(d).or_insert((c.name.as_str(), photo));
            }
        }
    }
    let mut entries = Vec::with_capacity(log.len());
    for e in log {
        let matched = digits(&e.number);
        let from_contact = (!matched.is_empty()).then(|| by_digits.get(&matched).copied()).flatten();
        let photo = log_photos
            .get(&e.id)
            .or_else(|| from_contact.and_then(|(_, p)| p))
            .map(|p| crate::icons::file_url(p))
            .unwrap_or_default();
        let name = e
            .name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| from_contact.map(|(n, _)| n).filter(|n| !n.trim().is_empty()))
            .unwrap_or_default();
        entries.push(log_entry_json(e, name, photo));
    }
    Value::Array(entries).to_string()
}

fn contacts_to_json(contacts: &[Contact], photos: &HashMap<String, PathBuf>) -> String {
    let contacts: Vec<Value> = contacts.iter().map(|c| contact_json(c, photos.get(&c.id))).collect();
    Value::Array(contacts).to_string()
}

/// The SIMs to pick from, when there's more than one.
fn sims_json(sims: &CallSims) -> Value {
    if sims.sims.len() < 2 {
        return Value::Array(Vec::new());
    }
    sims.sims.iter().map(|sim| json!({ "id": sim.id, "label": sim.label })).collect()
}

fn log_entry_json(e: &CallLogEntry, name: &str, photo: String) -> Value {
    json!({
        "id": e.id,
        "number": e.number,
        "name": name,
        "photo": photo,
        "direction": e.direction,
        "date": e.date,
        "duration": e.duration,
    })
}

fn contact_json(c: &Contact, photo: Option<&PathBuf>) -> Value {
    let numbers: Vec<Value> = c
        .numbers
        .iter()
        .map(|n| {
            json!({
                "number": n.number,
                "label": n.label.clone().unwrap_or_default(),
            })
        })
        .collect();
    json!({
        "id": c.id,
        "name": c.name,
        "numbers": numbers,
        "starred": c.starred,
        "photo": photo.map(|p| crate::icons::file_url(p)).unwrap_or_default(),
    })
}

/// Shows `device`'s call log and contacts (again: reloads).
pub fn open_device(device: DeviceId) {
    let same = page_state(|s| {
        let same = s.device == Some(device);
        if !same {
            *s = PageState { device: Some(device), generation: s.generation + 1, ..PageState::default() };
        }
        same
    });
    refresh_hfp_cache_async(Some(device));
    if !same {
        page_changed();
    }
    load_call_log(None);
    load_contacts();
    load_sims();
}

/// Loads `device`'s contacts in the background if not already loaded for it
/// (used by Messages' recipient autocomplete).
pub fn ensure_contacts(device: DeviceId) {
    let should_load = page_state(|s| {
        if s.device != Some(device) {
            *s = PageState { device: Some(device), generation: s.generation + 1, ..PageState::default() };
            true
        } else {
            s.contacts.is_empty() && s.contacts_status != Status::Loading
        }
    });
    if should_load {
        load_contacts();
    }
}

pub fn reload() {
    let dev = page_state(|s| s.device);
    refresh_hfp_cache_async(dev);
    load_call_log(None);
    load_contacts();
    load_sims();
}

pub fn load_older() {
    let before = page_state(|s| {
        if s.loading_older || !s.more_log {
            return None;
        }
        s.loading_older = true;
        s.log.last().map(|e| e.date)
    });
    if before.is_some() {
        page_changed();
        load_call_log(before);
    }
}

pub(super) fn load_call_log(before: Option<i64>) {
    let Some((device, generation)) = page_state(|s| {
        if before.is_none() && s.log.is_empty() {
            s.log_status = Status::Loading;
        }
        s.device.map(|d| (d, s.generation))
    }) else {
        return;
    };
    page_changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let result = node.call_log(device, before, LOG_PAGE).await;
        let photos = match &result {
            Ok(entries) => save_log_photos(device, entries),
            Err(_) => HashMap::new(),
        };
        page_state(|s| {
            // Only the older page's own load ends it: a refresh can finish first.
            if before.is_some() {
                s.loading_older = false;
            }
            if s.generation != generation {
                return;
            }
            match result {
                Ok(page) => {
                    let full = page.len() as u32 >= LOG_PAGE;
                    if before.is_none() {
                        let oldest = page.last().map(|e| e.date).unwrap_or(i64::MAX);
                        let older: Vec<CallLogEntry> = s.log.drain(..).filter(|e| e.date < oldest).collect();
                        let had_older = !older.is_empty();
                        s.log = page;
                        s.log.extend(older);
                        s.more_log = full || (had_older && s.more_log);
                    } else {
                        s.log.extend(page);
                        s.more_log = full;
                    }
                    s.log_photos.extend(photos);
                    s.log_changed();
                    s.log_status = Status::Ready;
                    crate::bridge::app::update_home_calls(device, &s.log);
                }
                Err(e) => {
                    tracing::debug!(error = %e, "can't read call log");
                    s.log_status = if s.log.is_empty() { Status::of(&e) } else { Status::Ready };
                }
            }
        });
        page_changed();
    });
}

pub(super) fn load_contacts() {
    let Some((device, generation)) = page_state(|s| {
        if s.contacts.is_empty() {
            s.contacts_status = Status::Loading;
        }
        s.device.map(|d| (d, s.generation))
    }) else {
        return;
    };
    page_changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let mut all = Vec::new();
        let mut err = None;
        for page in 0..MAX_CONTACT_PAGES {
            let offset = page * CONTACTS_PAGE;
            match node.contacts(device, None, offset, CONTACTS_PAGE).await {
                Ok(items) => {
                    let full = items.len() as u32 >= CONTACTS_PAGE;
                    all.extend(items);
                    if !full {
                        break;
                    }
                }
                Err(e) => {
                    // Past the first page, the ones that came are shown.
                    if page == 0 {
                        err = Some(e);
                    } else {
                        tracing::debug!(error = %e, page, "can't list the rest of the contacts");
                    }
                    break;
                }
            }
        }
        let photos = if err.is_none() { save_contact_photos(device, &all) } else { HashMap::new() };
        page_state(|s| {
            if s.generation != generation {
                return;
            }
            match err {
                None => {
                    s.contacts = all;
                    s.contact_photos.extend(photos);
                    s.contacts_changed();
                    s.contacts_status = Status::Ready;
                }
                Some(e) => {
                    tracing::debug!(error = %e, "can't list contacts");
                    s.contacts_status = if s.contacts.is_empty() { Status::of(&e) } else { Status::Ready };
                }
            }
        });
        page_changed();
    });
}

fn save_log_photos(device: DeviceId, entries: &[CallLogEntry]) -> HashMap<String, PathBuf> {
    let dir = crate::notifications::images_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return HashMap::new();
    }
    entries
        .iter()
        .filter_map(|e| {
            let photo = e.photo.as_ref()?;
            let path = dir.join(format!(
                "call-log-{:016x}.jpg",
                crate::photos::fingerprint(&format!("{device} {}", e.id))
                    ^ crate::photos::fingerprint_bytes(photo)
            ));
            if !path.exists() {
                std::fs::write(&path, photo).ok()?;
            }
            Some((e.id.clone(), path))
        })
        .collect()
}

fn save_contact_photos(device: DeviceId, contacts: &[Contact]) -> HashMap<String, PathBuf> {
    let dir = crate::notifications::images_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return HashMap::new();
    }
    contacts
        .iter()
        .filter_map(|c| {
            let photo = c.photo.as_ref()?;
            let path = dir.join(format!(
                "contact-{:016x}.jpg",
                crate::photos::fingerprint(&format!("{device} {}", c.id))
                    ^ crate::photos::fingerprint_bytes(photo)
            ));
            if !path.exists() {
                std::fs::write(&path, photo).ok()?;
            }
            Some((c.id.clone(), path))
        })
        .collect()
}

/// Returns cached `(name, number)` pairs for `device` synchronously (0 ms) for
/// the Command Palette, and kicks off background loading of contacts/call log
/// if not yet cached.
pub fn palette_contacts(device: DeviceId) -> Vec<(String, String)> {
    let (out, need_contacts, need_log) = page_state(|s| {
        if s.device != Some(device) {
            *s = PageState { device: Some(device), generation: s.generation + 1, ..PageState::default() };
            return (Vec::new(), true, true);
        }
        let mut seen = std::collections::HashSet::new();
        let mut list = Vec::new();
        for c in &s.contacts {
            let name = c.name.trim();
            if name.is_empty() {
                continue;
            }
            for num in &c.numbers {
                let raw = num.number.trim();
                if raw.is_empty() {
                    continue;
                }
                let key = {
                    let d = digits(raw);
                    if d.is_empty() { raw.to_ascii_lowercase() } else { d }
                };
                if seen.insert(key) {
                    list.push((name.to_owned(), raw.to_owned()));
                }
            }
        }
        for e in &s.log {
            let raw = e.number.trim();
            if raw.is_empty() {
                continue;
            }
            let key = {
                let d = digits(raw);
                if d.is_empty() { raw.to_ascii_lowercase() } else { d }
            };
            if seen.insert(key) {
                let name = e.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(raw);
                list.push((name.to_owned(), raw.to_owned()));
            }
        }
        let need_contacts = s.contacts.is_empty() && s.contacts_status != Status::Loading;
        let need_log = s.log.is_empty() && s.log_status != Status::Loading;
        (list, need_contacts, need_log)
    });
    if need_contacts {
        load_contacts();
    }
    if need_log {
        load_call_log(None);
    }
    out
}
