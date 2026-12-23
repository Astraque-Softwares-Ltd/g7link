// SPDX-License-Identifier: GPL-3.0-or-later
//! Folder Sync (§3.6 P2): one-way (Phone → PC) and two-way folder
//! synchronization over the G7 Link storage service (`storage.list`,
//! `storage.read`, `storage.write`), with conflict-safe renaming so neither
//! side's edits are ever lost.

mod baselines;
mod listing;
mod pc_watch;
mod plan;
mod receive;
mod sched;
mod send;
#[cfg(test)]
mod tests;
mod turns;

use crate::i18n::tr;
use std::{collections::HashMap, path::PathBuf, sync::OnceLock, time::Duration};

use g7link_core::{ConnectionPath, DeviceId, LinkState, Node};
use serde::{Deserialize, Serialize};

use crate::{atomic_file, core_host, settings, state::Changes};

use baselines::{Baselines, warn_unsaved};
use listing::{Listing, join_phone_path, list_phone_entries, make_pc_folder, read_pc_entries, warn_unread};
use pc_watch::PcWatch;
use plan::{PassPlan, plan_pass};
use receive::{check_planned, pull_phone_file_streaming, warn_kept};
pub use sched::on_event;
use sched::{PassOutcome, Why, scheduler};
use send::{push_to_phone, remove_from_phone};
pub use turns::is_syncing_now;
use turns::{SyncingNow, Turn};

/// User-configured folder synchronization rule persisted in `settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSyncRule {
    pub id: String,
    pub phone_id: String,
    /// Relative path on the phone (e.g. `"DCIM/Camera"` or `"Download"`).
    pub phone_folder: String,
    /// Absolute path on this PC (e.g. `"C:\\Users\\Alice\\Pictures\\Phone"`).
    pub pc_folder: String,
    /// [`MODE_PHONE_TO_PC`], [`MODE_PC_TO_PHONE`] or [`MODE_TWO_WAY`].
    pub mode: String,
    pub enabled: bool,
    /// A synced file removed on the side it's copied from also leaves the other: the
    /// PC's goes to the Recycle Bin, the phone's to its trash where Android has one.
    /// Not for PC to phone.
    #[serde(default)]
    pub remove_deleted: bool,
}

pub const MODE_PHONE_TO_PC: &str = "one_way_phone_to_pc";
pub const MODE_PC_TO_PHONE: &str = "one_way_pc_to_phone";
pub const MODE_TWO_WAY: &str = "two_way";

/// Metadata for a single file compared during folder synchronization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncEntry {
    pub rel_path: String,
    pub size: u64,
    pub modified_ms: i64,
}

/// Reconciliation action produced by [`plan_two_way_sync`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncAction {
    PullToPc { rel_path: String },
    PushToPhone { rel_path: String },
    ConflictRenamePcAndPull { rel_path: String, conflict_rel_path: String },
}

/// Each file last synced, with its size and date then.
type Baseline = HashMap<String, (u64, i64)>;
type RuleBaselineMap = HashMap<String, Baseline>;

static LAST_SYNCED: OnceLock<Baselines> = OnceLock::new();

/// A phone folder as typed or picked (`DCIM/Camera`, `/Download/`,
/// `Documents\Notes`), relative to the phone's storage and tidied; `None`
/// for an empty path or one that climbs out with `..`.
pub fn phone_folder_path(raw: &str) -> Option<String> {
    let parts: Vec<&str> =
        raw.split(['/', '\\']).map(str::trim).filter(|p| !p.is_empty() && *p != ".").collect();
    (!parts.is_empty() && !parts.contains(&"..")).then(|| parts.join("/"))
}

/// Where `phone_folder` could go on this PC: photos and screenshots in
/// Pictures, music in Music, videos in Videos, anything else in Documents,
/// each in a "Phone <name>" folder.
pub fn suggested_pc_folder(phone_folder: &str) -> Option<PathBuf> {
    let path = phone_folder_path(phone_folder)?;
    let lower = path.to_ascii_lowercase();
    let name = path.rsplit('/').next().unwrap_or(&path);
    let base = if lower.starts_with("dcim") || lower.starts_with("pictures") {
        dirs::picture_dir()
    } else if lower.starts_with("music") {
        dirs::audio_dir()
    } else if lower.starts_with("movies") {
        dirs::video_dir()
    } else {
        dirs::document_dir()
    }?;
    Some(base.join(format!("Phone {name}")))
}

