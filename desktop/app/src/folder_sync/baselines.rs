// SPDX-License-Identifier: GPL-3.0-or-later
//! What each rule last synced, kept in memory and in a file.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{Baseline, RuleBaselineMap, is_in_folder, listing::Listing, plan::PassPlan};
use crate::atomic_file;

/// The file is written only when it's behind. It has to catch up by itself, as when
/// every pass wrote it: after a restart, an old one makes a file that was removed look
/// new, or one that was put back look removed.
#[derive(Debug, Default)]
pub struct Baselines {
    rules: Mutex<RuleBaselineMap>,
    /// The file may not hold what `rules` does: something changed, or a write failed.
    unsaved: AtomicBool,
    /// Held while writing, so an older copy never replaces a newer one.
    saving: Mutex<()>,
    /// The disk each rule's PC folders were last seen on, while the app runs.
    disks: Mutex<HashMap<String, HashMap<String, u64>>>,
}

impl Baselines {
    /// `rules` as the file holds them.
    pub fn new(rules: RuleBaselineMap) -> Self {
        Self { rules: Mutex::new(rules), ..Self::default() }
    }

    fn rules(&self) -> MutexGuard<'_, RuleBaselineMap> {
        self.rules.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn disks(&self) -> MutexGuard<'_, HashMap<String, HashMap<String, u64>>> {
        self.disks.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, rule_id: &str) -> Baseline {
        self.rules().get(rule_id).cloned().unwrap_or_default()
    }

    pub fn set(&self, rule_id: &str, baseline: Baseline) {
        let mut rules = self.rules();
        if rules.get(rule_id) != Some(&baseline) {
            rules.insert(rule_id.to_owned(), baseline);
            self.unsaved.store(true, Ordering::SeqCst);
        }
    }

    pub fn forget(&self, rule_id: &str) {
        self.disks().remove(rule_id);
        if self.rules().remove(rule_id).is_some() {
            self.unsaved.store(true, Ordering::SeqCst);
        }
    }

    /// The folders in `pc` that are on another disk than when they were last seen, or
    /// that went away with the one mounted there; `None` the first time since the app
    /// started.
    pub fn moved(&self, rule_id: &str, pc: &Listing) -> Option<Vec<String>> {
        let mut disks = self.disks();
        let Some(seen) = disks.get_mut(rule_id) else {
            if !pc.folders.is_empty() {
                let mut seen = pc.folders.clone();
                note_unread(&mut seen, pc);
                disks.insert(rule_id.to_owned(), seen);
            }
            return None;
        };
        let moved: Vec<String> = seen
            .iter()
            .filter(|(folder, disk)| match pc.folders.get(*folder) {
                Some(now) => now != *disk,
                // A folder can't be deleted while a disk is mounted there.
                None => {
                    let above = folder.rsplit_once('/').map_or("", |(above, _)| above);
                    !pc.is_unread(folder) && seen.get(above).is_some_and(|above| above != *disk)
                }
            })
            .map(|(folder, _)| folder.clone())
            .collect();
        seen.retain(|folder, _| !moved.iter().any(|place| is_in_folder(folder, place)));
        seen.extend(pc.folders.clone());
        note_unread(seen, pc);
        Some(moved)
    }

    /// Gets `plan` ready to be carried out. While `path` can't be written, a restart would
    /// bring back an older baseline, so nothing is removed until it can be. An error means
    /// that nothing may be copied either.
    pub(super) fn prepare(&self, rule_id: &str, plan: &mut PassPlan, path: &Path) -> std::io::Result<()> {
        let saved = self.save(path);
        if saved.is_err() {
            plan.hold_removals();
        }
        if plan.starts_over {
            self.set(rule_id, plan.baseline.clone());
            return self.save(path);
        }
        if let Err(error) = saved {
            warn_unsaved(rule_id, &error);
        }
        Ok(())
    }

    /// Writes `path` if it's behind or gone. A write that fails is tried again next time.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        // Cleared before the copy is made, so a change after that is still unsaved.
        if !self.unsaved.swap(false, Ordering::SeqCst) && path.exists() {
            return Ok(());
        }
        let rules = self.rules().clone();
        atomic_file::write_json(path, &rules).inspect_err(|_| self.unsaved.store(true, Ordering::SeqCst))
    }
}

