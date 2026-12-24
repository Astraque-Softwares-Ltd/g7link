// SPDX-License-Identifier: GPL-3.0-or-later
//! The state everything shares, and telling the parts of the app that show it.

use std::sync::{Arc, Mutex, MutexGuard};

use super::{AppState, Changes};

/// A Qt object interested in some parts of the state. `notify` schedules a
/// refresh on the Qt thread and returns false once the object is gone.
struct Listener {
    interest: Changes,
    notify: Box<dyn Fn() -> bool + Send + Sync>,
}

/// The shared state plus the listeners to tell about changes.
#[derive(Default)]
pub struct Hub {
    state: Mutex<AppState>,
    listeners: Mutex<Vec<Listener>>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    /// Changes the state and notifies the listeners interested in what changed.
    pub fn update(&self, f: impl FnOnce(&mut AppState) -> Changes) {
        let changes = f(&mut lock(&self.state));
        if !changes.is_empty() {
            self.notify(changes);
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&AppState) -> T) -> T {
        f(&lock(&self.state))
    }

    /// Registers a listener; it is called right away so it starts in sync.
    pub fn subscribe(&self, interest: Changes, notify: impl Fn() -> bool + Send + Sync + 'static) {
        if notify() {
            lock(&self.listeners).push(Listener { interest, notify: Box::new(notify) });
        }
    }

    /// Tells listeners about changes to state kept outside the hub.
    pub fn changed(&self, changes: Changes) {
        self.notify(changes);
    }

    fn notify(&self, changes: Changes) {
        lock(&self.listeners).retain(|l| !l.interest.intersects(changes) || (l.notify)());
    }
}
