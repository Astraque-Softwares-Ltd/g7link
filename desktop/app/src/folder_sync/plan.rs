// SPDX-License-Identifier: GPL-3.0-or-later
//! What a pass has to copy and remove, worked out from both listings and what was last
//! synced, without touching either side.

use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{
    Baseline, FolderSyncRule, MODE_PC_TO_PHONE, MODE_PHONE_TO_PC, MODE_TWO_WAY, SyncAction, SyncEntry,
    is_in_folder, listing::Listing,
};

/// The longest name a file can have on Linux and Android.
pub(super) const MAX_NAME_BYTES: usize = 255;

/// `text`, or as much of its start as fits in `bytes`.
pub(super) fn shortened(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes)]
}

/// Formats a conflict-safe relative path by inserting
/// ` (conflict-<date_yyyymmdd>-<hostname>)` before the file extension. A name that would
/// get too long, also for the number a later copy gets, is shortened.
pub fn conflict_file_name(rel_path: &str, date_yyyymmdd: &str, hostname: &str) -> String {
    let clean_host: String =
        hostname.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(32).collect();
    let host = if clean_host.is_empty() { "PC" } else { &clean_host };
    let suffix = format!(" (conflict-{date_yyyymmdd}-{host})");

    let (dir_prefix, file_name) = match rel_path.rfind('/') {
        Some(idx) => (&rel_path[..=idx], &rel_path[idx + 1..]),
        None => ("", rel_path),
    };

    let room = MAX_NAME_BYTES - suffix.len() - " 100".len();
    // When it has to be cut, a lot of text after a dot is no extension.
    let is_ext = |ext_len: usize| file_name.len() <= room || ext_len <= 32;
    let (stem, ext) = match file_name.rfind('.') {
        Some(dot) if dot > 0 && is_ext(file_name.len() - dot) => file_name.split_at(dot),
        _ => (file_name, ""),
    };
    let stem = shortened(stem, room - ext.len());
    format!("{dir_prefix}{stem}{suffix}{ext}")
}

fn current_date_yyyymmdd() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    // Civil date from Unix days (Howard Hinnant's algorithm).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}{m:02}{d:02}")
}

fn matches_state(entry: &SyncEntry, state: (u64, i64)) -> bool {
    entry.size == state.0 && (entry.modified_ms - state.1).abs() <= 2_000
}

/// What should leave the PC because it's gone from the phone. Only a file we
/// synced before and that nobody has changed on the PC since, so nothing that's
/// only ever been on the PC is touched. An empty phone folder removes nothing: a
/// missing folder or storage permission looks the same as one emptied on purpose.
pub fn plan_removals(
    phone_files: &[SyncEntry],
    pc_files: &[SyncEntry],
    last_synced: &HashMap<String, (u64, i64)>,
) -> Vec<String> {
    if phone_files.is_empty() {
        return Vec::new();
    }
    pc_files
        .iter()
        .filter(|pc| !phone_files.iter().any(|ph| ph.rel_path == pc.rel_path))
        .filter(|pc| last_synced.get(&pc.rel_path).is_some_and(|base| matches_state(pc, *base)))
        .map(|pc| pc.rel_path.clone())
        .collect()
}

/// Most of a folder vanishing at once looks like a moved or missing folder rather
/// than someone deleting files, so a pass past this size and share removes nothing.
pub(super) const MANY_REMOVALS: usize = 10;

pub(super) fn too_many_removals(removals: usize, synced: usize) -> bool {
    removals > MANY_REMOVALS && removals * 2 > synced
}

/// Both ways: what should leave the PC, and what should leave the phone. Each is a
/// file synced before, gone from one side and unchanged on the other. A file changed
/// since is copied back instead. See [`plan_removals`] for why an empty side removes nothing.
pub fn plan_two_way_removals(
    phone_files: &[SyncEntry],
    pc_files: &[SyncEntry],
    last_synced: &HashMap<String, (u64, i64)>,
) -> (Vec<String>, Vec<String>) {
    let from_pc = plan_removals(phone_files, pc_files, last_synced);
    let from_phone = plan_removals(pc_files, phone_files, last_synced);
    if too_many_removals(from_pc.len() + from_phone.len(), last_synced.len()) {
        return (Vec::new(), Vec::new());
    }
    (from_pc, from_phone)
}

/// Pure reconciliation planner for the one-way ([`MODE_PHONE_TO_PC`],
/// [`MODE_PC_TO_PHONE`]) and two-way ([`MODE_TWO_WAY`]) modes.
pub fn plan_two_way_sync(
    phone_files: &[SyncEntry],
    pc_files: &[SyncEntry],
    last_synced: &HashMap<String, (u64, i64)>,
    mode: &str,
    pc_hostname: &str,
) -> Vec<SyncAction> {
    plan_two_way_sync_with_date(
        phone_files,
        pc_files,
        last_synced,
        mode,
        pc_hostname,
        &current_date_yyyymmdd(),
    )
}

