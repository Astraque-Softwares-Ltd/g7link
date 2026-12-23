// SPDX-License-Identifier: MPL-2.0
//! GitHub through the user's own `gh` (§SC4): the only place in `host/scm`
//! that names a `gh` command. G7 runs `gh` with argv only, reads its JSON,
//! and never asks it for a credential, never reads its files, never sets or
//! reads the token variables (they pass through as the user has them), and
//! never calls GitHub itself. One `gh` process at a time.
//!
//! A pull request's detail and diff (phase 6 §X6.1) are two more reads. G7
//! posts nothing from them: GitHub's write commands are not on the list.

mod answers;
mod cache;
mod detail;
mod diff;

use std::ffi::OsString;
use std::path::Path;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::run::{Program, Ran, run_program};
use super::{
    Check, CheckCounts, CheckState, GhState, GhUse, GitHub, GitStatus, Lines, PrInfo, PrRow, PrState, Reason,
    Scm, ScmError, Spot, clean, now_ms, remote_of,
};
use crate::api::MAX_PR_DIFF;
use crate::host::git::run::LineSink;
use answers::{
    GhFound, GhPr, GhRepo, choose, found_row, github_repo, here_row, https_on, pr_info, signed_in_hosts,
    version,
};
use detail::says_too_large;

pub(crate) use cache::Gh;
pub(crate) use detail::repo_ok;
pub use diff::split_diff;

/// Set for every call, so `gh` never waits on a person or a pager.
const GH_SET: [(&str, &str); 6] = [
    ("GH_PROMPT_DISABLED", "1"),
    ("GH_NO_UPDATE_NOTIFIER", "1"),
    ("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1"),
    ("GH_SPINNER_DISABLED", "1"),
    ("GH_PAGER", "cat"),
    ("NO_COLOR", "1"),
];
/// Taken out: debug output, a forced terminal, another repository or host,
/// and variables that would point `gh`'s own git calls elsewhere.
const GH_UNSET: [&str; 8] = [
    "GH_DEBUG",
    "GH_FORCE_TTY",
    "GH_REPO",
    "GH_HOST",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
];

/// Fields read of a pull request (§SC4.1).
const PR_FIELDS: &str = "number,title,state,isDraft,url,reviewDecision,mergeable,mergeStateStatus,baseRefName,headRefName,headRefOid,updatedAt,statusCheckRollup";
const SEARCH_FIELDS: &str = "number,title,repository,state,isDraft,updatedAt,url";
const LIST_FIELDS: &str = "number,title,state,isDraft,updatedAt,url,headRefName,statusCheckRollup";
const REPO_FIELDS: &str =
    "nameWithOwner,mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed,defaultBranchRef";
/// Fields read of one pull request's detail (§X6.1): [`PR_FIELDS`] and the
/// description, files and conversation.
const DETAIL_FIELDS: &str = "number,title,state,isDraft,url,reviewDecision,mergeable,mergeStateStatus,baseRefName,headRefName,headRefOid,updatedAt,statusCheckRollup,author,body,additions,deletions,changedFiles,files,comments,reviews";

const CALL_LIMIT: Duration = Duration::from_secs(20);
const WRITE_LIMIT: Duration = Duration::from_secs(60);
const DIFF_LIMIT: Duration = Duration::from_secs(30);
const MAX_GH_OUT: usize = 1 << 20;
const STATE_FOR: Duration = Duration::from_secs(300);
const PR_FOR: Duration = Duration::from_secs(60);
const LIST_FOR: Duration = Duration::from_secs(30);
const MAX_HOSTS: usize = 8;
const MAX_CHECKS: usize = 100;
const MAX_ROWS: usize = 50;
const MAX_PR_TITLE: usize = 256;
const MAX_PR_BODY: usize = 32_768;
const MAX_URL: usize = 512;
const KEPT: usize = 256;
/// A pull request's detail is kept a minute, for at most 8 pull requests.
const DETAIL_FOR: Duration = Duration::from_secs(60);
const DETAILS_KEPT: usize = 8;
/// A pull request's diff is kept whole 10 minutes, for at most 2.
const DIFF_FOR: Duration = Duration::from_secs(600);
const DIFFS_KEPT: usize = 2;
/// One part of a repository's name: `owner`, `name` or the host.
const MAX_REPO_PART: usize = 100;

/// How a pull request is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Squash,
    Merge,
    Rebase,
}

