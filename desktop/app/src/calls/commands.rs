// SPDX-License-Identifier: GPL-3.0-or-later
//! What the PC asks a phone to do with its call: answering and ending it
//! (shown at once, until the phone says it's done), and the notification's
//! mute, speaker and silence.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use g7link_core::{CallCommand, CallState, DeviceId, Error};

use super::{TOAST_GROUP, in_progress, key, ringing, toasts::show_ringing};
use crate::{
    bridge::app::{describe, show_message},
    core_host,
    i18n::tr,
    state::Changes,
    sys::toast,
};

/// What the PC asked a phone to do with its call, shown until the phone says it's done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Answer,
    End,
}

impl Pending {
    /// Its name for QML.
    pub fn name(self) -> &'static str {
        match self {
            Pending::Answer => "answer",
            Pending::End => "end",
        }
    }

    pub(super) fn command(self) -> CallCommand {
        match self {
            Pending::Answer => CallCommand::Answer,
            Pending::End => CallCommand::Decline,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct PendingCommand {
    pub(super) call: String,
    /// The call's state when it was asked: an update in another state is the phone's answer.
    pub(super) state: String,
    pub(super) action: Pending,
    /// Tells this request from a later one, for its failure and timeout.
    pub(super) serial: u64,
}

impl PendingCommand {
    fn settled_by(&self, call: &CallState) -> bool {
        self.call != call.id || self.state != call.state
    }
}

/// Longer than the core's 10 s request timeout, so a reply in time always wins.
const PENDING_TIMEOUT: Duration = Duration::from_secs(12);

/// The answer or hang-up on its way, per phone.
static PENDING: Mutex<Option<HashMap<DeviceId, PendingCommand>>> = Mutex::new(None);
static PENDING_SERIAL: AtomicU64 = AtomicU64::new(0);

pub(super) fn pending_commands<T>(f: impl FnOnce(&mut HashMap<DeviceId, PendingCommand>) -> T) -> T {
    f(PENDING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// The answer or hang-up on its way for a phone's call `call`, if any.
pub fn pending(device: DeviceId, call: &str) -> Option<Pending> {
    pending_commands(|p| p.get(&device).filter(|p| p.call == call).map(|p| p.action))
}

/// The phone said something about its call: whatever was on its way for it is done.
pub(super) fn settle(device: DeviceId, call: &CallState) -> bool {
    pending_commands(|p| {
        let settled = p.get(&device).is_some_and(|p| p.settled_by(call));
        if settled {
            p.remove(&device);
        }
        settled
    })
}

/// Drops request `serial` (failed, or timed out) unless a newer one replaced it.
fn drop_pending(device: DeviceId, serial: u64) {
    if take_pending(device, serial) {
        core_host::host().hub.changed(Changes::CALLS);
    }
}

pub(super) fn take_pending(device: DeviceId, serial: u64) -> bool {
    pending_commands(|p| {
        let ours = p.get(&device).is_some_and(|p| p.serial == serial);
        if ours {
            p.remove(&device);
        }
        ours
    })
}

pub(super) fn forget_pending(device: DeviceId) {
    if pending_commands(|p| p.remove(&device)).is_some() {
        core_host::host().hub.changed(Changes::CALLS);
    }
}

/// Answers or ends a phone's call, and shows it at once: the ringing
/// notification goes and `pending` holds until the phone's update, a failure
/// or a timeout. False when one is already on its way for that call.
pub fn act(device: DeviceId, call: String, action: Pending) -> bool {
    let Some(node) = core_host::node() else { return false };
    let state = ringing(|r| r.get(&device).filter(|c| c.id == call).map(|c| c.state.clone()))
        .or_else(|| in_progress(|c| c.get(&device).filter(|c| c.id == call).map(|c| c.state.clone())))
        .unwrap_or_default();
    let serial = PENDING_SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
    let started = pending_commands(|p| {
        if p.get(&device).is_some_and(|p| p.call == call) {
            return false;
        }
        p.insert(device, PendingCommand { call: call.clone(), state, action, serial });
        true
    });
    if !started {
        return false;
    }
    toast::remove(TOAST_GROUP, &key(device, &call));
    core_host::host().hub.changed(Changes::CALLS);
    core_host::spawn(async move {
        tokio::time::sleep(PENDING_TIMEOUT).await;
        drop_pending(device, serial);
    });
    core_host::spawn(async move {
        let Err(error) = node.call_command(device, call.clone(), action.command()).await else { return };
        drop_pending(device, serial);
        if matches!(error, Error::NotFound) {
            show_message(tr!("Calls", "That call is over."));
            return;
        }
        // Still ringing: its notification comes back (quietly) to try again.
        if let Some(ringing) = ringing(|r| r.get(&device).filter(|c| c.id == call).cloned()) {
            show_ringing(device, &ringing, true);
        }
        show_message(describe(&error));
    });
    true
}

/// Asks a phone to do something with its call; problems are shown.
pub fn command(device: DeviceId, call: String, command: CallCommand) {
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        match node.call_command(device, call, command).await {
            Ok(()) => {}
            Err(Error::NotFound) => show_message(tr!("Calls", "That call is over.")),
            Err(e) => show_message(describe(&e)),
        }
    });
}
