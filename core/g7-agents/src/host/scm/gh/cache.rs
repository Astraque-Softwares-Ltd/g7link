// SPDX-License-Identifier: MPL-2.0
//! What `gh` said last, kept for a while.

use std::collections::HashMap;
use std::ffi::OsString;
use std::ops::Range;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use super::answers::github_repo;
use super::{DETAILS_KEPT, DIFF_FOR, DIFFS_KEPT, GH_SET, GH_UNSET, Show};
use crate::api::PrDetail;
use crate::host::scm::{GhState, GhUse, GitHub, PrInfo, PrRow, Spot};

/// The branch's pull request per (common git directory, branch), and when it was read.
pub(super) type PrCache = HashMap<(PathBuf, String), (Instant, Option<PrInfo>)>;
/// A Pull Requests list per (list, the folder's common git directory), and when it was read.
pub(super) type ListCache = HashMap<(Show, Option<PathBuf>), (Instant, Vec<PrRow>)>;

/// One pull request's diff as `gh` printed it, kept whole.
#[derive(Debug)]
pub(super) struct KeptDiff {
    pub(super) repo: String,
    pub(super) number: u32,
    pub(super) head: String,
    pub(super) at: Instant,
    pub(super) bytes: Vec<u8>,
    /// Standard output passed [`MAX_PR_DIFF`]: `bytes` is its start.
    pub(super) cut: bool,
    pub(super) sections: Vec<(String, Range<usize>)>,
}

#[derive(Debug, Default)]
pub(super) struct Cached {
    pub(super) state: Option<(Instant, GhState)>,
    pub(super) bin: Option<PathBuf>,
}

/// The `gh` side of [`Scm`]: its environment, its state and caches.
pub(crate) struct Gh {
    pub(super) env: Vec<(OsString, OsString)>,
    pub(super) path: Option<OsString>,
    pub(super) home: PathBuf,
    pub(super) cached: Mutex<Cached>,
    pub(super) prs: Mutex<PrCache>,
    pub(super) lists: Mutex<ListCache>,
    /// Details read, oldest first; past a minute still the last good one.
    details: Mutex<Vec<(Instant, PrDetail)>>,
    diffs: Mutex<Vec<Arc<KeptDiff>>>,
    pub(super) one: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for Gh {
    /// Never the environment: it holds the user's own variables.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gh")
            .field("bin", &self.cached.lock().map(|c| c.bin.clone()).ok())
            .finish_non_exhaustive()
    }
}

impl Gh {
    pub(crate) fn new(env: &[(OsString, OsString)]) -> Gh {
        let mut kept: Vec<(OsString, OsString)> = env
            .iter()
            .filter(|(k, _)| !GH_UNSET.iter().any(|u| k == u) && !GH_SET.iter().any(|(s, _)| k == s))
            .cloned()
            .collect();
        kept.extend(GH_SET.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        Gh {
            env: kept,
            path: get("PATH"),
            home: get("HOME")
                .map(PathBuf::from)
                .filter(|h| h.is_absolute())
                .unwrap_or_else(|| PathBuf::from("/")),
            cached: Mutex::default(),
            prs: Mutex::default(),
            lists: Mutex::default(),
            details: Mutex::default(),
            diffs: Mutex::default(),
            one: tokio::sync::Mutex::new(()),
        }
    }

    pub(super) fn find(&self) -> Option<PathBuf> {
        let path = self.path.as_ref()?;
        std::env::split_paths(path).filter(|dir| dir.is_absolute()).map(|dir| dir.join("gh")).find(|bin| {
            std::fs::metadata(bin).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    }

    pub(super) fn hosts(&self) -> Vec<String> {
        let cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        cached.state.as_ref().map(|(_, s)| s.hosts.clone()).unwrap_or_default()
    }

    /// The folder's GitHub repository when its push remote's host is one
    /// `gh` is signed in to (from the last state read; never runs `gh`).
    pub(crate) fn github_of(&self, url: &str) -> Option<GitHub> {
        github_repo(url, &self.hosts())
    }

    /// Forgets the branch's pull request (after a push, a create, a merge).
    pub(crate) fn forget_pr(&self, spot: &Spot, branch: &str) {
        let mut prs = self.prs.lock().unwrap_or_else(PoisonError::into_inner);
        prs.remove(&(spot.common_dir().to_owned(), branch.to_owned()));
        self.lists.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Forgets every pull request read for the repository (after a merge or ready).
    pub(crate) fn forget_repo(&self, spot: &Spot) {
        let mut prs = self.prs.lock().unwrap_or_else(PoisonError::into_inner);
        prs.retain(|(dir, _), _| dir != spot.common_dir());
        drop(prs);
        self.lists.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Where a call that names its repository runs: `cwd` when it is a
    /// folder, else the home folder.
    pub(super) fn cwd_or_home(&self, cwd: &Path) -> PathBuf {
        if cwd.is_absolute() && cwd.is_dir() { cwd.to_owned() } else { self.home.clone() }
    }

    pub(super) fn kept_detail(&self, repo: &str, number: u32) -> Option<(Instant, PrDetail)> {
        let details = self.details.lock().unwrap_or_else(PoisonError::into_inner);
        details.iter().find(|(_, d)| d.repo == repo && d.pr.number == number).cloned()
    }

    pub(super) fn keep_detail(&self, detail: PrDetail) {
        let mut details = self.details.lock().unwrap_or_else(PoisonError::into_inner);
        details.retain(|(_, d)| !(d.repo == detail.repo && d.pr.number == detail.pr.number));
        if details.len() >= DETAILS_KEPT {
            details.remove(0);
        }
        details.push((Instant::now(), detail));
    }

    pub(super) fn kept_diff(&self, repo: &str, number: u32, head: &str) -> Option<Arc<KeptDiff>> {
        let mut diffs = self.diffs.lock().unwrap_or_else(PoisonError::into_inner);
        diffs.retain(|d| d.at.elapsed() < DIFF_FOR);
        diffs.iter().find(|d| d.repo == repo && d.number == number && d.head == head).cloned()
    }

    pub(super) fn keep_diff(&self, diff: Arc<KeptDiff>) {
        let mut diffs = self.diffs.lock().unwrap_or_else(PoisonError::into_inner);
        diffs.retain(|d| !(d.repo == diff.repo && d.number == diff.number && d.head == diff.head));
        if diffs.len() >= DIFFS_KEPT {
            diffs.remove(0);
        }
        diffs.push(diff);
    }

    pub(super) fn forget_diffs(&self, repo: &str, number: u32) {
        let mut diffs = self.diffs.lock().unwrap_or_else(PoisonError::into_inner);
        diffs.retain(|d| !(d.repo == repo && d.number == number));
    }

    pub(super) fn set_use(&self, gh: GhUse) {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, state)) = cached.state.as_mut() {
            state.gh = gh;
            if gh != GhUse::Ok {
                state.hosts.clear();
            }
        }
    }
}
