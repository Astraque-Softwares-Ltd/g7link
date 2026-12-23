// SPDX-License-Identifier: GPL-3.0-or-later
//! A phone's apps that open in windows: the list with its icons, the ones used
//! lately, and the windows' places on this PC.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use g7link_core::{DeviceId, ElevatedAdbProblem, Error, MIRROR_SCREEN};

use super::{State, Window, state};
use crate::{bridge::app::describe, core_host, i18n::tr, state::Changes};

/// A phone's apps that open in windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Apps {
    Loading,
    Ready(Vec<App>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub pkg: String,
    pub label: String,
    /// The icon, saved for QML.
    pub icon: Option<PathBuf>,
}

/// Remembered window position and size on this PC for an app window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct SavedWindows {
    /// Keyed by `<device>/<pkg>`.
    #[serde(default)]
    pub(super) geometry: HashMap<String, WindowGeometry>,
    /// Keyed by `<device>`, most recently opened `pkg` first.
    #[serde(default)]
    recent: HashMap<String, Vec<String>>,
}

impl SavedWindows {
    fn path() -> PathBuf {
        core_host::host().data_dir.join("app-windows.json")
    }

    pub(super) fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let path = Self::path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Remembered window position and size for `(device, pkg)`.
pub fn geometry(device: &DeviceId, pkg: &str) -> Option<WindowGeometry> {
    state(|s| s.saved.geometry.get(&format!("{device}/{pkg}")).copied())
}

/// Saves an app window's position and size on this PC.
pub fn save_geometry(window: Window, x: i32, y: i32, width: u32, height: u32) {
    if window.session == MIRROR_SCREEN || width < 200 || height < 200 {
        return;
    }
    state(|s| {
        let Some(pkg) = s.windows.get(&window).and_then(|w| w.pkg.clone()) else { return };
        let key = format!("{}/{pkg}", window.device);
        let geom = WindowGeometry { x, y, width, height };
        if s.saved.geometry.insert(key, geom) != Some(geom) {
            s.saved.save();
        }
    });
}

/// Package names of recent apps on `device` (apps opened from this PC first,
/// followed by apps with active or recent notifications), most recent first.
pub fn recent_apps(device: &DeviceId) -> Vec<String> {
    let saved = state(|s| s.saved.recent.get(&device.to_string()).cloned().unwrap_or_default());
    let (notif_pkgs, hist_pkgs) = core_host::host().hub.read(|s| {
        let active: Vec<String> = s
            .notifications
            .iter()
            .filter(|n| &n.device == device && !n.notification.app.is_empty())
            .map(|n| n.notification.app.clone())
            .collect();
        let history: Vec<String> = s
            .history
            .iter()
            .filter(|h| &h.device == device && !h.notification.app.is_empty())
            .map(|h| h.notification.app.clone())
            .collect();
        (active, history)
    });
    merge_recent_apps(&saved, notif_pkgs, hist_pkgs)
}

pub(crate) fn merge_recent_apps(
    saved: &[String],
    active_notif_pkgs: impl IntoIterator<Item = String>,
    history_pkgs: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(12);
    for pkg in saved.iter().cloned().chain(active_notif_pkgs).chain(history_pkgs) {
        if !pkg.is_empty() && !out.contains(&pkg) {
            out.push(pkg);
            if out.len() >= 12 {
                break;
            }
        }
    }
    out
}

pub(super) fn record_recent(s: &mut State, device: &DeviceId, pkg: &str) {
    let list = s.saved.recent.entry(device.to_string()).or_default();
    list.retain(|p| p != pkg);
    list.insert(0, pkg.to_owned());
    list.truncate(12);
    s.saved.save();
}

/// A phone's apps that open in windows, as last loaded.
pub fn apps(device: &DeviceId) -> Option<Apps> {
    state(|s| s.apps.get(device).cloned())
}

/// Loads (or reloads) a phone's apps, with their icons. A list already
/// loaded (this run, or saved by an earlier one) shows at once and stays up
/// while the phone sends a fresh one: only the first load ever waits.
pub fn load_apps(device: DeviceId) {
    let data_dir = core_host::host().data_dir.clone();
    let shown = state(|s| match s.apps.get(&device) {
        Some(Apps::Ready(_)) => true,
        _ => match saved_apps(&data_dir, &device) {
            Some(saved) => {
                s.apps.insert(device, Apps::Ready(saved));
                true
            }
            None => {
                s.apps.insert(device, Apps::Loading);
                false
            }
        },
    });
    core_host::host().hub.changed(Changes::MIRROR);
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let started = Instant::now();
        let loaded = match node.mirror_apps(device).await {
            Ok(apps) => {
                let apps = tokio::task::spawn_blocking(move || {
                    let apps: Vec<App> = apps
                        .into_iter()
                        .map(|a| App {
                            icon: a.icon.and_then(|png| crate::icons::save(&data_dir, &a.pkg, &png).ok()),
                            pkg: a.pkg,
                            label: a.label,
                        })
                        .collect();
                    save_apps(&data_dir, &device, &apps);
                    apps
                })
                .await
                .unwrap_or_default();
                tracing::info!(
                    apps = apps.len(),
                    ms = started.elapsed().as_millis() as u64,
                    "loaded a phone's apps"
                );
                Apps::Ready(apps)
            }
            // A list on screen stays: it is a moment old, not wrong.
            Err(e) if shown => {
                tracing::info!(error = %e, "can't refresh a phone's apps; keeping the last list");
                return;
            }
            Err(Error::Unsupported) => Apps::Failed(elevated_help(&device)),
            Err(e) => Apps::Failed(describe(&e)),
        };
        state(|s| s.apps.insert(device, loaded));
        core_host::host().hub.changed(Changes::MIRROR);
    });
}