/// The merge methods a repository allows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Methods {
    pub squash: bool,
    pub merge: bool,
    pub rebase: bool,
}

impl Methods {
    pub fn allows(self, method: Method) -> bool {
        match method {
            Method::Squash => self.squash,
            Method::Merge => self.merge,
            Method::Rebase => self.rebase,
        }
    }
}

/// Which Pull Requests list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Show {
    Mine,
    Review,
    Folder,
}

/// A pull request to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPr {
    pub title: String,
    pub body: String,
    /// A remote branch's name, from `Refs`; `None`: the repository's default.
    pub base: Option<String>,
    pub draft: bool,
}

/// One `gh` command of the closed list (§SC4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    Version,
    Auth,
    OfBranch {
        branch: String,
    },
    Create {
        branch: String,
        base: Option<String>,
        title: String,
        draft: bool,
    },
    SearchMine,
    SearchReview,
    OpenHere,
    RepoView,
    Ready {
        number: u32,
    },
    /// Pinned to the head commit the person was shown; never `--auto`,
    /// `--admin` or a branch deletion.
    Merge {
        number: u32,
        method: Method,
        head: String,
    },
    /// One pull request with its description, files and conversation; `repo`
    /// is [`repo_ok`].
    View {
        repo: String,
        number: u32,
    },
    /// One pull request's unified diff, without colour.
    Diff {
        repo: String,
        number: u32,
    },
}

/// The arguments after the binary.
pub(crate) fn gh_argv(ask: &Ask) -> Vec<OsString> {
    let words = |w: &[&str]| w.iter().map(OsString::from).collect::<Vec<_>>();
    match ask {
        Ask::Version => words(&["--version"]),
        Ask::Auth => words(&["auth", "status", "--json", "hosts"]),
        Ask::OfBranch { branch } => {
            let mut v = words(&["pr", "list", "--head"]);
            v.push(branch.into());
            v.extend(words(&["--state", "all", "--limit", "5", "--json", PR_FIELDS]));
            v
        }
        Ask::Create { branch, base, title, draft } => {
            let mut v = words(&["pr", "create", "--head"]);
            v.push(branch.into());
            if let Some(base) = base {
                v.push("--base".into());
                v.push(base.into());
            }
            v.push(format!("--title={title}").into());
            v.extend(words(&["--body-file", "-"]));
            if *draft {
                v.push("--draft".into());
            }
            v
        }
        Ask::SearchMine => words(&[
            "search",
            "prs",
            "--author=@me",
            "--state=open",
            "--limit",
            "50",
            "--json",
            SEARCH_FIELDS,
        ]),
        Ask::SearchReview => words(&[
            "search",
            "prs",
            "--review-requested=@me",
            "--state=open",
            "--limit",
            "50",
            "--json",
            SEARCH_FIELDS,
        ]),
        Ask::OpenHere => words(&["pr", "list", "--state", "open", "--limit", "50", "--json", LIST_FIELDS]),
        Ask::RepoView => words(&["repo", "view", "--json", REPO_FIELDS]),
        Ask::Ready { number } => {
            let mut v = words(&["pr", "ready"]);
            v.push(number.to_string().into());
            v
        }
        Ask::Merge { number, method, head } => {
            let mut v = words(&["pr", "merge"]);
            v.push(number.to_string().into());
            v.push(
                match method {
                    Method::Squash => "--squash",
                    Method::Merge => "--merge",
                    Method::Rebase => "--rebase",
                }
                .into(),
            );
            v.push("--match-head-commit".into());
            v.push(head.into());
            v
        }
        Ask::View { repo, number } => {
            let mut v = words(&["pr", "view"]);
            v.push(number.to_string().into());
            v.push("--repo".into());
            v.push(repo.into());
            v.extend(words(&["--json", DETAIL_FIELDS]));
            v
        }
        Ask::Diff { repo, number } => {
            let mut v = words(&["pr", "diff"]);
            v.push(number.to_string().into());
            v.push("--repo".into());
            v.push(repo.into());
            v.extend(words(&["--color", "never"]));
            v
        }
    }
}

impl Ask {
    fn limit(&self) -> Duration {
        match self {
            Ask::Create { .. } | Ask::Merge { .. } => WRITE_LIMIT,
            Ask::Diff { .. } => DIFF_LIMIT,
            _ => CALL_LIMIT,
        }
    }

    /// Bytes of standard output kept; past them the process group is killed.
    fn cap(&self) -> usize {
        match self {
            Ask::Diff { .. } => MAX_PR_DIFF,
            _ => MAX_GH_OUT,
        }
    }

