// SPDX-License-Identifier: MPL-2.0
//! The wire's words as enums.

use g7link_core as core;

/// Whether the thread's folder is a repository G7 works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentRepo {
    Ok,
    /// "This folder isn't a git repository."
    None,
    /// "Git won't work in this folder. It says the folder isn't safe."
    Refused,
    /// "Git isn't installed on %1."
    NoGit,
}

impl AgentRepo {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::repo;
        Some(match word {
            repo::OK => Self::Ok,
            repo::NONE => Self::None,
            repo::REFUSED => Self::Refused,
            repo::NO_GIT => Self::NoGit,
            _ => return Option::None,
        })
    }
}

/// What git is in the middle of: "A %1 is in progress here. Finish it in a terminal."
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentGitDoing {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

impl AgentGitDoing {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::doing;
        Some(match word {
            doing::MERGE => Self::Merge,
            doing::REBASE => Self::Rebase,
            doing::CHERRY_PICK => Self::CherryPick,
            doing::REVERT => Self::Revert,
            doing::BISECT => Self::Bisect,
            _ => return None,
        })
    }
}

/// A changed file's state (the letters M, A, D, R, U, C of the diff view).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentGitFileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// Its type changed (a file became a link).
    Type,
    /// New, not tracked yet ("New", or "New folder").
    Untracked,
    Conflict,
}

impl AgentGitFileStatus {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::file_status;
        Some(match word {
            file_status::ADDED => Self::Added,
            file_status::MODIFIED => Self::Modified,
            file_status::DELETED => Self::Deleted,
            file_status::RENAMED => Self::Renamed,
            file_status::TYPE => Self::Type,
            file_status::UNTRACKED => Self::Untracked,
            file_status::CONFLICT => Self::Conflict,
            _ => return None,
        })
    }
}

/// How much of a file's change the user staged already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentGitStaged {
    Staged,
    PartlyStaged,
    NotStaged,
}

impl AgentGitStaged {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::staged;
        Some(match word {
            staged::ALL_OF_IT => Self::Staged,
            staged::PART => Self::PartlyStaged,
            staged::NONE => Self::NotStaged,
            _ => return None,
        })
    }
}

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentJobKind {
    Commit,
    Push,
    Fetch,
    Switch,
    /// A new worktree, made on the PC.
    Worktree,
    PrCreate,
    /// A merge, made on the PC.
    PrMerge,
}

impl AgentJobKind {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::kind;
        Some(match word {
            kind::COMMIT => Self::Commit,
            kind::PUSH => Self::Push,
            kind::FETCH => Self::Fetch,
            kind::SWITCH => Self::Switch,
            kind::WORKTREE => Self::Worktree,
            kind::PR_CREATE => Self::PrCreate,
            kind::PR_MERGE => Self::PrMerge,
            _ => return None,
        })
    }
}

/// Where a job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentJobPhase {
    Running,
    Done,
    /// `error` says why.
    Failed,
    Stopped,
}

impl AgentJobPhase {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::phase;
        Some(match word {
            phase::RUNNING => Self::Running,
            phase::DONE => Self::Done,
            phase::FAILED => Self::Failed,
            phase::STOPPED => Self::Stopped,
            _ => return None,
        })
    }
}

/// Why a reviewed file can't be committed from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentUnreadable {
    /// "Too large to read here. Commit it on %1."
    Large,
    /// An untracked folder: this phone sees only its names, never its files'
    /// bytes, so it's committed on the PC.
    Folder,
}

/// What "Ask <agent> to write it" is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentWritePurpose {
    Commit,
    Pr,
}

impl AgentWritePurpose {
    pub(super) fn wire(self) -> &'static str {
        use core::git::purpose;
        match self {
            Self::Commit => purpose::COMMIT,
            Self::Pr => purpose::PR,
        }
    }

    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::git::purpose;
        Some(match word {
            purpose::COMMIT => Self::Commit,
            purpose::PR => Self::Pr,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentPrState {
    Open,
    Merged,
    Closed,
}

impl AgentPrState {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::pr::state;
        Some(match word {
            state::OPEN => Self::Open,
            state::MERGED => Self::Merged,
            state::CLOSED => Self::Closed,
            _ => return None,
        })
    }
}

/// A pull request's review decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentPrReview {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentMergeable {
    Yes,
    /// "Has conflicts with %1".
    Conflicts,
    Unknown,
}

/// A check's state; one the PC didn't know is `Pending`, never `Pass`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentCheckState {
    Pass,
    Fail,
    Pending,
    /// Counted in neither passed, failed nor running, nor in "N checks".
    Skipped,
    Cancelled,
}

impl AgentCheckState {
    pub(super) fn from_wire(word: &str) -> Self {
        use core::pr::check;
        match word {
            check::PASS => Self::Pass,
            check::FAIL => Self::Fail,
            check::SKIPPED => Self::Skipped,
            check::CANCELLED => Self::Cancelled,
            _ => Self::Pending,
        }
    }
}

/// The GitHub CLI on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentGhUse {
    Ok,
    /// "Pull requests need the GitHub CLI."
    Missing,
    /// "You're signed out of the GitHub CLI."
    SignedOut,
    /// "Your GitHub CLI is too old for this."
    Old,
}

/// Which pull requests `agent_pr_list` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentPrShow {
    /// "Mine".
    Mine,
    /// "Review requested".
    Review,
    /// "This folder": with `agent_pr_list`'s `folder`, a folder's id from the catalog.
    Folder,
}

/// Why the branch has no pull request to show, or an old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentPrWhy {
    /// "This folder's remote isn't on GitHub."
    NotGithub,
    /// "Push this branch to open a pull request."
    NoUpstream,
    /// "You're not on a branch."
    Detached,
    /// "GitHub couldn't be reached. Showing what was read at %1." (`pr` is that).
    Network,
    /// "This folder isn't a git repository."
    NotRepo,
    /// "This pull request is too large to show here."
    TooLarge,
    /// The thread's branch has no pull request.
    NoPr,
}

impl AgentPrWhy {
    pub(super) fn from_wire(word: &str) -> Option<Self> {
        use core::pr::why;
        Some(match word {
            why::NOT_GITHUB => Self::NotGithub,
            why::NO_UPSTREAM => Self::NoUpstream,
            why::DETACHED => Self::Detached,
            why::NETWORK => Self::Network,
            why::NOT_REPO => Self::NotRepo,
            why::TOO_LARGE => Self::TooLarge,
            why::NO_PR => Self::NoPr,
            _ => return None,
        })
    }
}
