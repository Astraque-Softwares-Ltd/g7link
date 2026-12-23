// SPDX-License-Identifier: GPL-3.0-or-later
//! Which of folder sync's minute ticks a rule needs a pass for.
//!
//! A pass left out does what one that couldn't reach the phone does: nothing, with
//! what was last synced kept as it was. That takes a phone and a PC folder that tell
//! of their changes; until both have shown they do, a rule has a pass every tick.
//!
//! An event only ever asks for a pass. What changed is for the pass to find, from its
//! own listing of both sides, because a notice can be lost, late or wrong.

use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex, MutexGuard},
};

use g7link_core::{DeviceId, LinkState, NodeEvent};

use super::{FolderSyncRule, is_in_folder};

/// A rule nothing asked about is still checked every this many ticks.
const SAFETY_TICKS: u32 = 5;

/// How many passes one event asks for. The phone drops a notice that follows another
/// for the same folder within 250 ms, so the second pass finds what the first missed.
const PASSES_PER_EVENT: u8 = 2;

/// How many of a phone's folders the rules can count on being told about. It watches
/// 16 at a time, for file managers too, and lets the oldest go without saying so.
const PHONE_WATCH_BUDGET: usize = 8;

static SCHED: LazyLock<Mutex<Sched>> = LazyLock::new(Mutex::default);

pub fn scheduler() -> MutexGuard<'static, Sched> {
    SCHED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks for a pass at the next tick when `event` says a phone's folders may have changed.
pub fn on_event(event: &NodeEvent) {
    match event {
        NodeEvent::StorageChanged { device, path } => scheduler().phone_changed(*device, path),
        NodeEvent::LinkChanged { device, link } if !matches!(link, LinkState::Online { .. }) => {
            scheduler().session_changed(*device);
        }
        // Every new session starts with this, also one that takes over from another
        // while the link stays up.
        NodeEvent::PeerPowerChanged { device, .. } => scheduler().session_changed(*device),
        NodeEvent::DeviceRemoved(device) => scheduler().session_changed(*device),
        _ => {}
    }
}

/// Why a rule's pass runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The rule was added, changed or turned on.
    New,
    /// Its events can't be counted on.
    EveryTick,
    /// Its phone hasn't told of any change in this session, so it may never do.
    NoNoticeYet,
    /// Something may have changed on either side.
    Event,
    /// The last pass had something to do, or couldn't read both sides.
    Unsettled,
    /// Nothing asked for it in a while.
    Safety,
}

/// What a rule's pass came to, as far as its next one depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassOutcome {
    /// Both sides were read and there was nothing to copy or remove.
    pub clean: bool,
    /// There was something to copy or remove, whether or not that worked.
    pub found_work: bool,
    /// How many folders were listed on the phone.
    pub phone_dirs: usize,
    /// Whether every folder on this PC is watched; `None` when that wasn't asked for.
    pub pc_watched: Option<bool>,
}

impl PassOutcome {
    /// A pass that ended before it copied or removed anything.
    pub const CUT_SHORT: Self = Self { clean: false, found_work: false, phone_dirs: 0, pc_watched: None };
}

/// When each rule's passes run, without the node, the clock or the disk.
#[derive(Debug, Default)]
pub struct Sched {
    rules: HashMap<String, RuleSched>,
    /// Phones that told of a change in this session, one that wasn't made from here.
    telling: HashSet<DeviceId>,
    /// Passes running now that no tick started.
    extra_passes: u32,
    tick: u32,
}

#[derive(Debug)]
struct RuleSched {
    seen: FolderSyncRule,
    /// `None` until the rule as `seen` has had a pass.
    last_pass: Option<u32>,
    due_passes: u8,
    unsettled: bool,
    /// The last pass left every folder on this PC watched.
    pc_watched: bool,
    /// A pass is running, or the last one changed files on the phone. The phone tells
    /// of those too, even one that can't tell of anything else.
    may_echo: bool,
    phone_dirs: usize,
    /// Lasts until the app restarts.
    every_tick: bool,
}

impl RuleSched {
    fn new(rule: &FolderSyncRule) -> Self {
        Self {
            seen: rule.clone(),
            last_pass: None,
            due_passes: 0,
            unsettled: false,
            pc_watched: false,
            may_echo: false,
            phone_dirs: 0,
            every_tick: false,
        }
    }

