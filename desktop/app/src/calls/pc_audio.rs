// SPDX-License-Identifier: GPL-3.0-or-later
//! A phone's call audio on this PC over Bluetooth: connecting it, its status, and
//! keeping the phone's media on the phone.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_core::{BT_MEDIA_TOGGLE, DeviceId};

use super::{
    ongoing_calls,
    page::{page_changed, page_state},
    phone_name,
};
use crate::{bridge::app::show_message, bt_phones, core_host, sys::bt_hfp};

/// Whether call audio connects to this PC over Bluetooth when a call starts.
pub(super) static AUTO_CALL_AUDIO: AtomicBool = AtomicBool::new(false);

pub fn set_auto_call_audio(on: bool) {
    AUTO_CALL_AUDIO.store(on, Ordering::Relaxed);
}

/// Keeps each paired phone's media on the phone (its headphones or speaker)
/// unless its `bt_media` toggle lets it play on this PC over Bluetooth.
pub fn keep_phone_media_on_phone() {
    bt_hfp::keep_phone_media_on_phone(paired_bt_phones);
}

/// The paired phones as Bluetooth knows them, with whether each may not play
/// media here.
fn paired_bt_phones() -> Vec<bt_hfp::BtPhone> {
    let (Some(host), Some(node)) = (core_host::try_host(), core_host::node()) else { return Vec::new() };
    let devices: Vec<(DeviceId, String)> =
        host.hub.read(|s| s.devices.iter().map(|d| (d.id, d.info.name.clone())).collect());
    let paired: Vec<bt_phones::Paired> = devices
        .into_iter()
        .map(|(id, name)| bt_phones::Paired {
            id,
            name,
            label: phone_name(id),
            media_on_phone: node.device_toggles(id).is_ok_and(|t| !t.contains(&(BT_MEDIA_TOGGLE, true))),
        })
        .collect();
    bt_phones::phones(&paired)
}

/// `device` among `phones`.
fn bt_phone(phones: &[bt_hfp::BtPhone], device: DeviceId) -> Option<&bt_hfp::BtPhone> {
    let id = device.to_string();
    phones.iter().find(|p| p.id == id)
}

/// Records the address `status` found `phone`'s device at, when none was yet:
/// only after the user connected call audio to it.
fn note_bt_address(phone: Option<&bt_hfp::BtPhone>, status: &bt_hfp::HfpStatus) {
    if let (Some(phone), Some(address)) = (phone, &status.address)
        && phone.address.is_none()
    {
        bt_phones::found(&phone.id, address);
    }
}

/// The call audio status last read, for the phone it's about. `read` orders
/// what was read: a probe that started before a newer result landed never
/// replaces it.
#[derive(Debug, Clone)]
pub(super) struct HfpRead {
    pub(super) read: u64,
    pub(super) device: Option<DeviceId>,
    pub(super) status: bt_hfp::HfpStatus,
}

static HFP_CACHE: Mutex<Option<HfpRead>> = Mutex::new(None);
static HFP_READS: AtomicU64 = AtomicU64::new(0);

/// A number later than every one handed out before.
fn next_hfp_read() -> u64 {
    HFP_READS.fetch_add(1, Ordering::Relaxed) + 1
}

/// Keeps `new` unless what's kept was read later.
pub(super) fn keep_hfp(slot: &mut Option<HfpRead>, new: HfpRead) -> bool {
    if slot.as_ref().is_some_and(|kept| kept.read > new.read) {
        return false;
    }
    *slot = Some(new);
    true
}

fn store_hfp(read: u64, device: Option<DeviceId>, status: bt_hfp::HfpStatus) {
    let mut guard = HFP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    keep_hfp(&mut guard, HfpRead { read, device, status });
}

pub(super) fn refresh_hfp_cache(device: Option<DeviceId>) -> bt_hfp::HfpStatus {
    let read = next_hfp_read();
    let target = device.or_else(|| page_state(|s| s.device));
    let phones = paired_bt_phones();
    let phone = target.and_then(|d| bt_phone(&phones, d));
    let in_call = target.is_some_and(|d| ongoing_calls(|c| c.contains(&d)));
    let status = bt_hfp::probe_status(phone, &phones, in_call);
    store_hfp(read, target, status.clone());
    status
}

pub(super) fn refresh_hfp_cache_async(device: Option<DeviceId>) {
    let target = device.or_else(|| page_state(|s| s.device));
    let _ = std::thread::Builder::new().name("hfp-probe".into()).spawn(move || {
        refresh_hfp_cache(target);
        page_changed();
    });
}

/// Bluetooth changes come in bursts (a connect changes several properties):
/// the status is read again once they've settled this long.
const HFP_SETTLE: Duration = Duration::from_millis(300);
/// A phone opens or closes its call audio a moment after the call starts,
/// is answered or ends.
const CALL_AUDIO_SETTLE: Duration = Duration::from_secs(2);
static HFP_CHANGES: AtomicU64 = AtomicU64::new(0);

/// The phone whose call audio status is shown.
fn hfp_shown_device() -> Option<DeviceId> {
    HFP_CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|r| r.device))
}

