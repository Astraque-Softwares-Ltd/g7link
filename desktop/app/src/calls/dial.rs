// SPDX-License-Identifier: GPL-3.0-or-later
//! Placing a call from the PC: the SIM it goes out on, and dialing from the Calls
//! page and the Command Palette.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use g7link_core::{CallSims, DeviceId, Error};

use super::page::{page_changed, page_state};
use crate::{bridge::app::show_message, core_host};

// ---- SIM choice (#112) ----

/// The SIM picked for each phone, kept in `call-sims.json`.
static CHOSEN_SIMS: Mutex<Option<HashMap<DeviceId, String>>> = Mutex::new(None);

fn sims_file() -> PathBuf {
    core_host::host().data_dir.join("call-sims.json")
}

pub(super) fn load_chosen(path: &Path) -> HashMap<DeviceId, String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<HashMap<String, String>>(&b).ok())
        .map(|m| m.into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect())
        .unwrap_or_default()
}

pub(super) fn save_chosen(path: &Path, chosen: &HashMap<DeviceId, String>) -> std::io::Result<()> {
    let plain: HashMap<String, &String> = chosen.iter().map(|(k, v)| (k.to_string(), v)).collect();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&plain).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, path)
}

pub(super) fn chosen_sim(device: DeviceId) -> Option<String> {
    let mut guard = CHOSEN_SIMS.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(|| load_chosen(&sims_file())).get(&device).cloned()
}

/// The SIM to call on with `sims`: the one picked if it's still there, else
/// the phone's own default, else the first when there's a choice to make.
/// `None` when the phone has one SIM or doesn't list them.
pub(super) fn sim_from(sims: &CallSims, chosen: Option<&str>) -> Option<String> {
    if sims.sims.len() < 2 {
        return None;
    }
    chosen
        .filter(|c| sims.sims.iter().any(|s| s.id == *c))
        .or(sims.default.as_deref())
        .or(sims.sims.first().map(|s| s.id.as_str()))
        .map(str::to_owned)
}

/// Calls from this PC to `device` go out on `sim` from now on.
pub fn choose_sim(device: DeviceId, sim: String) {
    {
        let mut guard = CHOSEN_SIMS.lock().unwrap_or_else(|e| e.into_inner());
        let chosen = guard.get_or_insert_with(|| load_chosen(&sims_file()));
        chosen.insert(device, sim);
        if let Err(e) = save_chosen(&sims_file(), chosen) {
            tracing::warn!(error = %e, "can't save the SIM choice");
        }
    }
    page_changed();
}

pub(super) fn load_sims() {
    let Some((device, generation)) = page_state(|s| s.device.map(|d| (d, s.generation))) else { return };
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let sims = match node.call_sims(device).await {
            Ok(sims) => sims,
            Err(e) => {
                tracing::debug!(error = %e, "can't list the phone's SIMs");
                return;
            }
        };
        page_state(|s| {
            if s.generation == generation {
                s.sims = sims;
            }
        });
        page_changed();
    });
}

/// Why a call couldn't be placed, for the user.
pub fn dial_problem(error: &Error) -> &'static str {
    match error {
        Error::Denied => "Calls are turned off for this phone.",
        Error::Unsupported => {
            "The phone doesn't place calls for this PC. Allow it in the G7 Link app on the phone."
        }
        Error::Offline | Error::NotPaired | Error::Timeout => "The phone isn't connected.",
        _ => "The phone couldn't place that call.",
    }
}

/// Asks `device` to dial `number`.
pub fn dial(device: DeviceId, number: String) {
    let number = number.trim().to_owned();
    if number.is_empty() {
        return;
    }
    // The SIM picked on the Calls page, also for a call started elsewhere
    // (Messages, the command palette).
    let sim = page_state(|s| {
        s.dialing = true;
        if s.device == Some(device) {
            sim_from(&s.sims, chosen_sim(device).as_deref())
        } else {
            chosen_sim(device)
        }
    });
    page_changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let result = node.call_dial(device, number, sim).await;
        page_state(|s| s.dialing = false);
        page_changed();
        if let Err(e) = result {
            show_message(dial_problem(&e));
        }
    });
}

/// Places a call from the Command Palette on `device`.
pub fn dial_from_palette(device: DeviceId, number: &str) {
    dial(device, number.to_owned());
}
