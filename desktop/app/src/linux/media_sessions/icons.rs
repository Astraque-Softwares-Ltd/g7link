// SPDX-License-Identifier: GPL-3.0-or-later
//! The icons of players' apps, kept by key for phones to fetch.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use super::artwork::PNG_SIGNATURE;
use super::lock;

/// App icons kept for phones to fetch, and desktop entries remembered.
pub(super) const KEPT_ICONS: usize = 16;
const MAX_ICON_ENTRIES: usize = 32;
/// The longest desktop entry id looked up.
const MAX_ENTRY_BYTES: usize = 255;
/// App icons by key, for `media.icon`.
pub(super) static ICONS: Mutex<IconStore> = Mutex::new(IconStore::new());

/// App icons by key, the most recently shown last.
pub(super) struct IconStore {
    pub(super) pngs: VecDeque<(String, Arc<Vec<u8>>)>,
}

impl IconStore {
    pub(super) const fn new() -> IconStore {
        IconStore { pngs: VecDeque::new() }
    }

    pub(super) fn insert(&mut self, key: String, png: Vec<u8>) {
        self.pngs.retain(|(held, _)| *held != key);
        self.pngs.push_back((key, Arc::new(png)));
        while self.pngs.len() > KEPT_ICONS {
            self.pngs.pop_front();
        }
    }

    fn touch(&mut self, key: &str) -> bool {
        let Some(at) = self.pngs.iter().position(|(held, _)| held == key) else { return false };
        if let Some(icon) = self.pngs.remove(at) {
            self.pngs.push_back(icon);
        }
        true
    }

    pub(super) fn get(&self, key: &str) -> Option<Arc<Vec<u8>>> {
        self.pngs.iter().find(|(held, _)| held == key).map(|(_, png)| Arc::clone(png))
    }
}

/// The icon a player's `icon` names, for a phone's `media.icon` (through
/// `media::local_icon`).
pub fn app_icon(key: &str) -> Option<Vec<u8>> {
    lock(&ICONS).get(key).map(|png| png.to_vec())
}

type IconLookup = fn(&str) -> Option<(String, Vec<u8>)>;

/// Whether an icon is what a phone takes: a PNG of at most 16 KiB with a
/// key of 16 lowercase hex digits.
fn valid_icon(key: &str, png: &[u8]) -> bool {
    key.len() == g7link_core::remote_limits::ICON_KEY_LEN
        && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && png.len() <= g7link_core::remote_limits::MAX_ICON_BYTES
        && png.starts_with(PNG_SIGNATURE)
}

/// Players' app icons by desktop entry. Looked up (which may draw the icon
/// on the GUI thread) without holding the store's lock.
pub(super) struct IconCache {
    by_entry: HashMap<String, String>,
    store: &'static Mutex<IconStore>,
    lookup: IconLookup,
}

impl IconCache {
    pub(super) fn new(store: &'static Mutex<IconStore>, lookup: IconLookup) -> IconCache {
        IconCache { by_entry: HashMap::new(), store, lookup }
    }

    pub(super) fn key_for(&mut self, entry: &str) -> Option<String> {
        if entry.len() > MAX_ENTRY_BYTES {
            return None;
        }
        if let Some(key) = self.by_entry.get(entry)
            && lock(self.store).touch(key)
        {
            return Some(key.clone());
        }
        let (key, png) = (self.lookup)(entry).filter(|(key, png)| valid_icon(key, png))?;
        lock(self.store).insert(key.clone(), png);
        if self.by_entry.len() >= MAX_ICON_ENTRIES {
            self.by_entry.clear();
        }
        self.by_entry.insert(entry.to_owned(), key.clone());
        Some(key)
    }
}