    /// Names in argv that must not read as an option.
    fn sound(&self) -> bool {
        let name = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.contains('\0') && s.len() <= 255;
        match self {
            Ask::OfBranch { branch } => name(branch),
            Ask::Create { branch, base, title, .. } => {
                name(branch) && base.as_deref().is_none_or(name) && !title.contains('\0')
            }
            Ask::Ready { number } => *number > 0,
            Ask::Merge { number, head, .. } => *number > 0 && crate::host::git::oid_ok(head),
            Ask::View { repo, number } | Ask::Diff { repo, number } => *number > 0 && repo_ok(repo),
            _ => true,
        }
    }
}

/// What one `gh` call printed.
#[derive(Debug)]
struct Said {
    code: Option<i32>,
    stdout: Vec<u8>,
    /// A diff passed its cap: `stdout` is its start (other calls fail instead).
    over: bool,
    /// Its error output says GitHub found the diff too large to send.
    too_large: bool,
}

impl Scm {
    /// Whether `gh` can be used (§SC4.2): read on first use, kept 5
    /// minutes, read again on `refresh` and after a signed-out answer.
    pub async fn gh_state(&self, refresh: bool) -> GhState {
        {
            let cached = self.gh.cached.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((at, state)) = &cached.state
                && !refresh
                && at.elapsed() < STATE_FOR
                && state.gh != GhUse::SignedOut
            {
                return state.clone();
            }
        }
        let state = self.read_gh_state().await;
        let mut cached = self.gh.cached.lock().unwrap_or_else(PoisonError::into_inner);
        cached.state = Some((Instant::now(), state.clone()));
        state
    }

    async fn read_gh_state(&self) -> GhState {
        let mut state = GhState { checked_ms: now_ms(), ..GhState::default() };
        let Some(bin) = self.gh.find() else {
            self.gh.cached.lock().unwrap_or_else(PoisonError::into_inner).bin = None;
            return state;
        };
        self.gh.cached.lock().unwrap_or_else(PoisonError::into_inner).bin = Some(bin);
        let cwd = self.gh.home.clone();
        match self.gh_raw(&Ask::Version, &cwd, None, None).await {
            Ok(said) if said.code == Some(0) => state.version = version(&said.stdout),
            Ok(_) | Err(_) => {
                state.gh = GhUse::Old;
                return state;
            }
        }
        state.gh = match self.gh_raw(&Ask::Auth, &cwd, None, None).await {
            Ok(said) => {
                state.hosts = signed_in_hosts(&said.stdout);
                if state.hosts.is_empty() { GhUse::SignedOut } else { GhUse::Ok }
            }
            Err(e) if e.reason == Reason::OldGh => GhUse::Old,
            Err(_) => GhUse::SignedOut,
        };
        state
    }

    /// The branch's pull request (§SC4.3): the newest open one, else the
    /// newest; `None` when it has none. Kept 60 seconds.
    pub async fn pr_for_branch(
        &self,
        spot: &Spot,
        status: &GitStatus,
        refresh: bool,
    ) -> Result<Option<PrInfo>, ScmError> {
        let branch = status.branch.clone().ok_or(ScmError::new(Reason::Detached))?;
        self.on_github(spot, status).await?;
        let key = (spot.common_dir().to_owned(), branch.clone());
        if !refresh {
            let prs = self.gh.prs.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((at, pr)) = prs.get(&key)
                && at.elapsed() < PR_FOR
            {
                return Ok(pr.clone());
            }
        }
        let said = self.gh_call(&Ask::OfBranch { branch }, spot.folder(), None, None).await?;
        let hosts = self.gh.hosts();
        let prs: Vec<GhPr> =
            serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
        let pr = choose(prs.into_iter().filter_map(|p| pr_info(p, &hosts)).collect());
        let mut cache = self.gh.prs.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= KEPT {
            cache.retain(|_, (at, _)| at.elapsed() < PR_FOR);
        }
        cache.insert(key, (Instant::now(), pr.clone()));
        Ok(pr)
    }

    /// The last pull request read for the branch, however old (shown with
    /// `why: "network"` when GitHub can't be reached).
    pub fn cached_pr(&self, spot: &Spot, branch: &str) -> Option<PrInfo> {
        let prs = self.gh.prs.lock().unwrap_or_else(PoisonError::into_inner);
        prs.get(&(spot.common_dir().to_owned(), branch.to_owned())).and_then(|(_, pr)| pr.clone())
    }