    fn why(&self, tick: u32, phone_tells: bool) -> Option<Why> {
        let Some(last_pass) = self.last_pass else { return Some(Why::New) };
        if self.every_tick {
            Some(Why::EveryTick)
        } else if !phone_tells {
            Some(Why::NoNoticeYet)
        } else if self.due_passes > 0 || !self.pc_watched {
            Some(Why::Event)
        } else if self.unsettled {
            Some(Why::Unsettled)
        } else {
            (tick.wrapping_sub(last_pass) >= SAFETY_TICKS).then_some(Why::Safety)
        }
    }

    fn ask(&mut self) {
        self.due_passes = PASSES_PER_EVENT;
    }

    fn is_with(&self, device: DeviceId) -> bool {
        self.seen.phone_id.parse::<DeviceId>().is_ok_and(|id| id == device)
    }
}

impl Sched {
    /// Starts the next tick: which of `rules` get a pass in it, and why. Each of them
    /// must get one, and its [`after_pass`](Self::after_pass).
    pub fn tick(&mut self, rules: &[FolderSyncRule]) -> Vec<(FolderSyncRule, Why)> {
        self.tick = self.tick.wrapping_add(1);
        self.rules.retain(|id, _| rules.iter().any(|rule| rule.id == *id));
        let mut due = Vec::new();
        for rule in rules {
            let state = self.rules.entry(rule.id.clone()).or_insert_with(|| RuleSched::new(rule));
            if state.seen != *rule {
                state.seen = rule.clone();
                state.last_pass = None;
            }
            state.may_echo = false;
            if !rule.enabled {
                continue;
            }
            let phone_tells = self.telling.iter().any(|phone| state.is_with(*phone));
            if let Some(why) = state.why(self.tick, phone_tells) {
                // Counted off before the pass, so an event during it asks for two more.
                state.due_passes = state.due_passes.saturating_sub(1);
                state.last_pass = Some(self.tick);
                state.may_echo = true;
                due.push((rule.clone(), why));
            }
        }
        due
    }

    pub fn after_pass(&mut self, rule_id: &str, why: Why, outcome: &PassOutcome) {
        let Some(state) = self.rules.get_mut(rule_id) else { return };
        state.unsettled = !outcome.clean;
        state.pc_watched = outcome.pc_watched == Some(true);
        state.may_echo = outcome.found_work;
        state.phone_dirs = outcome.phone_dirs;
        if why == Why::Safety && outcome.found_work {
            tracing::info!(
                rule = rule_id,
                "a synced folder changed without notice; checking it every minute"
            );
            state.every_tick = true;
        }
        if outcome.pc_watched == Some(false) {
            state.every_tick = true;
        }
        let phone_id = state.seen.phone_id.clone();
        self.check_phone_budget(&phone_id);
    }

    /// The phone's watches are shared by all of its rules, so they go over together.
    fn check_phone_budget(&mut self, phone_id: &str) {
        let of_phone = |state: &RuleSched| state.seen.enabled && state.seen.phone_id == phone_id;
        let listed: usize = self.rules.values().filter(|s| of_phone(s)).map(|s| s.phone_dirs).sum();
        if listed > PHONE_WATCH_BUDGET {
            self.rules.values_mut().filter(|s| of_phone(s)).for_each(|s| s.every_tick = true);
        }
    }

    /// The phone said something in its folder `path` changed.
    pub fn phone_changed(&mut self, device: DeviceId, path: &str) {
        let from_here = self.extra_passes > 0 || self.of_phone(device).any(|state| state.may_echo);
        if !from_here && self.telling.insert(device) {
            // Until now nothing was watched on this PC either: that takes a pass.
            self.of_phone(device).for_each(RuleSched::ask);
        }
        self.of_phone(device).filter(|s| is_in_folder(path, &s.seen.phone_folder)).for_each(RuleSched::ask);
    }

    fn of_phone(&mut self, device: DeviceId) -> impl Iterator<Item = &mut RuleSched> {
        self.rules.values_mut().filter(move |state| state.is_with(device))
    }

    /// Something in the PC folder of `rule_id` changed.
    pub fn pc_changed(&mut self, rule_id: &str) {
        if let Some(state) = self.rules.get_mut(rule_id) {
            state.ask();
        }
    }

    /// The phone went, or came back. It forgot which folders this PC listed, and may
    /// no longer be able to tell of changes in them, so it has to show that again.
    pub fn session_changed(&mut self, device: DeviceId) {
        self.telling.remove(&device);
    }