/// Says that what was last synced can't be saved, once for each rule while the app runs.
pub(super) fn warn_unsaved(rule_id: &str, error: &std::io::Error) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).insert(rule_id.to_owned()) {
        tracing::warn!(
            rule = rule_id,
            %error,
            "can't save what folder sync last synced; nothing is removed until that works"
        );
    }
}

/// What couldn't be read yet is on no disk, so it has moved once it can be. Its disk may
/// have gone in the meantime.
fn note_unread(seen: &mut HashMap<String, u64>, pc: &Listing) {
    for place in &pc.unread {
        seen.entry(place.clone()).or_insert(0);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::super::SyncAction;
    use super::*;

    fn synced(files: &[(&str, u64)]) -> Baseline {
        files.iter().map(|(name, size)| ((*name).to_owned(), (*size, 1_000))).collect()
    }

    fn on_disk(path: &Path) -> RuleBaselineMap {
        atomic_file::read_json(path)
    }

    /// Each write puts a new file in the old one's place.
    fn file_id(path: &Path) -> u64 {
        std::fs::metadata(path).unwrap().ino()
    }

    #[test]
    fn a_pass_that_changes_nothing_does_not_write_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let baselines = Baselines::default();
        baselines.set("camera", synced(&[("a.jpg", 1)]));
        baselines.save(&path).unwrap();
        let first = file_id(&path);

        baselines.set("camera", synced(&[("a.jpg", 1)]));
        baselines.save(&path).unwrap();
        assert_eq!(file_id(&path), first);

        baselines.set("camera", synced(&[("a.jpg", 1), ("b.jpg", 2)]));
        baselines.save(&path).unwrap();
        assert_ne!(file_id(&path), first);
        assert_eq!(on_disk(&path)["camera"], synced(&[("a.jpg", 1), ("b.jpg", 2)]));
        assert_eq!(baselines.get("camera"), on_disk(&path)["camera"]);
    }

    #[test]
    fn a_failed_write_is_made_up_for_by_the_next_pass() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("not yet");
        let path = folder.join("state.json");
        let baselines = Baselines::default();
        baselines.set("camera", synced(&[("a.jpg", 1)]));
        assert!(baselines.save(&path).is_err());
        assert!(!path.exists());

        std::fs::create_dir(&folder).unwrap();
        baselines.set("camera", synced(&[("a.jpg", 1)]));
        baselines.save(&path).unwrap();
        assert_eq!(on_disk(&path)["camera"], synced(&[("a.jpg", 1)]));
    }

    fn plan(starts_over: bool) -> PassPlan {
        let pull = |rel_path: &str| SyncAction::PullToPc { rel_path: rel_path.to_owned() };
        PassPlan {
            actions: vec![pull("a.jpg")],
            removals: vec!["b.jpg".to_owned()],
            phone_removals: vec!["c.jpg".to_owned()],
            baseline: synced(&[("b.jpg", 1), ("c.jpg", 1)]),
            starts_over,
            ..PassPlan::default()
        }
    }

    #[test]
    fn nothing_is_removed_until_a_failed_save_has_worked() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("not yet");
        let path = folder.join("state.json");
        let baselines = Baselines::default();
        baselines.set("camera", synced(&[("a.jpg", 1)]));
        assert!(baselines.save(&path).is_err());
        // Whichever rule it was that couldn't be saved, and in each pass.
        for rule in ["camera", "notes", "camera"] {
            let mut held = plan(false);
            baselines.prepare(rule, &mut held, &path).unwrap();
            assert!(held.removals.is_empty() && held.phone_removals.is_empty());
            assert_eq!((held.actions.len(), held.baseline), (1, plan(false).baseline), "the rest goes on");
        }

        std::fs::create_dir(&folder).unwrap();
        let mut ready = plan(false);
        baselines.prepare("camera", &mut ready, &path).unwrap();
        assert_eq!((ready.removals.len(), ready.phone_removals.len()), (1, 1));
        assert_eq!(on_disk(&path)["camera"], synced(&[("a.jpg", 1)]));
    }

    #[test]
    fn a_pass_that_starts_over_waits_until_that_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("not yet");
        let path = folder.join("state.json");
        let baselines = Baselines::default();
        for _ in 0..2 {
            assert!(baselines.prepare("camera", &mut plan(true), &path).is_err());
        }
        assert_eq!(baselines.get("camera"), plan(true).baseline, "it isn't forgotten");

        std::fs::create_dir(&folder).unwrap();
        baselines.prepare("camera", &mut plan(true), &path).unwrap();
        assert_eq!(on_disk(&path)["camera"], plan(true).baseline);
    }

    #[test]
    fn a_file_that_went_missing_is_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let baselines = Baselines::new(HashMap::from([("camera".to_owned(), synced(&[("a.jpg", 1)]))]));
        baselines.save(&path).unwrap();
        assert_eq!(on_disk(&path)["camera"], synced(&[("a.jpg", 1)]));
    }

    #[test]
    fn a_forgotten_rule_leaves_the_file_too() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let baselines = Baselines::default();
        baselines.set("camera", synced(&[("a.jpg", 1)]));
        baselines.set("notes", synced(&[("b.txt", 2)]));
        baselines.save(&path).unwrap();
        baselines.forget("camera");
        baselines.save(&path).unwrap();
        assert_eq!(on_disk(&path), HashMap::from([("notes".to_owned(), synced(&[("b.txt", 2)]))]));
        assert!(baselines.get("camera").is_empty());
    }

    #[test]
    fn rules_saved_at_the_same_time_all_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let baselines = Baselines::default();
        let ids: Vec<String> = (0..16).map(|i| format!("rule {i}")).collect();
        let (baselines, file) = (&baselines, path.as_path());
        std::thread::scope(|scope| {
            for id in &ids {
                scope.spawn(move || {
                    for size in 1..=5 {
                        baselines.set(id, synced(&[("a.jpg", size)]));
                        baselines.save(file).unwrap();
                    }
                });
            }
        });
        let saved = on_disk(&path);
        assert_eq!(saved.len(), ids.len());
        assert!(saved.values().all(|baseline| *baseline == synced(&[("a.jpg", 5)])));
    }

    fn on_disks(folders: &[(&str, u64)]) -> Listing {
        let folders = folders.iter().map(|(folder, disk)| ((*folder).to_owned(), *disk)).collect();
        Listing { folders, ..Listing::default() }
    }

    #[test]
    fn a_folder_on_another_disk_than_before_has_moved() {
        let baselines = Baselines::default();
        let moved = |folders| baselines.moved("camera", &on_disks(folders));
        assert_eq!(moved(&[]), None, "it couldn't be read at all");
        assert_eq!(moved(&[("", 1), ("usb", 2)]), None);
        assert_eq!(moved(&[("", 1), ("usb", 2), ("new", 1)]), Some(vec![]));
        assert_eq!(moved(&[("", 1), ("usb", 1), ("new", 1)]), Some(vec!["usb".to_owned()]));
        assert_eq!(moved(&[("", 1), ("usb", 1), ("new", 1)]), Some(vec![]));
        assert_eq!(moved(&[("", 1), ("usb", 1)]), Some(vec![]), "a deleted folder hasn't");
        assert_eq!(moved(&[("", 3)]), Some(vec![String::new()]));
        assert_eq!(moved(&[("", 3)]), Some(vec![]));
        assert_eq!(baselines.moved("notes", &on_disks(&[("", 3)])), None, "another rule");
        baselines.forget("camera");
        assert_eq!(moved(&[("", 1)]), None);
    }

    #[test]
    fn a_folder_that_goes_away_with_its_disk_has_moved() {
        let baselines = Baselines::default();
        let moved = |folders| baselines.moved("camera", &on_disks(folders));
        assert_eq!(moved(&[("", 1), ("usb", 2), ("usb/a", 2)]), None);
        let mut unread = on_disks(&[("", 1)]);
        unread.cannot_read("usb", "input/output error");
        assert_eq!(baselines.moved("camera", &unread), Some(vec![]), "it may still be there");
        assert_eq!(moved(&[("", 1)]), Some(vec!["usb".to_owned()]));
        assert_eq!(moved(&[("", 1), ("usb", 1), ("usb/a", 1)]), Some(vec![]), "said once");
    }

    #[test]
    fn a_folder_that_could_not_be_read_at_first_has_moved_once_it_can_be() {
        for later in [&[("", 1)][..], &[("", 1), ("usb", 1)]] {
            let baselines = Baselines::default();
            let mut unread = on_disks(&[("", 1)]);
            unread.cannot_read("usb", "input/output error");
            assert_eq!(baselines.moved("camera", &unread), None);
            assert_eq!(baselines.moved("camera", &unread), Some(vec![]));
            assert_eq!(baselines.moved("camera", &on_disks(later)), Some(vec!["usb".to_owned()]));
            assert_eq!(baselines.moved("camera", &on_disks(later)), Some(vec![]));
        }
    }
}