    /// Opens a pull request for the pushed branch (§SC4.3). `gh`'s lines go
    /// to `out`.
    pub async fn pr_create(
        &self,
        spot: &Spot,
        status: &GitStatus,
        new: &NewPr,
        out: &Lines,
    ) -> Result<PrInfo, ScmError> {
        let title = new.title.trim();
        if title.is_empty() || title.len() > MAX_PR_TITLE || title.contains(['\0', '\n', '\r']) {
            return Err(ScmError::new(Reason::BadRequest));
        }
        if new.body.len() > MAX_PR_BODY || new.body.contains('\0') {
            return Err(ScmError::new(Reason::BadRequest));
        }
        let branch = status.branch.clone().ok_or(ScmError::new(Reason::Detached))?;
        if status.upstream.is_none() || status.ahead != Some(0) {
            return Err(ScmError::new(Reason::NotPushed));
        }
        self.on_github(spot, status).await?;
        let base = match &new.base {
            None => None,
            Some(base) => {
                let rows = self.known_refs(spot).await?;
                let row = rows
                    .iter()
                    .find(|r| r.remote.is_some() && (&r.name == base || &r.short == base))
                    .ok_or(ScmError::new(Reason::NotFound))?;
                Some(row.short.clone())
            }
        };
        if let Some(open) = self.pr_for_branch(spot, status, true).await?
            && open.state == PrState::Open
        {
            return Err(ScmError::new(Reason::PrExists));
        }
        let ask = Ask::Create { branch: branch.clone(), base, title: title.to_owned(), draft: new.draft };
        let said = self.gh_call(&ask, spot.folder(), Some(new.body.clone().into_bytes()), Some(out)).await;
        self.gh.forget_pr(spot, &branch);
        let said = said?;
        let hosts = self.gh.hosts();
        let number = String::from_utf8_lossy(&said.stdout)
            .lines()
            .rev()
            .find(|l| https_on(l.trim(), &hosts))
            .and_then(|l| l.trim().rsplit('/').next().and_then(|n| n.parse::<u32>().ok()));
        let said = self.gh_call(&Ask::OfBranch { branch }, spot.folder(), None, None).await?;
        let prs: Vec<GhPr> =
            serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
        let prs: Vec<PrInfo> = prs.into_iter().filter_map(|p| pr_info(p, &hosts)).collect();
        let found = match number {
            Some(n) => prs.into_iter().find(|p| p.number == n),
            None => choose(prs).filter(|p| p.state == PrState::Open),
        };
        found.ok_or(ScmError::new(Reason::Failed))
    }

    /// The merge methods the repository allows (read when the merge dialog opens).
    pub async fn pr_methods(&self, spot: &Spot) -> Result<Methods, ScmError> {
        self.usable().await?;
        let said = self.gh_call(&Ask::RepoView, spot.folder(), None, None).await?;
        let repo: GhRepo = serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
        Ok(Methods {
            squash: repo.squash_merge_allowed,
            merge: repo.merge_commit_allowed,
            rebase: repo.rebase_merge_allowed,
        })
    }

    /// Merges pull request `number` with `method`, pinned to `head`, the
    /// commit the person confirmed (§SC4.3): a push in between fails the
    /// merge instead of merging something unseen. The method must be one the
    /// repository allows. `gh`'s lines go to `out`; the host asks first.
    pub async fn pr_merge(
        &self,
        spot: &Spot,
        number: u32,
        method: Method,
        head: &str,
        out: &Lines,
    ) -> Result<(), ScmError> {
        if number == 0 || !crate::host::git::oid_ok(head) {
            return Err(ScmError::new(Reason::BadRequest));
        }
        if !self.pr_methods(spot).await?.allows(method) {
            return Err(ScmError::new(Reason::NotAllowed));
        }
        let ask = Ask::Merge { number, method, head: head.to_owned() };
        let said = self.gh_call(&ask, spot.folder(), None, Some(out)).await;
        self.gh.forget_repo(spot);
        said.map(drop)
    }

    /// Marks a draft pull request ready for review.
    pub async fn pr_ready(&self, spot: &Spot, number: u32) -> Result<(), ScmError> {
        if number == 0 {
            return Err(ScmError::new(Reason::BadRequest));
        }
        self.usable().await?;
        let said = self.gh_call(&Ask::Ready { number }, spot.folder(), None, None).await;
        self.gh.forget_repo(spot);
        said.map(drop)
    }