/// Whether `path` is `folder` or below it. An empty `folder` is the one everything is in.
fn is_in_folder(path: &str, folder: &str) -> bool {
    let folder = folder.trim_matches('/');
    folder.is_empty()
        || path.strip_prefix(folder).is_some_and(|below| below.is_empty() || below.starts_with('/'))
}

/// Drops what a removed rule last synced.
pub fn forget_rule(rule_id: &str) {
    baselines().forget(rule_id);
    save_baselines(rule_id);
}

fn baselines() -> &'static Baselines {
    LAST_SYNCED.get_or_init(|| Baselines::new(atomic_file::read_json(&baselines_path())))
}

fn baselines_path() -> PathBuf {
    core_host::host().data_dir.join("folder-sync-state.json")
}

/// Kept across restarts, so a file removed while the app was closed is still
/// recognised as removed rather than as one that was never synced. Whether that worked.
fn save_baselines(rule_id: &str) -> bool {
    baselines().save(&baselines_path()).inspect_err(|error| warn_unsaved(rule_id, error)).is_ok()
}

/// Whether a sync may use this connection. The relay and Tailscale are held
/// back (over Tailscale the phone is away from this network, likely on
/// mobile data); a USB cable and the local network cost no data.
fn link_allows_sync(link: &LinkState, wifi_only: bool) -> bool {
    !(wifi_only
        && matches!(link, LinkState::Online { path: ConnectionPath::Relay | ConnectionPath::Tailscale, .. }))
}

/// Whether "Sync on Wi-Fi only" lets `device` sync right now. An offline phone
/// counts as allowed: that fails on its own and is reported as it always was.
pub fn sync_allowed(device: DeviceId) -> bool {
    let wifi_only = settings::sync_wifi_only();
    core_host::host().hub.read(|s| {
        s.devices.iter().find(|d| d.id == device).is_none_or(|d| link_allows_sync(&d.link, wifi_only))
    })
}

/// What one [`sync_now`] pass did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncReport {
    /// Files copied either way.
    pub copied: usize,
    /// Files moved to the Recycle Bin because they're gone from the phone.
    pub removed: usize,
    /// Rules whose phone said no: its "browse this phone's storage" switch
    /// for this PC is off.
    pub refused: usize,
    /// Rules whose phone folder couldn't be read for another reason.
    pub unreadable: usize,
    /// Rules whose folder on this PC couldn't be opened.
    pub pc_unreadable: usize,
    /// Rules that stopped, or removed nothing yet, because what was last synced couldn't be saved.
    pub unsaved: usize,
    /// Rules held back or cut short by "Sync on Wi-Fi only".
    pub held_back: usize,
}

/// Runs all enabled [`FolderSyncRule`]s once against `node`.
pub async fn sync_now(node: &Node) -> SyncReport {
    let mut report = SyncReport::default();
    let rules = settings::folder_sync_rules();
    if rules.is_empty() {
        return report;
    }
    let pc_hostname = pc_hostname();
    let mut busy = Vec::new();
    for rule in rules.into_iter().filter(|r| r.enabled) {
        match Turn::try_take(&rule.id) {
            Some(turn) => {
                sync_rule(node, &rule, &pc_hostname, &mut report, None, turn).await;
            }
            None => busy.push(rule),
        }
    }
    // Last, so the pass each of them has right now holds up no other rule.
    for rule in busy {
        let turn = Turn::wait(&rule.id).await;
        sync_rule(node, &rule, &pc_hostname, &mut report, None, turn).await;
    }
    report
}

fn pc_hostname() -> String {
    hostname::get().ok().and_then(|h| h.into_string().ok()).unwrap_or_else(|| "PC".into())
}