    /// Passes start that no tick asked for.
    pub fn extra_passes_start(&mut self) {
        self.extra_passes += 1;
    }

    /// Those passes ended. What they couldn't finish is tried again at the next tick,
    /// as after any other pass.
    pub fn extra_passes_end(&mut self) {
        self.extra_passes = self.extra_passes.saturating_sub(1);
        for state in self.rules.values_mut() {
            state.ask();
            state.may_echo = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MODE_PHONE_TO_PC, MODE_TWO_WAY};
    use super::*;

    const PHONE: DeviceId = DeviceId([7; 32]);
    const OTHER_PHONE: DeviceId = DeviceId([8; 32]);

    const CLEAN: PassOutcome =
        PassOutcome { clean: true, found_work: false, phone_dirs: 1, pc_watched: Some(true) };
    const WORKED: PassOutcome = PassOutcome { clean: false, found_work: true, ..CLEAN };

    fn rule(id: &str, phone: DeviceId, phone_folder: &str) -> FolderSyncRule {
        FolderSyncRule {
            id: id.into(),
            phone_id: phone.to_string(),
            phone_folder: phone_folder.into(),
            pc_folder: format!("/home/me/{id}"),
            mode: MODE_PHONE_TO_PC.into(),
            enabled: true,
            remove_deleted: false,
        }
    }

    /// A scheduler whose phones have both told of a change.
    fn told() -> Sched {
        let mut sched = Sched::default();
        sched.phone_changed(PHONE, "Music");
        sched.phone_changed(OTHER_PHONE, "Music");
        sched
    }

    /// Runs one tick with every pass ending in `outcome`; which rules had one, and why.
    fn tick(sched: &mut Sched, rules: &[FolderSyncRule], outcome: PassOutcome) -> Vec<(String, Why)> {
        let due = sched.tick(rules);
        for (rule, why) in &due {
            sched.after_pass(&rule.id, *why, &outcome);
        }
        due.into_iter().map(|(rule, why)| (rule.id, why)).collect()
    }

    /// The same for a single rule.
    fn tick_one(sched: &mut Sched, rule: &FolderSyncRule, outcome: PassOutcome) -> Option<Why> {
        tick(sched, std::slice::from_ref(rule), outcome).first().map(|(_, why)| *why)
    }

    /// A scheduler whose `rules` have had their first pass and nothing to do since.
    fn settled(rules: &[FolderSyncRule]) -> Sched {
        let mut sched = told();
        assert_eq!(tick(&mut sched, rules, CLEAN).len(), rules.len());
        assert!(tick(&mut sched, rules, CLEAN).is_empty());
        sched
    }

    #[test]
    fn a_phone_that_never_tells_of_a_change_has_a_pass_every_tick() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = Sched::default();
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::New));
        for _ in 1..60 {
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::NoNoticeYet));
        }
        // Another phone's notice and a change on this PC say nothing about it.
        sched.phone_changed(OTHER_PHONE, "DCIM/Camera");
        sched.pc_changed("camera");
        for _ in 0..2 * SAFETY_TICKS {
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::NoNoticeYet));
        }
    }

    #[test]
    fn ticks_are_left_out_only_after_the_phones_first_notice() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = Sched::default();
        let unwatched = PassOutcome { pc_watched: None, ..CLEAN };
        assert_eq!(tick_one(&mut sched, &camera, unwatched), Some(Why::New));
        assert_eq!(tick_one(&mut sched, &camera, unwatched), Some(Why::NoNoticeYet));
        // Whichever of its folders it's about.
        sched.phone_changed(PHONE, "Music");
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn no_tick_is_left_out_before_the_pc_folder_is_watched() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = told();
        let unwatched = PassOutcome { pc_watched: None, ..CLEAN };
        assert_eq!(tick_one(&mut sched, &camera, unwatched), Some(Why::New));
        assert_eq!(tick_one(&mut sched, &camera, unwatched), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn a_new_session_has_to_show_again_that_the_phone_tells() {
        let rules = [rule("camera", PHONE, "DCIM/Camera"), rule("other", OTHER_PHONE, "Download")];
        let mut sched = settled(&rules);
        sched.session_changed(PHONE);
        for _ in 0..2 {
            assert_eq!(tick(&mut sched, &rules, CLEAN), [("camera".to_owned(), Why::NoNoticeYet)]);
        }
        sched.phone_changed(PHONE, "DCIM/Camera");
        assert_eq!(tick_one(&mut sched, &rules[0], CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &rules[0], CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &rules[0], CLEAN), None);
    }

    #[test]
    fn what_the_phone_tells_of_this_pcs_own_copies_does_not_count() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let one = std::slice::from_ref(&camera);
        let mut sched = Sched::default();
        // While the pass runs, and after one that copied something.
        for _ in 0..2 {
            let due = sched.tick(one);
            sched.phone_changed(PHONE, "DCIM/Camera");
            sched.after_pass("camera", due[0].1, &WORKED);
            sched.phone_changed(PHONE, "DCIM/Camera");
        }
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::NoNoticeYet));

        // Sync now copies too, and may run across a tick.
        sched.extra_passes_start();
        sched.phone_changed(PHONE, "DCIM/Camera");
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::NoNoticeYet));
        sched.phone_changed(PHONE, "DCIM/Camera");
        sched.extra_passes_end();
        sched.phone_changed(PHONE, "DCIM/Camera");
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::NoNoticeYet));

        sched.phone_changed(PHONE, "DCIM/Camera");
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
    }

    #[test]
    fn a_new_rule_runs_at_once_and_a_quiet_one_only_for_safety() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = told();
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::New));
        for _ in 0..2 {
            for _ in 1..SAFETY_TICKS {
                assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
            }
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Safety));
        }
    }

    #[test]
    fn an_hour_with_no_changes_takes_12_passes_instead_of_60() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = told();
        let passes: Vec<u32> = (1..=60).filter(|_| tick_one(&mut sched, &camera, CLEAN).is_some()).collect();
        assert_eq!(passes, (1..=60).step_by(SAFETY_TICKS as usize).collect::<Vec<u32>>());
        assert_eq!(passes.len(), 12);
    }

    #[test]
    fn a_change_on_either_side_is_synced_at_the_next_tick_like_before() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let changes: [fn(&mut Sched); 2] =
            [|sched| sched.phone_changed(PHONE, "DCIM/Camera"), |sched| sched.pc_changed("camera")];
        for change in changes {
            // However long it had been quiet.
            for quiet_ticks in 1..=2 * SAFETY_TICKS {
                let mut sched = told();
                for _ in 0..quiet_ticks {
                    tick_one(&mut sched, &camera, CLEAN);
                }
                change(&mut sched);
                assert!(tick_one(&mut sched, &camera, WORKED).is_some(), "after {quiet_ticks} ticks");
            }
        }
    }

    #[test]
    fn a_change_nobody_told_about_waits_for_the_safety_pass_at_most() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        for quiet_ticks in 1..=2 * SAFETY_TICKS {
            let mut sched = told();
            for _ in 0..quiet_ticks {
                tick_one(&mut sched, &camera, CLEAN);
            }
            let waited = (1..=SAFETY_TICKS).find(|_| tick_one(&mut sched, &camera, CLEAN).is_some());
            assert!(waited.is_some(), "after {quiet_ticks} ticks");
        }
    }

    #[test]
    fn a_phone_notice_asks_for_the_rules_it_is_about() {
        let asked = |device, path: &str| {
            let camera = rule("camera", PHONE, "DCIM/Camera");
            let mut sched = settled(std::slice::from_ref(&camera));
            sched.phone_changed(device, path);
            tick_one(&mut sched, &camera, CLEAN)
        };
        assert_eq!(asked(PHONE, "DCIM/Camera"), Some(Why::Event));
        assert_eq!(asked(PHONE, "DCIM/Camera/2026/Trip"), Some(Why::Event));
        assert_eq!(asked(PHONE, "DCIM/Camera2"), None);
        assert_eq!(asked(PHONE, "DCIM"), None);
        assert_eq!(asked(OTHER_PHONE, "DCIM/Camera"), None);
    }

    #[test]
    fn a_folder_kept_with_slashes_around_it_still_matches() {
        assert!(is_in_folder("Download", "/Download/"));
        assert!(is_in_folder("Download/a", "Download/"));
        assert!(!is_in_folder("Downloads", "/Download/"));
        assert!(is_in_folder("Download", "/"));
    }

    #[test]
    fn one_event_asks_for_two_passes() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = settled(std::slice::from_ref(&camera));
        sched.pc_changed("camera");
        sched.phone_changed(PHONE, "DCIM/Camera");
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn an_event_during_a_pass_is_not_taken_for_that_pass() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = settled(std::slice::from_ref(&camera));
        sched.pc_changed("camera");
        let due = sched.tick(std::slice::from_ref(&camera));
        assert_eq!(due.len(), 1);
        sched.phone_changed(PHONE, "DCIM/Camera");
        sched.after_pass("camera", Why::Event, &CLEAN);
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn a_pass_that_left_something_open_is_repeated_every_tick_until_it_is_clean() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = told();
        let open = PassOutcome { clean: false, ..CLEAN };
        assert_eq!(tick_one(&mut sched, &camera, open), Some(Why::New));
        for _ in 0..3 * SAFETY_TICKS {
            assert_eq!(tick_one(&mut sched, &camera, open), Some(Why::Unsettled));
        }
        assert_eq!(tick_one(&mut sched, &camera, PassOutcome::CUT_SHORT), Some(Why::Unsettled));
        assert!(tick_one(&mut sched, &camera, open).is_some());
        assert_eq!(tick_one(&mut sched, &camera, WORKED), Some(Why::Unsettled));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Unsettled));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn work_only_a_safety_pass_found_brings_back_every_tick() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = settled(std::slice::from_ref(&camera));
        while tick_one(&mut sched, &camera, WORKED) != Some(Why::Safety) {}
        for _ in 0..3 * SAFETY_TICKS {
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::EveryTick));
        }
    }

    #[test]
    fn work_an_event_told_about_does_not_bring_back_every_tick() {
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = settled(std::slice::from_ref(&camera));
        sched.phone_changed(PHONE, "DCIM/Camera");
        assert_eq!(tick_one(&mut sched, &camera, WORKED), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::Event));
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn folders_that_cannot_all_be_watched_run_every_tick() {
        let too_many = PassOutcome { phone_dirs: PHONE_WATCH_BUDGET + 1, ..CLEAN };
        let unwatched = PassOutcome { pc_watched: Some(false), ..CLEAN };
        for outcome in [too_many, unwatched] {
            let camera = rule("camera", PHONE, "DCIM/Camera");
            let mut sched = told();
            assert_eq!(tick_one(&mut sched, &camera, outcome), Some(Why::New));
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::EveryTick));
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::EveryTick));
        }
        let camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = told();
        tick_one(&mut sched, &camera, PassOutcome { phone_dirs: PHONE_WATCH_BUDGET, ..CLEAN });
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
    }

    #[test]
    fn rules_share_what_their_phone_can_watch() {
        let rules = [
            rule("camera", PHONE, "DCIM/Camera"),
            rule("notes", PHONE, "Documents/Notes"),
            rule("other", OTHER_PHONE, "Download"),
        ];
        let half = PassOutcome { phone_dirs: PHONE_WATCH_BUDGET / 2 + 1, ..CLEAN };
        let mut sched = told();
        assert_eq!(tick(&mut sched, &rules, half).len(), 3);
        assert_eq!(
            tick(&mut sched, &rules, half),
            vec![("camera".to_owned(), Why::EveryTick), ("notes".to_owned(), Why::EveryTick)]
        );
    }

    #[test]
    fn a_changed_rule_runs_at_once_and_a_removed_one_is_forgotten() {
        let mut camera = rule("camera", PHONE, "DCIM/Camera");
        let mut sched = settled(std::slice::from_ref(&camera));
        camera.mode = MODE_TWO_WAY.into();
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::New));
        camera.remove_deleted = true;
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::New));

        camera.enabled = false;
        sched.pc_changed("camera");
        for _ in 0..2 * SAFETY_TICKS {
            assert_eq!(tick_one(&mut sched, &camera, CLEAN), None);
        }
        camera.enabled = true;
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::New));

        assert!(sched.tick(&[]).is_empty());
        assert!(sched.rules.is_empty());
        assert_eq!(tick_one(&mut sched, &camera, CLEAN), Some(Why::New));
    }

    #[test]
    fn sync_now_leaves_every_rule_to_be_checked_again() {
        let rules = [rule("camera", PHONE, "DCIM/Camera"), rule("other", OTHER_PHONE, "Download")];
        let mut sched = settled(&rules);
        sched.extra_passes_start();
        sched.extra_passes_end();
        assert_eq!(tick(&mut sched, &rules, CLEAN).len(), 2);
    }
}
