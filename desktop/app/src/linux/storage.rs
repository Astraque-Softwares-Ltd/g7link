// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux on-demand phone storage mount (`~/G7Link/<Phone name>`) via the
//! Linux kernel FUSE (`/dev/fuse` + `fusermount3`) protocol, plus GTK3
//! (`~/.config/gtk-3.0/bookmarks`) and KDE/freedesktop (`~/.local/share/user-places.xbel`)
//! file manager sidebar bookmarks.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, LinkState, NodeEvent};

use crate::{
    core_host,
    state::{Changes, CoreStatus},
    storage::{base_sync_dir, folder_names, sanitize_folder_name},
};

mod bookmarks;
mod mount;
mod phone_files;
mod protocol;
mod requests;
mod state;
#[cfg(test)]
mod tests;

use bookmarks::{
    edit_bookmarks, gtk_bookmarks_path, register_sidebar_bookmarks, remove_xbel_blocks_matching,
    unregister_sidebar_bookmarks, xbel_bookmarks_path,
};
use mount::{clear_stale_mount, mount_worker, unmount_fuse_path};
use state::FuseState;

/// How long a mount that stopped working waits before another try.
const MOUNT_RETRY_AFTER: Duration = Duration::from_secs(30);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct MountedDevice {
    device_name: String,
    mount_path: PathBuf,
    stop: Arc<AtomicBool>,
    fuse_state: Arc<Mutex<FuseState>>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// When the mount stopped working on its own: it failed to start, or
    /// something else unmounted it.
    died_at: Mutex<Option<Instant>>,
}

impl MountedDevice {
    fn retry_due(&self) -> bool {
        lock(&self.died_at).is_some_and(|at| at.elapsed() >= MOUNT_RETRY_AFTER)
    }

    fn is_dead(&self) -> bool {
        lock(&self.died_at).is_some()
    }

    fn invalidate_cache(&self) {
        lock(&self.fuse_state).invalidate_all();
    }

    fn stop_and_join(&self) {
        self.stop.store(true, Ordering::Release);
        unmount_fuse_path(&self.mount_path);
        if let Some(handle) = lock(&self.worker).take() {
            let _ = handle.join();
        }
        unmount_fuse_path(&self.mount_path);
    }
}

static MOUNTS: OnceLock<Mutex<HashMap<DeviceId, Arc<MountedDevice>>>> = OnceLock::new();
static LINUX_RECONCILING: Mutex<()> = Mutex::new(());
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
/// Whether each phone was connected when its link last changed. The link
/// also changes with every round-trip time update, which isn't worth a sync.
static LINK_ONLINE: Mutex<Option<HashMap<DeviceId, bool>>> = Mutex::new(None);

/// Whether a link change moved `device` between connected and not, noting where it is now.
fn online_changed(device: DeviceId, online: bool) -> bool {
    lock(&LINK_ONLINE).get_or_insert_with(HashMap::new).insert(device, online) != Some(online)
}

fn mounts() -> MutexGuard<'static, HashMap<DeviceId, Arc<MountedDevice>>> {
    let map = MOUNTS.get_or_init(|| Mutex::new(HashMap::new()));
    lock(map)
}

fn get_mounted_device(device: &DeviceId) -> Option<Arc<MountedDevice>> {
    mounts().get(device).cloned()
}

pub fn mounted_path_for(device: &DeviceId) -> Option<PathBuf> {
    get_mounted_device(device).filter(|m| !m.is_dead()).map(|m| m.mount_path.clone())
}

pub fn start() {
    SHUTTING_DOWN.store(false, Ordering::Release);
    drop(mounts());
    // Unsaved files from a run that didn't get to clean up.
    let _ = fs::remove_dir_all(core_host::host().data_dir.join("fuse-stage"));
    core_host::host().hub.subscribe(
        Changes::DEVICES | Changes::STATUS | Changes::CAPABILITIES | Changes::TOGGLES,
        || {
            sync();
            true
        },
    );
    sync();
}

pub fn sync() {
    if SHUTTING_DOWN.load(Ordering::Acquire) {
        return;
    }
    let host = core_host::host();
    let Some(node) = core_host::node() else { return };
    let ready = host.hub.read(|s| matches!(s.status, Some(CoreStatus::Ready { .. })));
    if !ready {
        return;
    }
    let devices = host.hub.read(|s| {
        s.devices
            .iter()
            .map(|d| (d.id, d.info.name.clone(), matches!(d.link, LinkState::Online { .. })))
            .collect::<Vec<_>>()
    });
    let mut folders = folder_names(devices.iter().map(|(id, name, _)| (*id, name.as_str())));
    let mut desired: Vec<DesiredMount> = Vec::new();
    let mut disabled: Vec<(DeviceId, String)> = Vec::new();
    for (id, name, online) in devices {
        // Not being able to read the setting isn't the setting being off: leave
        // the mount and its open files alone.
        let Ok(toggles) = node.device_toggles(id) else {
            tracing::debug!(device = %id.short(), "can't read storage permission; skipping this sync");
            return;
        };
        let enabled = toggles.into_iter().find(|(k, _)| *k == "storage").is_some_and(|(_, on)| on);
        let folder = folders.remove(&id).unwrap_or_else(|| sanitize_folder_name(&name));
        if enabled {
            desired.push(DesiredMount { device: id, name, folder, online });
        } else {
            disabled.push((id, folder));
        }
    }

    let _ = std::thread::Builder::new().name("storage-linux-reconcile".into()).spawn(move || {
        let _guard = lock(&LINUX_RECONCILING);
        reconcile(&desired, &disabled);
    });
}