/// One whole pass of `rule`: lists both sides, then copies and removes what the
/// listings and the last synced state say. `pc_watch` is set on the PC folder first.
async fn sync_rule(
    node: &Node,
    rule: &FolderSyncRule,
    pc_hostname: &str,
    report: &mut SyncReport,
    pc_watch: Option<&PcWatch>,
    _turn: Turn,
) -> PassOutcome {
    // It may have been changed, turned off or removed while it waited for its turn.
    if !settings::folder_sync_rules().contains(rule) {
        return PassOutcome::CUT_SHORT;
    }
    let Ok(peer) = rule.phone_id.parse::<DeviceId>() else {
        return PassOutcome::CUT_SHORT;
    };
    if !sync_allowed(peer) {
        report.held_back += 1;
        return PassOutcome::CUT_SHORT;
    }
    let pc_dir = PathBuf::from(&rule.pc_folder);
    if let Err(error) = make_pc_folder(&pc_dir, !baselines().get(&rule.id).is_empty()) {
        let mut pc = Listing::default();
        pc.cannot_read("", error);
        warn_unread(&rule.id, "PC", &pc);
        report.pc_unreadable += 1;
        return PassOutcome::CUT_SHORT;
    }
    let (phone, phone_dirs) = match list_phone_entries(node, peer, rule.phone_folder.trim_matches('/')).await
    {
        Ok(listed) => listed,
        Err(g7link_core::Error::Denied) => {
            report.refused += 1;
            return PassOutcome::CUT_SHORT;
        }
        Err(err) => {
            tracing::debug!(rule = %rule.id, %err, "can't list the phone folder");
            report.unreadable += 1;
            return PassOutcome::CUT_SHORT;
        }
    };
    // Watched before it's read, so a change from here on asks for another pass.
    let pc_watched = match pc_watch {
        Some(watch) => Some(watch.cover(&pc_dir).await),
        None => None,
    };
    let read = tokio::task::spawn_blocking({
        let pc_dir = pc_dir.clone();
        move || read_pc_entries(&pc_dir)
    });
    let Ok(pc) = read.await else {
        return PassOutcome::CUT_SHORT;
    };
    warn_unread(&rule.id, "phone", &phone);
    warn_unread(&rule.id, "PC", &pc);
    if pc.is_unread("") {
        report.pc_unreadable += 1;
    }
    let read_all = phone.unread.is_empty() && pc.unread.is_empty();

    let moved = baselines().moved(&rule.id, &pc);
    let last_synced = baselines().get(&rule.id);
    let mut plan = plan_pass(rule, phone, pc, last_synced, moved.as_deref(), pc_hostname);
    let removes_files = plan.removes_files();
    let found_work = removes_files || !plan.actions.is_empty();
    if let Err(error) = baselines().prepare(&rule.id, &mut plan, &baselines_path()) {
        warn_unsaved(&rule.id, &error);
        report.unsaved += 1;
        return PassOutcome::CUT_SHORT;
    }
    if removes_files && !plan.removes_files() {
        report.unsaved += 1;
    }
    let PassPlan { actions, removals, phone_removals, phone_files, pc_files, .. } = plan;
    let mut updated_baseline = plan.baseline;

    for action in actions {
        if !sync_allowed(peer) {
            report.held_back += 1;
            break;
        }
        let (rel_path, keep_as) = match action {
            SyncAction::PullToPc { rel_path } => (rel_path, None),
            SyncAction::ConflictRenamePcAndPull { rel_path, conflict_rel_path } => {
                (rel_path, Some(conflict_rel_path))
            }
            SyncAction::PushToPhone { rel_path } => {
                let planned = phone_files.get(&rel_path).copied();
                if let Some(synced) = push_to_phone(node, peer, rule, &rel_path, planned).await {
                    updated_baseline.insert(rel_path, synced);
                    report.copied += 1;
                }
                continue;
            }
        };
        let remote = join_phone_path(&rule.phone_folder, &rel_path);
        let planned = pc_files.get(&rel_path).copied();
        match pull_phone_file_streaming(node, peer, remote, &pc_dir, &rel_path, planned, keep_as).await {
            Ok(Some(synced)) => {
                updated_baseline.insert(rel_path, synced);
                report.copied += 1;
            }
            Ok(None) => {}
            // Its baseline stays too, so the next pass finds the same as this one.
            Err(error) => warn_kept(&rule.id, &error),
        }
    }

    for rel_path in removals {
        let (path, planned) = (pc_dir.join(&rel_path), pc_files.get(&rel_path).copied());
        let recycled = tokio::task::spawn_blocking(move || {
            check_planned(&path, planned).map(|()| crate::sys::shell::recycle_file(&path))
        });
        match recycled.await {
            Ok(Ok(Ok(()))) => {
                updated_baseline.remove(&rel_path);
                report.removed += 1;
            }
            Ok(Ok(Err(reason))) => tracing::warn!(reason, "can't remove a synced file"),
            Ok(Err(changed)) => warn_kept(&rule.id, &changed),
            Err(error) => tracing::warn!(%error, "can't remove a synced file"),
        }
    }

    for rel_path in phone_removals {
        let planned = phone_files.get(&rel_path).copied();
        match remove_from_phone(node, peer, rule, &rel_path, planned).await {
            Ok(true) => {
                updated_baseline.remove(&rel_path);
                report.removed += 1;
            }
            // The next pass finds what became of it.
            Ok(false) => {}
            Err(error) => tracing::warn!(%error, "can't remove a synced file on the phone"),
        }
    }

    baselines().set(&rule.id, updated_baseline);
    let saved = save_baselines(&rule.id);
    PassOutcome { clean: read_all && saved && !found_work, found_work, phone_dirs, pc_watched }
}

