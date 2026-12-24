// SPDX-License-Identifier: GPL-3.0-or-later
//! The apps found before, the windows that matched nothing, and the index of
//! `StartupWMClass`.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use super::{
    AppIdentity, Sources,
    entry::{Entry, read_entry, scan, valid_id},
    icon::{Rendered, make_icon},
};

/// The `StartupWMClass` index is built again at most this often, on a miss.
const INDEX_REFRESH: Duration = Duration::from_secs(60);
/// A window that matched nothing is looked up again after this, and an app
/// whose icon couldn't be drawn is drawn again.
const RETRY: Duration = Duration::from_secs(60);
/// Apps remembered at most; the least recently used goes first.
pub(super) const MAX_KNOWN: usize = 32;
/// Windows that matched nothing remembered at most.
const MAX_MISSES: usize = 256;

pub(super) static CACHE: LazyLock<Cache> = LazyLock::new(Cache::default);

/// Desktop entries by their `StartupWMClass` in lowercase.
pub(super) type Index = HashMap<String, Indexed>;

pub(super) struct Indexed {
    pub(super) id: String,
    pub(super) entry: Entry,
}

/// An app found before.
pub(super) struct Known {
    class: String,
    id: String,
    identity: Arc<AppIdentity>,
    /// When its icon couldn't be drawn, which may change.
    icon_failed: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Cache {
    state: Mutex<State>,
}

#[derive(Default)]
pub(super) struct State {
    /// The most recently used last.
    pub(super) apps: VecDeque<Known>,
    /// When a class and pid last matched nothing.
    misses: HashMap<(String, u32), Instant>,
    index: Option<Arc<Index>>,
    /// When the index was last built, or a build started.
    scanned: Option<Instant>,
}

impl Cache {
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The app `<id>.desktop` describes, for a window of `class`.
    pub(super) fn by_id(
        &self,
        src: &Sources<'_>,
        class: &str,
        id: &str,
        now: Instant,
    ) -> Option<Arc<AppIdentity>> {
        if !valid_id(id) {
            return None;
        }
        let known = self.lock().known(class, id, now);
        if known.is_some() {
            return known;
        }
        let entry = read_entry(src, id)?;
        Some(self.build(src, class, id, entry, now))
    }

    /// The app whose `StartupWMClass` is `lower` in lowercase.
    pub(super) fn by_wm_class(
        &self,
        src: &Sources<'_>,
        class: &str,
        lower: &str,
        now: Instant,
    ) -> Option<Arc<AppIdentity>> {
        let mut index = self.index(src, now);
        if !index.contains_key(lower) {
            index = self.rebuilt_index(src, now)?;
        }
        let Indexed { id, entry } = index.get(lower)?;
        let known = self.lock().known(class, id, now);
        if known.is_some() {
            return known;
        }
        Some(self.build(src, class, id, entry.clone(), now))
    }

    fn build(
        &self,
        src: &Sources<'_>,
        class: &str,
        id: &str,
        entry: Entry,
        now: Instant,
    ) -> Arc<AppIdentity> {
        let rendered = entry.icon.as_deref().map(|icon| make_icon(src.render, icon));
        let failed = matches!(rendered, Some(Rendered::Failed)).then_some(now);
        let icon = match rendered {
            Some(Rendered::Icon(icon)) => Some(icon),
            _ => None,
        };
        let identity = Arc::new(AppIdentity { id: id.to_owned(), name: entry.name, icon });
        self.lock().remember(class, id, Arc::clone(&identity), failed);
        identity
    }

    /// The `StartupWMClass` index, built the first time it's needed.
    fn index(&self, src: &Sources<'_>, now: Instant) -> Arc<Index> {
        let current = self.lock().index.clone();
        if let Some(index) = current {
            return index;
        }
        self.lock().scanned = Some(now);
        self.store(scan(src))
    }

    /// The index built again, unless it was less than [`INDEX_REFRESH`] ago.
    fn rebuilt_index(&self, src: &Sources<'_>, now: Instant) -> Option<Arc<Index>> {
        {
            let mut state = self.lock();
            if state.scanned.is_some_and(|at| now.saturating_duration_since(at) < INDEX_REFRESH) {
                return None;
            }
            state.scanned = Some(now);
        }
        Some(self.store(scan(src)))
    }

    fn store(&self, index: Index) -> Arc<Index> {
        let index = Arc::new(index);
        self.lock().index = Some(Arc::clone(&index));
        index
    }
}

impl State {
    pub(super) fn missed(&self, class: &str, pid: u32, now: Instant) -> bool {
        let at = self.misses.get(&(class.to_owned(), pid));
        at.is_some_and(|&at| now.saturating_duration_since(at) < RETRY)
    }

    pub(super) fn miss(&mut self, class: &str, pid: u32, now: Instant) {
        if self.misses.len() >= MAX_MISSES {
            self.misses.retain(|_, at| now.saturating_duration_since(*at) < RETRY);
            if self.misses.len() >= MAX_MISSES {
                self.misses.clear();
            }
        }
        self.misses.insert((class.to_owned(), pid), now);
    }

    /// An app found before, now the most recently used. `None` once its
    /// icon is due to be drawn again.
    fn known(&mut self, class: &str, id: &str, now: Instant) -> Option<Arc<AppIdentity>> {
        let at = self.apps.iter().position(|app| app.class == class && app.id == id)?;
        let app = self.apps.remove(at)?;
        if app.icon_failed.is_some_and(|failed| now.saturating_duration_since(failed) >= RETRY) {
            return None;
        }
        let identity = Arc::clone(&app.identity);
        self.apps.push_back(app);
        Some(identity)
    }

    fn remember(&mut self, class: &str, id: &str, identity: Arc<AppIdentity>, icon_failed: Option<Instant>) {
        self.apps.retain(|app| app.class != class || app.id != id);
        self.apps.push_back(Known { class: class.to_owned(), id: id.to_owned(), identity, icon_failed });
        while self.apps.len() > MAX_KNOWN {
            self.apps.pop_front();
        }
    }
}