pub fn plan_two_way_sync_with_date(
    phone_files: &[SyncEntry],
    pc_files: &[SyncEntry],
    last_synced: &HashMap<String, (u64, i64)>,
    mode: &str,
    pc_hostname: &str,
    date_yyyymmdd: &str,
) -> Vec<SyncAction> {
    let phone_map: HashMap<&str, &SyncEntry> = phone_files.iter().map(|e| (e.rel_path.as_str(), e)).collect();
    let pc_map: HashMap<&str, &SyncEntry> = pc_files.iter().map(|e| (e.rel_path.as_str(), e)).collect();

    let mut actions = Vec::new();

    if mode == MODE_PC_TO_PHONE {
        for pc in pc_files {
            let changed = match phone_map.get(pc.rel_path.as_str()) {
                None => true,
                Some(ph) => {
                    pc.size != ph.size
                        || pc.modified_ms > ph.modified_ms + 2_000
                        // Same size, and older than the phone's copy: an edit
                        // with an old timestamp still counts.
                        || last_synced.get(&pc.rel_path).is_some_and(|base| !matches_state(pc, *base))
                }
            };
            if changed {
                actions.push(SyncAction::PushToPhone { rel_path: pc.rel_path.clone() });
            }
        }
        return actions;
    }

    if mode == MODE_PHONE_TO_PC {
        for ph in phone_files {
            match pc_map.get(ph.rel_path.as_str()) {
                None => actions.push(SyncAction::PullToPc { rel_path: ph.rel_path.clone() }),
                Some(pc) => {
                    let same = ph.size == pc.size && (ph.modified_ms - pc.modified_ms).abs() <= 2_000;
                    if !same && (ph.size != pc.size || ph.modified_ms > pc.modified_ms + 2_000) {
                        actions.push(SyncAction::PullToPc { rel_path: ph.rel_path.clone() });
                    }
                }
            }
        }
        return actions;
    }

    // Two-way mode:
    for ph in phone_files {
        match pc_map.get(ph.rel_path.as_str()) {
            None => {
                actions.push(SyncAction::PullToPc { rel_path: ph.rel_path.clone() });
            }
            Some(pc) => {
                if ph.size == pc.size && (ph.modified_ms - pc.modified_ms).abs() <= 2_000 {
                    continue;
                }
                match last_synced.get(&ph.rel_path).copied() {
                    Some(base) => {
                        let phone_changed = !matches_state(ph, base);
                        let pc_changed = !matches_state(pc, base);
                        match (phone_changed, pc_changed) {
                            (true, false) => {
                                actions.push(SyncAction::PullToPc { rel_path: ph.rel_path.clone() });
                            }
                            (false, true) => {
                                actions.push(SyncAction::PushToPhone { rel_path: ph.rel_path.clone() });
                            }
                            (true, true) => {
                                let conflict_rel_path =
                                    conflict_file_name(&ph.rel_path, date_yyyymmdd, pc_hostname);
                                actions.push(SyncAction::ConflictRenamePcAndPull {
                                    rel_path: ph.rel_path.clone(),
                                    conflict_rel_path,
                                });
                            }
                            (false, false) => {}
                        }
                    }
                    None => {
                        if ph.size != pc.size {
                            let conflict_rel_path =
                                conflict_file_name(&ph.rel_path, date_yyyymmdd, pc_hostname);
                            actions.push(SyncAction::ConflictRenamePcAndPull {
                                rel_path: ph.rel_path.clone(),
                                conflict_rel_path,
                            });
                        } else if ph.modified_ms > pc.modified_ms + 2_000 {
                            actions.push(SyncAction::PullToPc { rel_path: ph.rel_path.clone() });
                        } else if pc.modified_ms > ph.modified_ms + 2_000 {
                            actions.push(SyncAction::PushToPhone { rel_path: ph.rel_path.clone() });
                        }
                    }
                }
            }
        }
    }

    for pc in pc_files {
        if !phone_map.contains_key(pc.rel_path.as_str()) {
            actions.push(SyncAction::PushToPhone { rel_path: pc.rel_path.clone() });
        }
    }

    actions
}

/// What a pass has to do.
#[derive(Debug, Default)]
pub(super) struct PassPlan {
    pub(super) actions: Vec<SyncAction>,
    /// What leaves the PC.
    pub(super) removals: Vec<String>,
    /// What leaves the phone.
    pub(super) phone_removals: Vec<String>,
    /// What's synced now. Each copy and removal that works still has to be added.
    pub(super) baseline: Baseline,
    /// Something was [`UNKNOWN`], so `baseline` has to be saved before anything is copied.
    /// If only some of the files got back into a folder that lost them, an older one would
    /// have the next pass remove the others.
    pub(super) starts_over: bool,
    /// What each side had, with its size and date. Only that may be replaced.
    pub(super) phone_files: HashMap<String, (u64, i64)>,
    pub(super) pc_files: HashMap<String, (u64, i64)>,
}

impl PassPlan {
    pub(super) fn removes_files(&self) -> bool {
        !(self.removals.is_empty() && self.phone_removals.is_empty())
    }

