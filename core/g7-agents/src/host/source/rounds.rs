// SPDX-License-Identifier: MPL-2.0
//! The host's own rounds: viewed folders, the remote, and the daily sweeps.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use super::wording::words;
use super::{
    FOLLOW_CHECKS, FOLLOW_CHECKS_FOR, FOLLOW_FETCH, SWEEP_BUDGET, SWEEP_EVERY, SWEPT_FILE, Source, marks_of,
};
use crate::api::*;
use crate::host::scm::{Lines, Scm, Spot};
use crate::host::store::now_ms;
use crate::host::threads::emit_state;
use crate::host::{Host, git};

impl Host {
    // ---- The host's own rounds ----

    /// After a turn: the folder read again (only then for a thread nobody views).
    pub(crate) fn git_turn_ended(self: &Arc<Self>, thread_id: &str) {
        if self.scm.is_none() {
            return;
        }
        let host = self.clone();
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            let _ = host.git_refresh(&thread).await;
        });
    }

    /// Every [`POLL`]: the threads a client shows are read again when their
    /// `HEAD` or index changed (first: read once), and, for a folder that
    /// keeps in step with its remote, fetched every five minutes and its
    /// pending checks read every thirty seconds.
    pub(crate) async fn git_poll(self: &Arc<Self>) {
        let Some(scm) = self.scm.clone() else { return };
        let Ok(_one) = self.source.polling.try_lock() else { return };
        let viewed = self.hub.viewed_threads(Instant::now());
        for thread in viewed {
            let kept = self.source.lock_known().get(&thread).map(|k| (k.spot.clone(), k.marks));
            let spot = match kept {
                None => match self.git_refresh(&thread).await {
                    Ok((spot, _)) => spot,
                    Err(_) => continue,
                },
                Some((Some(spot), marks)) if marks_of(&spot) != marks => {
                    match self.git_refresh(&thread).await {
                        Ok((spot, _)) => spot,
                        Err(_) => continue,
                    }
                }
                Some((spot, _)) => spot,
            };
            let Some(spot) = spot else { continue };
            self.follow_remote(&scm, &thread, &spot).await;
        }
    }

    /// "Keep in step with the remote" for a viewed thread (§SC0.6).
    async fn follow_remote(self: &Arc<Self>, scm: &Arc<Scm>, thread_id: &str, spot: &Spot) {
        let on = {
            let reg = self.lock_reg();
            reg.threads
                .get(thread_id)
                .and_then(|e| reg.folders.iter().find(|f| f.id == e.info.folder_id))
                .is_some_and(|f| f.follow_remote)
        };
        if !on {
            return;
        }
        let (fetch, checks, status) = {
            let mut known = self.source.lock_known();
            let Some(kept) = known.get_mut(thread_id) else { return };
            let fetch =
                kept.status.remote.is_some() && kept.fetched.is_none_or(|at| at.elapsed() >= FOLLOW_FETCH);
            if fetch {
                kept.fetched = Some(Instant::now());
            }
            let checks = kept.pr.is_some_and(|p| p.pending > 0)
                && kept.pending_since.is_some_and(|at| at.elapsed() < FOLLOW_CHECKS_FOR)
                && kept.checks_read.is_none_or(|at| at.elapsed() >= FOLLOW_CHECKS);
            (fetch, checks, kept.status.clone())
        };
        let busy = self.source.lock_jobs().values().any(|s| s.running() && s.tree == spot.top());
        if fetch && !busy && scm.fetch(spot, &Lines::new()).await.is_ok() {
            let _ = self.git_refresh(thread_id).await;
        }
        if checks && let Ok(pr) = scm.pr_for_branch(spot, &status, true).await {
            self.git_set_pr(thread_id, pr.as_ref());
        }
    }

    /// Every few seconds: old jobs forgotten, old `wrote`s cleared, and
    /// once a day, while nothing runs, the sweep.
    pub(crate) fn git_tick(self: &Arc<Self>) {
        Source::sweep_jobs(&mut self.source.lock_jobs());
        let now = now_ms();
        {
            let mut reg = self.lock_reg();
            for entry in reg.threads.values_mut() {
                if entry.info.wrote.as_ref().is_some_and(|w| now.saturating_sub(w.at_ms) >= WROTE_MS) {
                    entry.info.wrote = None;
                    emit_state(self, entry);
                }
            }
        }
        if self.any_running() || self.source.running_jobs() > 0 {
            return;
        }
        let checkpoints = git::checkpoints_dir(&self.config.data_dir);
        let stamp = checkpoints.join(SWEPT_FILE);
        let due = stamp
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_none_or(|age| age >= SWEEP_EVERY);
        if due && !self.source.sweeping.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let host = self.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(SWEEP_BUDGET, host.sweep_checkpoints()).await;
                if checkpoints.is_dir() {
                    let _ = std::fs::write(&stamp, b"");
                }
                host.source.sweeping.store(false, std::sync::atomic::Ordering::SeqCst);
            });
        }
    }

    /// The daily sweep (§SC1.2): `gc` in each of G7's restore-point
    /// repositories, and those whose folder is no longer listed removed.
    /// Only G7's own repositories, never the user's.
    pub(crate) async fn sweep_checkpoints(&self) {
        let Some(git_bin) = self.git.clone() else { return };
        let checkpoints = git::checkpoints_dir(&self.config.data_dir);
        let Ok(entries) = std::fs::read_dir(&checkpoints) else { return };
        let listed: HashSet<String> = self.lock_reg().folders.iter().map(|f| f.id.clone()).collect();
        let ids: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".git").map(str::to_owned))
            .filter(|id| is_valid_folder_id(id))
            .collect();
        for id in ids {
            let Some(place) = git::Place::new(git_bin.clone(), &checkpoints, &id, &checkpoints) else {
                continue;
            };
            let done =
                if listed.contains(&id) { git::gc(&place).await } else { git::remove_repo(&place).await };
            if done.is_err() {
                tracing::debug!("the sweep left one of G7's restore-point repositories as it was");
            }
        }
    }
}

pub(super) fn unreachable_job(id: &str) -> Job {
    Job {
        id: id.to_owned(),
        thread_id: String::new(),
        kind: JobKind::Commit,
        phase: JobPhase::Failed,
        started_ms: now_ms(),
        ended_ms: Some(now_ms()),
        by: Origin::launcher(),
        lines: Vec::new(),
        from: 0,
        dropped: 0,
        result: None,
        error: Some(JobError { reason: "failed".into(), message: words("failed").into(), names: Vec::new() }),
    }
}
