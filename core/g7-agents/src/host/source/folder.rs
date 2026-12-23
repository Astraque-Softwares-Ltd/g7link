// SPDX-License-Identifier: MPL-2.0
//! Where a thread works, and its folder's status as the host keeps it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{
    CHANGED_EVERY, SHARED_BUSY, Where, changed_event, marks_of, no_thread, refusal, repo_refusal, scm_refusal,
};
use crate::api::*;
use crate::host::Host;
use crate::host::scm::{NoRepo, Spot};
use crate::host::threads::{emit_state, err, thread_dir};
use crate::host::undo::folders_overlap;

impl Host {
    // ---- Where a thread works ----

    /// At start: each worktree thread works in its worktree, as its record
    /// says; one whose worktree is gone is read-only and says so.
    pub(crate) fn attach_worktrees(&self) {
        let records = self.source.lock_records().clone();
        let mut reg = self.lock_reg();
        for entry in reg.threads.values_mut() {
            let Some(tag) = entry.info.worktree.as_mut() else { continue };
            let record = records.iter().find(|r| r.id == tag.id);
            entry.worktree_dir = record.map(|r| PathBuf::from(&r.dir));
            tag.missing = entry.worktree_dir.as_deref().is_none_or(|d| !d.is_dir());
            entry.cwd = match &entry.worktree_dir {
                Some(dir) if !tag.missing => thread_dir(dir, entry.info.subdir.as_deref()),
                _ => None,
            };
            if tag.missing && entry.info.readonly.is_none() {
                entry.info.readonly = Some(Readonly::FolderMissing);
            }
        }
    }

    pub(super) fn git_where(&self, thread_id: &str) -> Result<Where, RpcError> {
        if !is_valid_thread_id(thread_id) {
            return Err(no_thread());
        }
        let reg = self.lock_reg();
        let entry = reg.threads.get(thread_id).ok_or_else(no_thread)?;
        let folder = reg.folders.iter().find(|f| f.id == entry.info.folder_id);
        let cwd = if entry.info.worktree.is_some() {
            reg.work_dir(entry)
        } else {
            reg.work_dir(entry).or_else(|| entry.cwd.clone())
        };
        Ok(Where {
            cwd,
            agent_folder: folder.map(|f| PathBuf::from(&f.path)),
            worktree: entry.info.worktree.clone(),
            readonly: entry.info.readonly.is_some(),
            running: entry.info.state.is_running(),
            queued: !entry.info.queued.is_empty(),
            branch: entry.info.branch.clone(),
        })
    }

    async fn git_spot(&self, w: &Where) -> Result<Spot, NoRepo> {
        let Some(scm) = &self.scm else { return Err(NoRepo::NoGit) };
        let (Some(cwd), Some(agent_folder)) = (&w.cwd, &w.agent_folder) else { return Err(NoRepo::None) };
        if !cwd.is_dir() {
            return Err(NoRepo::None);
        }
        let spot = scm.spot_within(cwd, agent_folder, &self.source.root()).await?;
        // A worktree thread works in its worktree, nowhere else.
        if w.worktree.is_some() && !spot.top().starts_with(self.source.root()) {
            return Err(NoRepo::Refused);
        }
        Ok(spot)
    }

    pub(super) async fn folder_spot(&self, folder_id: &str) -> Result<Spot, RpcError> {
        let path = {
            let reg = self.lock_reg();
            if !is_valid_folder_id(folder_id) {
                return Err(err(ErrorCode::NotFound, "No such folder."));
            }
            reg.folders
                .iter()
                .find(|f| f.id == folder_id)
                .map(|f| PathBuf::from(&f.path))
                .ok_or_else(|| err(ErrorCode::NotFound, "No such folder."))?
        };
        let scm = self.scm()?;
        if !path.is_dir() {
            return Err(repo_refusal(NoRepo::None));
        }
        scm.spot_within(&path, &path, &self.source.root()).await.map_err(repo_refusal)
    }

    /// The thread's folder's status, read now and kept: the thread's
    /// summary fields follow, and `git.changed` when the summary changed.
    pub(crate) async fn git_refresh(
        self: &Arc<Self>,
        thread_id: &str,
    ) -> Result<(Option<Spot>, GitStatus), RpcError> {
        let w = self.git_where(thread_id)?;
        let (spot, mut status) = match self.git_spot(&w).await {
            Ok(spot) => {
                let status = self.scm()?.status(&spot).await.map_err(scm_refusal)?;
                (Some(spot), status)
            }
            Err(no) => (None, GitStatus::without(no.repo())),
        };
        status.worktree = w.worktree.clone();
        self.git_keep(thread_id, spot.clone(), &status);
        Ok((spot, status))
    }

    /// The thread's last status, else one read now; with a spot.
    pub(super) async fn git_known(self: &Arc<Self>, thread_id: &str) -> Result<(Spot, GitStatus), RpcError> {
        let kept =
            self.source.lock_known().get(thread_id).and_then(|k| Some((k.spot.clone()?, k.status.clone())));
        let (spot, status) = match kept {
            Some(kept) => (Some(kept.0), kept.1),
            None => self.git_refresh(thread_id).await?,
        };
        match spot {
            Some(spot) => Ok((spot, status)),
            None => Err(repo_refusal(match status.repo {
                RepoState::Refused => NoRepo::Refused,
                RepoState::NoGit => NoRepo::NoGit,
                _ => NoRepo::None,
            })),
        }
    }