/// BlueZ said something changed: reads the status again once it settles.
fn bluetooth_changed() {
    let change = HFP_CHANGES.fetch_add(1, Ordering::Relaxed) + 1;
    core_host::spawn(async move {
        tokio::time::sleep(HFP_SETTLE).await;
        if HFP_CHANGES.load(Ordering::Relaxed) == change {
            refresh_hfp_cache_async(hfp_shown_device());
        }
    });
}

/// A call started, was answered or ended: whether its audio plays here is
/// read again now and once the phone has moved it.
pub(super) fn call_audio_may_change() {
    bluetooth_changed();
    core_host::spawn(async {
        tokio::time::sleep(CALL_AUDIO_SETTLE).await;
        refresh_hfp_cache_async(hfp_shown_device());
    });
}

/// Whether `device`'s calls already play on this PC, as last read.
pub(super) fn hfp_ready(device: DeviceId) -> bool {
    HFP_CACHE
        .lock()
        .ok()
        .is_some_and(|g| g.as_ref().is_some_and(|r| r.device == Some(device) && r.status.call_audio_ready))
}

/// Returns the current Bluetooth HFP / PC audio status for `device`.
pub fn hfp_status(device: Option<DeviceId>) -> bt_hfp::HfpStatus {
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| bt_hfp::watch(bluetooth_changed));
    let target = device.or_else(|| page_state(|s| s.device));
    if let Ok(mut guard) = HFP_CACHE.lock() {
        if let Some(read) = guard.as_ref()
            && read.device == target
        {
            return read.status.clone();
        }
        let placeholder = bt_hfp::HfpStatus::default();
        keep_hfp(&mut guard, HfpRead { read: next_hfp_read(), device: target, status: placeholder.clone() });
        drop(guard);
        refresh_hfp_cache_async(target);
        return placeholder;
    }
    bt_hfp::HfpStatus::default()
}

/// A call audio connect is under way; one at a time.
static HFP_CONNECTING: AtomicBool = AtomicBool::new(false);

/// Ends the connect it stands for when dropped, however the connect ends.
struct Connecting;

impl Drop for Connecting {
    fn drop(&mut self) {
        HFP_CONNECTING.store(false, Ordering::Release);
    }
}

pub fn hfp_connecting() -> bool {
    HFP_CONNECTING.load(Ordering::Acquire)
}

/// Who asked for call audio on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// The user, with "Connect PC audio": the device it connects to is recorded
    /// as the phone's.
    ByUser,
    /// A call starting, with automatic call audio on.
    ByCall,
}

/// What a finished connect leaves behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// As connected, or as the failure says.
    AsIs,
    /// The call it was for ended while it connected: the card goes back and
    /// nothing is said.
    CallGone,
}

pub(super) fn connect_outcome(in_call_at_start: bool, in_call_now: bool) -> Outcome {
    if in_call_at_start && !in_call_now { Outcome::CallGone } else { Outcome::AsIs }
}

/// Opens a Bluetooth connection to route call audio through this PC, unless
/// one is already being made.
pub fn connect_pc_audio(device: Option<DeviceId>, asked: Asked) {
    if HFP_CONNECTING.swap(true, Ordering::AcqRel) {
        return;
    }
    let connecting = Connecting;
    let target = device.or_else(|| page_state(|s| s.device));
    let in_call = target.is_some_and(|d| ongoing_calls(|c| c.contains(&d)));
    let spawned = std::thread::Builder::new().name("hfp-connect".into()).spawn(move || {
        let started = Instant::now();
        let phones = paired_bt_phones();
        let phone = target.and_then(|d| bt_phone(&phones, d));
        let result = bt_hfp::connect_audio(phone, &phones, in_call);
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        tracing::info!(ms, ok = result.is_ok(), "hfp connect");
        let in_call_now = target.is_some_and(|d| ongoing_calls(|c| c.contains(&d)));
        if connect_outcome(in_call, in_call_now) == Outcome::CallGone {
            if let Ok(status) = &result
                && let Some(mac) = &status.address
            {
                bt_hfp::disconnect_audio_of(mac);
            }
            refresh_hfp_cache(target);
            drop(connecting);
            page_changed();
            return;
        }
        match result {
            Ok(status) => {
                if asked == Asked::ByUser {
                    note_bt_address(phone, &status);
                }
                store_hfp(next_hfp_read(), target, status);
                drop(connecting);
                page_changed();
            }
            Err(err) => {
                refresh_hfp_cache(target);
                drop(connecting);
                page_changed();
                show_message(err);
            }
        }
    });
    if spawned.is_ok() {
        page_changed();
    }
}

/// The Bluetooth device call audio was found on for `device` isn't that phone:
/// it's never used for it again, and its card goes back if this app switched it.
pub fn not_this_bt_device(device: Option<DeviceId>) {
    let target = device.or_else(|| page_state(|s| s.device));
    let Some(target) = target else { return };
    let address = HFP_CACHE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().filter(|r| r.device == Some(target)).and_then(|r| r.status.address.clone()));
    let Some(address) = address else { return };
    let _ = std::thread::Builder::new().name("hfp-not-this".into()).spawn(move || {
        bt_phones::not_this(&target.to_string(), &address);
        bt_hfp::disconnect_audio_of(&address);
        refresh_hfp_cache(Some(target));
        page_changed();
    });
}

/// Opens the desktop's Bluetooth settings.
pub fn open_bluetooth_settings() {
    bt_hfp::open_bluetooth_settings();
}