/// Triggers an immediate folder sync pass on the core runtime, unless one waits or runs.
/// The page shows [`is_syncing_now`] until the message at the end.
pub fn trigger_sync_now() {
    let Some(syncing) = SyncingNow::start() else { return };
    core_host::host().hub.changed(Changes::PREFS);
    core_host::spawn(async move {
        if let Some(node) = core_host::node() {
            scheduler().extra_passes_start();
            let report = sync_now(&node).await;
            scheduler().extra_passes_end();
            crate::bridge::app::show_message(sync_message(&report));
        }
        drop(syncing);
        core_host::host().hub.changed(Changes::PREFS);
    });
}

/// What "Sync now" says at the end.
fn sync_message(report: &SyncReport) -> String {
    // A refusal comes first: it's the one the user has to act on, on the phone.
    if report.refused > 0 {
        tr!("FolderSync", "The phone hasn't let this PC into its files yet. Allow it on the phone.")
    } else if report.held_back > 0 {
        tr!("FolderSync", "Waiting for Wi-Fi. Sync on Wi-Fi only is on, and the phone is away.")
    } else if report.unsaved > 0 {
        // Also when other files were copied: these need something done about them.
        tr!(
            "FolderSync",
            "Couldn't save on this PC, so not everything was synced. Check that the disk isn't full."
        )
    } else if report.copied + report.removed > 0 {
        tr!("FolderSync", "Synced %1 file(s).", report.copied + report.removed)
    } else if report.unreadable > 0 {
        tr!("FolderSync", "Couldn't read the folder on the phone. Check that it's connected.")
    } else if report.pc_unreadable > 0 {
        tr!("FolderSync", "Couldn't open the folder on this PC. Check that its disk is connected.")
    } else {
        tr!("FolderSync", "Folders are up to date.")
    }
}

/// Starts a periodic background task that runs enabled folder sync rules.
pub fn start_poller() {
    core_host::spawn(async {
        let mut pc_watches = HashMap::new();
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            if let Some(node) = core_host::node() {
                sync_due(&node, &mut pc_watches).await;
            }
        }
    });
}

/// One tick: a pass for each rule that needs one, just as [`sync_now`] runs it.
async fn sync_due(node: &Node, pc_watches: &mut HashMap<String, PcWatch>) {
    let rules = settings::folder_sync_rules();
    pc_watches.retain(|id, _| rules.iter().any(|r| r.enabled && r.id == *id));
    let due = {
        let mut sched = scheduler();
        for (rule_id, _) in pc_watches.iter().filter(|(_, watch)| watch.take_changed()) {
            sched.pc_changed(rule_id);
        }
        sched.tick(&rules)
    };
    if due.is_empty() {
        return;
    }
    let pc_hostname = pc_hostname();
    let mut report = SyncReport::default();
    for (rule, why) in due {
        let pc_watch = if matches!(why, Why::EveryTick | Why::NoNoticeYet) {
            // It has a pass each time whatever changes, so there's nothing to watch for.
            pc_watches.remove(&rule.id);
            None
        } else {
            Some(&*pc_watches.entry(rule.id.clone()).or_insert_with(PcWatch::open))
        };
        let outcome = match Turn::try_take(&rule.id) {
            Some(turn) => sync_rule(node, &rule, &pc_hostname, &mut report, pc_watch, turn).await,
            // "Sync now" is at it. The next tick has another try.
            None => PassOutcome::CUT_SHORT,
        };
        scheduler().after_pass(&rule.id, why, &outcome);
    }
}