    /// The Pull Requests list (§SC4.4): at most 50 rows, kept 30 seconds.
    /// `Folder` needs the folder's `spot`.
    pub async fn pr_list(
        &self,
        show: Show,
        spot: Option<&Spot>,
        refresh: bool,
    ) -> Result<Vec<PrRow>, ScmError> {
        self.usable().await?;
        let key = (show, spot.map(|s| s.common_dir().to_owned()).filter(|_| show == Show::Folder));
        if !refresh {
            let lists = self.gh.lists.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((at, rows)) = lists.get(&key)
                && at.elapsed() < LIST_FOR
            {
                return Ok(rows.clone());
            }
        }
        let hosts = self.gh.hosts();
        let rows = match show {
            Show::Mine | Show::Review => {
                let ask = if show == Show::Mine { Ask::SearchMine } else { Ask::SearchReview };
                let cwd = spot.map_or_else(|| self.gh.home.clone(), |s| s.folder().to_owned());
                let said = self.gh_call(&ask, &cwd, None, None).await?;
                let found: Vec<GhFound> =
                    serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
                found.into_iter().filter_map(|f| found_row(f, &hosts)).take(MAX_ROWS).collect::<Vec<_>>()
            }
            Show::Folder => {
                let spot = spot.ok_or(ScmError::new(Reason::BadRequest))?;
                let remotes = self.known_remotes(spot).await?;
                let repo = remotes.iter().find_map(|(_, url)| github_repo(url, &hosts)).map(|g| g.repo);
                let said = self.gh_call(&Ask::OpenHere, spot.folder(), None, None).await?;
                let prs: Vec<GhPr> =
                    serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
                prs.into_iter()
                    .filter_map(|p| here_row(p, repo.as_deref().unwrap_or(""), &hosts))
                    .take(MAX_ROWS)
                    .collect()
            }
        };
        let mut lists = self.gh.lists.lock().unwrap_or_else(PoisonError::into_inner);
        if lists.len() >= KEPT {
            lists.clear();
        }
        lists.insert(key, (Instant::now(), rows.clone()));
        Ok(rows)
    }

    /// Refuses unless `gh` is there and signed in.
    async fn usable(&self) -> Result<GhState, ScmError> {
        let state = self.gh_state(false).await;
        match state.gh {
            GhUse::Ok => Ok(state),
            GhUse::Missing => Err(ScmError::new(Reason::NoGh)),
            GhUse::SignedOut => Err(ScmError::new(Reason::SignedOut)),
            GhUse::Old => Err(ScmError::new(Reason::OldGh)),
        }
    }

    /// Refuses unless `gh` can be used and the push remote is on a host it
    /// is signed in to.
    async fn on_github(&self, spot: &Spot, status: &GitStatus) -> Result<GitHub, ScmError> {
        let state = self.usable().await?;
        let remotes = self.known_remotes(spot).await?;
        let upstream_ref = status.upstream.as_ref().map(|u| format!("refs/remotes/{u}"));
        let upstream_remote = upstream_ref.as_deref().and_then(|u| remote_of(u, &remotes));
        let remote = super::pick_remote(&remotes, upstream_remote.as_deref(), None)
            .map_err(|_| ScmError::new(Reason::NotGithub))?;
        let url = remotes.iter().find(|(n, _)| *n == remote).map(|(_, u)| u.as_str()).unwrap_or("");
        github_repo(url, &state.hosts).ok_or(ScmError::new(Reason::NotGithub))
    }

    /// Runs one `gh` call; a non-zero exit is an error: exit 4 is signed
    /// out (and flips the state), an unknown flag or command is an old `gh`,
    /// anything else is GitHub not reached.
    async fn gh_call(
        &self,
        ask: &Ask,
        cwd: &Path,
        input: Option<Vec<u8>>,
        out: Option<&Lines>,
    ) -> Result<Said, ScmError> {
        let said = self.gh_raw(ask, cwd, input, out).await?;
        match said.code {
            Some(0) => Ok(said),
            _ => Err(ScmError::new(if out.is_some() { Reason::Failed } else { Reason::Network })),
        }
    }