    /// The thread's folder now, refused unless it is a repository.
    pub(super) async fn git_fresh(self: &Arc<Self>, thread_id: &str) -> Result<(Spot, GitStatus), RpcError> {
        match self.git_refresh(thread_id).await? {
            (Some(spot), status) => Ok((spot, status)),
            (None, status) => Err(repo_refusal(match status.repo {
                RepoState::Refused => NoRepo::Refused,
                RepoState::NoGit => NoRepo::NoGit,
                _ => NoRepo::None,
            })),
        }
    }

    fn git_keep(self: &Arc<Self>, thread_id: &str, spot: Option<Spot>, status: &GitStatus) {
        let pr = match (&spot, &status.branch, &self.scm) {
            (Some(spot), Some(branch), Some(scm)) => scm.cached_pr(spot, branch).map(|p| p.brief()),
            _ => None,
        };
        let ok = status.repo == RepoState::Ok;
        {
            let mut reg = self.lock_reg();
            let Some(entry) = reg.threads.get_mut(thread_id) else { return };
            let branch = status.branch.clone().filter(|_| ok);
            let changed = ok.then_some(status.total);
            if entry.info.branch != branch || entry.info.changed != changed {
                entry.info.branch = branch;
                entry.info.changed = changed;
                emit_state(self, entry);
            }
        }
        let marks = spot.as_ref().map(marks_of).unwrap_or_default();
        {
            let mut known = self.source.lock_known();
            let kept = known.entry(thread_id.to_owned()).or_default();
            kept.spot = spot;
            kept.status = status.clone();
            kept.marks = marks;
            kept.pr = pr;
        }
        self.git_changed(thread_id);
    }

    /// Sends `git.changed` when the thread's summary differs from what was
    /// last sent, at most once a second.
    fn git_changed(self: &Arc<Self>, thread_id: &str) {
        let send = {
            let mut known = self.source.lock_known();
            let Some(kept) = known.get_mut(thread_id) else { return };
            let event = changed_event(thread_id, &kept.status, kept.pr);
            // Before anything was sent, "no repository, nothing changed" is what clients assume.
            let unsent = changed_event(thread_id, &GitStatus::default(), None);
            let shown = kept.shown.as_ref().unwrap_or(&unsent);
            if *shown == event {
                kept.shown = Some(event);
                None
            } else if kept.shown_at.is_none_or(|at| at.elapsed() >= CHANGED_EVERY) {
                kept.shown = Some(event.clone());
                kept.shown_at = Some(Instant::now());
                Some(Ok(event))
            } else if !kept.waiting {
                kept.waiting = true;
                Some(Err(
                    CHANGED_EVERY.saturating_sub(kept.shown_at.map_or(Duration::ZERO, |at| at.elapsed()))
                ))
            } else {
                None
            }
        };
        match send {
            Some(Ok(event)) => self.hub.broadcast(&Event::GitChanged(event)),
            Some(Err(wait)) => {
                let host = Arc::downgrade(self);
                let thread = thread_id.to_owned();
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    let Some(host) = host.upgrade() else { return };
                    if let Some(kept) = host.source.lock_known().get_mut(&thread) {
                        kept.waiting = false;
                    }
                    host.git_changed(&thread);
                });
            }
            None => {}
        }
    }

    pub(super) fn git_set_pr(self: &Arc<Self>, thread_id: &str, pr: Option<&PrInfo>) {
        if let Some(kept) = self.source.lock_known().get_mut(thread_id) {
            kept.pr = pr.map(PrInfo::brief);
            kept.checks_read = Some(Instant::now());
            match pr.filter(|p| p.pending > 0) {
                Some(_) => {
                    kept.pending_since.get_or_insert_with(Instant::now);
                }
                None => kept.pending_since = None,
            }
        }
        self.git_changed(thread_id);
    }

    // ---- Checks the host makes before an Act (§SC3.4, §SC3.7) ----

    /// Another of G7's threads, or a followed session, works in the same work tree.
    pub(super) async fn check_shared(self: &Arc<Self>, thread_id: &str, spot: &Spot) -> Result<(), RpcError> {
        let top = spot.top().to_owned();
        let threads = {
            let reg = self.lock_reg();
            reg.threads.iter().filter(|(id, _)| id.as_str() != thread_id).any(|(_, e)| {
                e.info.state.is_running() && e.cwd.as_deref().is_some_and(|cwd| folders_overlap(cwd, &top))
            })
        };
        let sessions = !threads
            && self
                .sessions_list(MAX_SESSIONS)
                .await
                .iter()
                .any(|s| s.state == SessionState::Working && folders_overlap(Path::new(&s.cwd), &top));
        if threads || sessions { Err(refusal(ErrorCode::Busy, SHARED_BUSY)) } else { Ok(()) }
    }
}