struct DesiredMount {
    device: DeviceId,
    name: String,
    folder: String,
    online: bool,
}

fn reconcile(desired: &[DesiredMount], disabled: &[(DeviceId, String)]) {
    if SHUTTING_DOWN.load(Ordering::Acquire) {
        return;
    }
    let Some(base) = base_sync_dir() else { return };

    for (id, folder) in disabled {
        unmount_device(*id, Some(folder), true);
    }

    let desired_ids: HashSet<DeviceId> = desired.iter().map(|d| d.device).collect();
    let stale: Vec<DeviceId> = mounts().keys().filter(|id| !desired_ids.contains(id)).copied().collect();
    for id in stale {
        unmount_device(id, None, true);
    }

    for DesiredMount { device, name, folder, online } in desired {
        let mount_path = base.join(folder);
        let existing = get_mounted_device(device);
        if existing.as_ref().is_none_or(|m| m.retry_due()) {
            clear_stale_mount(&mount_path);
        }
        if let Err(e) = fs::create_dir_all(&mount_path) {
            tracing::warn!(error = %e, "can't create the phone storage folder");
            continue;
        }
        register_sidebar_bookmarks(&mount_path, name);

        if let Some(mounted) = existing {
            let unchanged = mounted.mount_path == mount_path && mounted.device_name == *name;
            if unchanged && !mounted.retry_due() {
                if *online {
                    mounted.invalidate_cache();
                }
                continue;
            }
            unmount_device(*device, None, !unchanged);
        }

        let stop = Arc::new(AtomicBool::new(false));
        let fuse_state = Arc::new(Mutex::new(FuseState::new(*device)));
        let mounted = Arc::new(MountedDevice {
            device_name: name.clone(),
            mount_path,
            stop,
            fuse_state,
            worker: Mutex::new(None),
            died_at: Mutex::new(None),
        });
        let worker_mount = Arc::clone(&mounted);
        if let Ok(handle) = std::thread::Builder::new()
            .name(format!("storage-fuse-{}", &device.to_string()[..8]))
            .spawn(move || mount_worker(&worker_mount))
        {
            *lock(&mounted.worker) = Some(handle);
            mounts().insert(*device, mounted);
        }
    }
}

fn unmount_device(device: DeviceId, fallback_folder: Option<&str>, remove_bookmarks: bool) {
    let removed = mounts().remove(&device);
    if let Some(mounted) = removed {
        mounted.stop_and_join();
        if remove_bookmarks {
            unregister_sidebar_bookmarks(&mounted.mount_path);
        }
    } else if remove_bookmarks
        && let Some(folder) = fallback_folder
        && let Some(base) = base_sync_dir()
    {
        let mount_path = base.join(folder);
        unregister_sidebar_bookmarks(&mount_path);
    }
}

pub fn on_event(event: &NodeEvent) {
    match event {
        NodeEvent::DeviceRemoved(device) => {
            let device = *device;
            let _ = std::thread::Builder::new().name("storage-linux-unpair".into()).spawn(move || {
                let _guard = lock(&LINUX_RECONCILING);
                unmount_device(device, None, true);
            });
        }
        NodeEvent::LinkChanged { device, link } => {
            if online_changed(*device, matches!(link, LinkState::Online { .. })) {
                sync();
            }
        }
        NodeEvent::DeviceAdded(_) | NodeEvent::PeerInfoChanged { .. } | NodeEvent::Capabilities(_) => {
            sync();
        }
        NodeEvent::StorageChanged { device, .. } => {
            if let Some(mounted) = get_mounted_device(device) {
                mounted.invalidate_cache();
            }
        }
        _ => {}
    }
}

pub fn shutdown() {
    SHUTTING_DOWN.store(true, Ordering::Release);
    let _guard = lock(&LINUX_RECONCILING);
    let active: Vec<Arc<MountedDevice>> = mounts().drain().map(|(_, v)| v).collect();
    for mounted in active {
        mounted.stop_and_join();
    }
}

pub fn unregister_all() {
    shutdown();
    edit_bookmarks(gtk_bookmarks_path(), |text| {
        let kept: Vec<&str> = text
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty() && !line.ends_with(" (G7 Link)"))
            .collect();
        if kept.is_empty() { String::new() } else { format!("{}\n", kept.join("\n")) }
    });
    edit_bookmarks(xbel_bookmarks_path(), |text| {
        remove_xbel_blocks_matching(text, |b| b.contains("id=\"g7link\"") || b.contains("(G7 Link)</title>"))
    });
    if let Some(base) = base_sync_dir() {
        let _ = fs::remove_dir(&base);
    }
}