    /// Leaves for a later pass what was to be removed. It isn't copied back until then.
    pub(super) fn hold_removals(&mut self) {
        self.removals.clear();
        self.phone_removals.clear();
    }
}

/// Stands in a baseline for a size and date that no longer say anything. No file has
/// them, so this one is neither taken for deleted nor replaced without keeping a copy.
pub(super) const UNKNOWN: (u64, i64) = (u64::MAX, 0);

fn sizes_and_dates(files: &[SyncEntry]) -> HashMap<String, (u64, i64)> {
    files.iter().map(|file| (file.rel_path.clone(), (file.size, file.modified_ms))).collect()
}

/// Plans a pass of `rule` from both listings and what it last synced. A file that one
/// of them can't tell about is left as it is on both sides, and as last synced.
///
/// Both ways, an unmounted disk mustn't look like deleted files. It leaves behind an
/// empty folder, or whatever it was mounted over. So when a folder is on another disk
/// than at the last pass (it's in `moved`), what isn't in it as it was synced becomes
/// [`UNKNOWN`]. At the first pass since the app started, when `moved` is `None`,
/// everything does if the PC has none of it left, and so does what was in a folder that
/// is still there with nothing in it. One that was deleted isn't there.
pub(super) fn plan_pass(
    rule: &FolderSyncRule,
    mut phone: Listing,
    mut pc: Listing,
    mut last_synced: Baseline,
    moved: Option<&[String]>,
    pc_hostname: &str,
) -> PassPlan {
    let two_way = rule.mode == MODE_TWO_WAY;
    let pc_now = sizes_and_dates(&pc.files);
    let emptied = phone.files.is_empty()
        || pc.files.is_empty()
        || (moved.is_none() && !last_synced.keys().any(|rel| pc_now.contains_key(rel)));
    if two_way {
        let unmounted: &[String] = if moved.is_none() { &pc.empty_folders } else { &[] };
        let moved = moved.unwrap_or_default();
        for (rel, synced) in &mut last_synced {
            let is_in = |folders: &[String]| folders.iter().any(|folder| is_in_folder(rel, folder));
            let is_same =
                || pc.files.iter().any(|file| file.rel_path == *rel && matches_state(file, *synced));
            if (is_in(moved) && !is_same())
                || ((emptied || is_in(unmounted)) && phone.tells_about(rel) && pc.tells_about(rel))
            {
                *synced = UNKNOWN;
            }
        }
    }
    let starts_over = last_synced.values().any(|synced| *synced == UNKNOWN);
    let (last_synced, left_alone): (Baseline, Baseline) =
        last_synced.into_iter().partition(|(rel, _)| phone.tells_about(rel) && pc.tells_about(rel));

    // Only what's in `last_synced` is ever removed, so nothing that was left alone.
    let (removals, phone_removals) = if !rule.remove_deleted {
        (Vec::new(), Vec::new())
    } else if two_way {
        plan_two_way_removals(&phone.files, &pc.files, &last_synced)
    } else if rule.mode == MODE_PHONE_TO_PC {
        let removals = plan_removals(&phone.files, &pc.files, &last_synced);
        if too_many_removals(removals.len(), last_synced.len()) {
            (Vec::new(), Vec::new())
        } else {
            (removals, Vec::new())
        }
    } else {
        (Vec::new(), Vec::new())
    };
    pc.files.retain(|file| phone.tells_about(&file.rel_path));
    phone.files.retain(|file| pc.tells_about(&file.rel_path));
    let (phone_files, pc_files) = (phone.files, pc.files);
    let actions = plan_two_way_sync(&phone_files, &pc_files, &last_synced, &rule.mode, pc_hostname);
    // What's being removed isn't copied back from the side it's leaving.
    let actions: Vec<SyncAction> = actions
        .into_iter()
        .filter(|action| match action {
            SyncAction::PullToPc { rel_path } => !phone_removals.contains(rel_path),
            SyncAction::PushToPhone { rel_path } => !removals.contains(rel_path),
            SyncAction::ConflictRenamePcAndPull { .. } => true,
        })
        .collect();
    let mut updated_baseline = last_synced;
    updated_baseline.retain(|rel, _| {
        phone_files.iter().any(|e| e.rel_path == *rel) || pc_files.iter().any(|e| e.rel_path == *rel)
    });
    for ph in &phone_files {
        if pc_files.iter().any(|pc| {
            pc.rel_path == ph.rel_path
                && pc.size == ph.size
                && (pc.modified_ms - ph.modified_ms).abs() <= 2_000
        }) {
            updated_baseline.insert(ph.rel_path.clone(), (ph.size, ph.modified_ms));
        }
    }
    updated_baseline.extend(left_alone);

    let mut plan = PassPlan {
        actions,
        removals,
        phone_removals,
        baseline: updated_baseline,
        starts_over,
        phone_files: sizes_and_dates(&phone_files),
        pc_files: pc_now,
    };
    // Removals wait for a phone that answers about all of its folders.
    if phone.out_of_reach {
        plan.hold_removals();
    }
    plan
}