/// What to do about a phone whose apps can't open here because its Elevated
/// isn't running.
pub fn elevated_help(device: &DeviceId) -> String {
    let problem = core_host::node().and_then(|node| node.elevated_adb_problem(device));
    elevated_problem_text(problem).unwrap_or_else(|| {
        tr!("Mirror", "Set up Wireless debugging in G7 Link on the phone to open its apps here.")
    })
}

/// What keeps this PC from starting `device`'s Elevated, if it's something to
/// tell the user.
pub fn elevated_problem(device: &DeviceId) -> Option<String> {
    elevated_problem_text(core_host::node()?.elevated_adb_problem(device))
}

fn elevated_problem_text(problem: Option<ElevatedAdbProblem>) -> Option<String> {
    Some(match problem? {
        ElevatedAdbProblem::NotPaired => tr!(
            "Mirror",
            "Wireless debugging on the phone doesn't let this PC in. Android forgets a computer after 7 days. Pair it again with a code from the phone, or plug the phone in with its cable."
        ),
        ElevatedAdbProblem::NotFound => tr!(
            "Mirror",
            "This PC can't find Wireless debugging on the phone. Turn it on in the phone's Developer options, or set up Elevated in G7 Link on the phone."
        ),
        ElevatedAdbProblem::Unreachable => tr!(
            "Mirror",
            "This PC can't reach Wireless debugging on the phone. Put both on the same Wi-Fi network, then try again."
        ),
        ElevatedAdbProblem::Missing => tr!(
            "Mirror",
            "This PC has no adb to start Elevated with. Install adb here, or set up Wireless debugging in G7 Link on the phone."
        ),
        ElevatedAdbProblem::Other => return None,
    })
}

/// Has a phone ask this PC to start its Elevated again.
pub fn retry_elevated(device: DeviceId) {
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        if let Err(e) = node.elevated_retry(device).await {
            tracing::info!(error = %e, "can't ask the phone to start Elevated again");
        }
    });
}

pub(super) fn saved_apps_path(data_dir: &Path, device: &DeviceId) -> PathBuf {
    data_dir.join("cache").join("apps").join(format!("{device}.json"))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedApp {
    pkg: String,
    label: String,
}

/// The phone's apps as an earlier run saved them, with the icons it kept.
pub(super) fn saved_apps(data_dir: &Path, device: &DeviceId) -> Option<Vec<App>> {
    let bytes = std::fs::read(saved_apps_path(data_dir, device)).ok()?;
    let saved: Vec<SavedApp> = serde_json::from_slice(&bytes).ok()?;
    let apps: Vec<App> = saved
        .into_iter()
        .filter(|a| g7link_core::is_package_name(&a.pkg))
        .map(|a| App { icon: crate::icons::existing(data_dir, &a.pkg), pkg: a.pkg, label: a.label })
        .collect();
    (!apps.is_empty()).then_some(apps)
}

pub(super) fn save_apps(data_dir: &Path, device: &DeviceId, apps: &[App]) {
    let path = saved_apps_path(data_dir, device);
    let saved: Vec<SavedApp> =
        apps.iter().map(|a| SavedApp { pkg: a.pkg.clone(), label: a.label.clone() }).collect();
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(&saved).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, &path)
    });
    if let Err(e) = written {
        tracing::warn!(error = %e, "can't save a phone's apps");
    }
}

/// Returns cached `(pkg, label)` pairs for `device` synchronously (0 ms) for
/// the Command Palette, placing recently mirrored apps first and triggering a
/// background app list load if not yet cached.
pub fn palette_apps(device: DeviceId) -> Vec<(String, String)> {
    let recent = recent_apps(&device);
    let current = apps(&device);
    let (app_names, can_load) = core_host::host().hub.read(|s| {
        let online = s
            .devices
            .iter()
            .any(|d| d.id == device && matches!(d.link, g7link_core::LinkState::Online { .. }));
        let avail = s.matrices.get(&device).and_then(|m| m.state("mirroring.app_windows"))
            == Some(g7link_core::FeatureState::Available);
        (s.app_names.clone(), online && avail)
    });

    if current.is_none() && can_load {
        load_apps(device);
    }

    let ready_list = match current {
        Some(Apps::Ready(list)) => list,
        _ => Vec::new(),
    };

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();

    for pkg in &recent {
        let pkg_trim = pkg.trim();
        if pkg_trim.is_empty() {
            continue;
        }
        let label = ready_list
            .iter()
            .find(|a| a.pkg == pkg_trim)
            .map(|a| a.label.clone())
            .or_else(|| app_names.get(pkg_trim).cloned())
            .unwrap_or_else(|| pkg_trim.rsplit('.').next().unwrap_or(pkg_trim).to_owned());
        if !label.trim().is_empty() && seen.insert(pkg_trim.to_owned()) {
            out.push((pkg_trim.to_owned(), label));
        }
    }

    for a in ready_list {
        let pkg_trim = a.pkg.trim();
        let label_trim = a.label.trim();
        if !pkg_trim.is_empty() && !label_trim.is_empty() && seen.insert(pkg_trim.to_owned()) {
            out.push((pkg_trim.to_owned(), label_trim.to_owned()));
        }
    }

    for (pkg, label) in app_names {
        let pkg_trim = pkg.trim();
        let label_trim = label.trim();
        if !pkg_trim.is_empty() && !label_trim.is_empty() && seen.insert(pkg_trim.to_owned()) {
            out.push((pkg_trim.to_owned(), label_trim.to_owned()));
        }
    }

    out
}
