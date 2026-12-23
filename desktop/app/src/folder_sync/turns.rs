// SPDX-License-Identifier: GPL-3.0-or-later
//! Whose turn it is: a rule has one pass at a time, and there is one "Sync now" at a time.

use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

type Locks = HashMap<String, Arc<AsyncMutex<()>>>;

/// The rules that have a pass or wait for one.
static BUSY: LazyLock<Mutex<Locks>> = LazyLock::new(Mutex::default);

static SYNCING_NOW: AtomicBool = AtomicBool::new(false);

/// A rule's pass holds this from before it lists either side until what it synced is
/// saved. Two at once would write to the same part files, and the one that ends last
/// would put back what was synced before the other.
#[derive(Debug)]
pub(super) struct Turn {
    _held: OwnedMutexGuard<()>,
}

impl Turn {
    /// `None` while the rule has a pass or something waits for one.
    pub(super) fn try_take(rule_id: &str) -> Option<Self> {
        let held = lock_of(rule_id).try_lock_owned().ok()?;
        Some(Self { _held: held })
    }

    /// Waits for the pass the rule has now to end.
    pub(super) async fn wait(rule_id: &str) -> Self {
        Self { _held: lock_of(rule_id).lock_owned().await }
    }
}

fn lock_of(rule_id: &str) -> Arc<AsyncMutex<()>> {
    let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    // Whoever holds one or waits for it has a copy.
    busy.retain(|_, lock| Arc::strong_count(lock) > 1);
    busy.entry(rule_id.to_owned()).or_default().clone()
}

/// Lasts while a "Sync now" waits or runs.
#[derive(Debug)]
pub(super) struct SyncingNow(());

impl SyncingNow {
    /// `None` when there is one already.
    pub(super) fn start() -> Option<Self> {
        if SYNCING_NOW.swap(true, Ordering::SeqCst) { None } else { Some(Self(())) }
    }
}

impl Drop for SyncingNow {
    fn drop(&mut self) {
        SYNCING_NOW.store(false, Ordering::SeqCst);
    }
}

/// Whether a "Sync now" waits or runs.
pub fn is_syncing_now() -> bool {
    SYNCING_NOW.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_rule_has_one_pass_at_a_time() {
        let tick = Turn::try_take("camera").unwrap();
        assert!(Turn::try_take("camera").is_none());
        assert!(Turn::try_take("notes").is_some(), "another rule goes on");

        let mut sync_now = std::pin::pin!(Turn::wait("camera"));
        assert!(tokio::time::timeout(Duration::from_millis(20), sync_now.as_mut()).await.is_err());
        drop(tick);
        assert!(Turn::try_take("camera").is_none(), "a tick doesn't go before what waits");
        let sync_now = sync_now.await;
        assert!(Turn::try_take("camera").is_none());
        drop(sync_now);
        drop(Turn::try_take("camera").unwrap());

        drop(Turn::try_take("notes").unwrap());
        assert!(!BUSY.lock().unwrap().contains_key("camera"), "nothing is kept for it");
    }

    #[test]
    fn a_second_sync_now_does_not_wait_behind_the_first() {
        assert!(!is_syncing_now());
        let first = SyncingNow::start().unwrap();
        assert!(SyncingNow::start().is_none());
        assert!(is_syncing_now(), "the second didn't end the first");
        drop(first);
        assert!(!is_syncing_now());
        assert!(SyncingNow::start().is_some());
    }
}