    async fn gh_raw(
        &self,
        ask: &Ask,
        cwd: &Path,
        input: Option<Vec<u8>>,
        out: Option<&Lines>,
    ) -> Result<Said, ScmError> {
        if !ask.sound() {
            return Err(ScmError::new(Reason::BadRequest));
        }
        let bin = self.gh.cached.lock().unwrap_or_else(PoisonError::into_inner).bin.clone();
        let Some(bin) = bin.or_else(|| self.gh.find()) else { return Err(ScmError::new(Reason::NoGh)) };
        let _one = self.gh.one.lock().await;
        let home = self.home().map(str::to_owned);
        let mut on_line = |raw: &[u8]| {
            if let Some(out) = out {
                out.push(&clean::line(raw, home.as_deref()));
            }
        };
        let program = Program {
            bin: &bin,
            args: gh_argv(ask),
            env: &self.gh.env,
            cwd: cwd.to_owned(),
            input,
            limit: ask.limit(),
            cap: ask.cap(),
        };
        let sink: LineSink<'_> = &mut on_line;
        let ran = run_program(program, out.is_some().then_some(sink))
            .await
            .map_err(|_| ScmError::new(Reason::NoGh))?;
        let (code, stdout, over, stderr) = match ran {
            Ran::Exited { code, stdout, over, stderr } => (code, stdout, over, stderr),
            Ran::Late => {
                tracing::debug!("gh took too long");
                return Err(ScmError::new(if out.is_some() { Reason::Failed } else { Reason::Network }));
            }
        };
        let stderr = String::from_utf8_lossy(&stderr);
        if *ask != Ask::Auth {
            let first = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            tracing::debug!(code = ?code, "gh: {}", clean::line(first.as_bytes(), home.as_deref()));
        }
        if code == Some(4) {
            self.gh.set_use(GhUse::SignedOut);
            return Err(ScmError::new(Reason::SignedOut));
        }
        if code == Some(1) && (stderr.contains("unknown flag") || stderr.contains("unknown command")) {
            self.gh.set_use(GhUse::Old);
            return Err(ScmError::new(Reason::OldGh));
        }
        let diff = matches!(ask, Ask::Diff { .. });
        if over && !diff {
            return Err(ScmError::new(Reason::Failed));
        }
        let too_large = diff && code != Some(0) && says_too_large(&stderr);
        Ok(Said { code, stdout, over, too_large })
    }
}

/// `statusCheckRollup` mapped by §SC4.1's table: at most 100 kept, failing
/// first; the counts are over every entry. Nothing unrecognised is a pass.
fn checks(rollup: &[Value], hosts: &[String]) -> (Vec<Check>, CheckCounts) {
    let mut all: Vec<Check> = rollup.iter().map(|entry| check(entry, hosts)).collect();
    let mut counts = CheckCounts::default();
    for c in &all {
        match c.state {
            CheckState::Pass => counts.pass += 1,
            CheckState::Fail => counts.fail += 1,
            CheckState::Pending => counts.pending += 1,
            CheckState::Skipped | CheckState::Cancelled => {}
        }
    }
    all.sort_by_key(|c| c.state);
    all.truncate(MAX_CHECKS);
    (all, counts)
}

fn check(entry: &Value, hosts: &[String]) -> Check {
    let field = |k: &str| entry.get(k).and_then(Value::as_str).unwrap_or("");
    let (name, state, url) = match field("__typename") {
        "CheckRun" => {
            let state = if field("status") == "COMPLETED" {
                match field("conclusion") {
                    "SUCCESS" | "NEUTRAL" => CheckState::Pass,
                    "FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => CheckState::Fail,
                    "SKIPPED" => CheckState::Skipped,
                    "CANCELLED" => CheckState::Cancelled,
                    _ => CheckState::Pending,
                }
            } else {
                CheckState::Pending
            };
            let name = clean::text(field("name"), 120);
            let workflow = clean::text(field("workflowName"), 120);
            let both = format!("{workflow} / {name}");
            let shown = if !workflow.is_empty() && both.len() <= 120 { both } else { name };
            (shown, state, field("detailsUrl"))
        }
        "StatusContext" => {
            let state = match field("state") {
                "SUCCESS" => CheckState::Pass,
                "FAILURE" | "ERROR" => CheckState::Fail,
                _ => CheckState::Pending,
            };
            (clean::text(field("context"), 120), state, field("targetUrl"))
        }
        _ => (clean::text(field("name"), 120), CheckState::Pending, ""),
    };
    let name = if name.is_empty() { "check".to_owned() } else { name };
    Check { name, state, url: https_on(url, hosts).then(|| url.to_owned()) }
}

#[cfg(test)]
mod tests;
