// SPDX-License-Identifier: MPL-2.0
//! Who may ask for what (§SC5.1).

use super::DONE_ON_LINK;
use crate::api::*;
use crate::host::threads::err;

// ---- Who may ask (§SC5.1) ----

/// A row of §SC5.1's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ask {
    /// Status, patch, review, branches, a job, `gh.status`, `pr.view`, `pr.list`.
    Read,
    Fetch,
    Commit,
    /// A push, or a pull request opened (a phone's needs its `agent_push`, which the PC's core checks).
    Push,
    /// Create a branch, or switch a clean folder.
    Branch,
    /// Switch with changes.
    Carry,
    /// Start a thread in a new worktree.
    NewWorktree,
    ListWorktrees,
    RemoveWorktree,
    /// Merge, mark ready, the merge methods.
    Merge,
    FollowRemote,
}

impl Ask {
    pub const ALL: [Ask; 11] = [
        Ask::Read,
        Ask::Fetch,
        Ask::Commit,
        Ask::Push,
        Ask::Branch,
        Ask::Carry,
        Ask::NewWorktree,
        Ask::ListWorktrees,
        Ask::RemoveWorktree,
        Ask::Merge,
        Ask::FollowRemote,
    ];
}

/// Whether a connection of `kind`, asking for `by`, may do `ask`. A phone
/// (`by` a phone) reaches the host only through G7 Link. An Act is a
/// person's request: never the bridge's, the CLI's or a test connection's.
pub fn may(kind: ClientKind, by: Option<&Origin>, ask: Ask) -> bool {
    let phone = by.is_some_and(|b| b.kind == OriginKind::Phone);
    if kind == ClientKind::Bridge || (phone && kind != ClientKind::Link) {
        return false;
    }
    let pc = matches!(kind, ClientKind::Link | ClientKind::Launcher);
    match ask {
        Ask::Read => true,
        Ask::Fetch | Ask::Commit | Ask::Push | Ask::Branch => pc,
        Ask::NewWorktree | Ask::ListWorktrees | Ask::FollowRemote => pc && !phone,
        Ask::Carry | Ask::RemoveWorktree | Ask::Merge => kind == ClientKind::Link && !phone,
    }
}

/// [`may`], as the error a refused row answers.
pub(crate) fn check_may(kind: ClientKind, by: Option<&Origin>, ask: Ask) -> Result<(), RpcError> {
    if by.is_some_and(|b| !b.is_valid()) {
        return Err(err(ErrorCode::BadRequest, "Bad origin."));
    }
    if may(kind, by, ask) { Ok(()) } else { Err(err(ErrorCode::Denied, DONE_ON_LINK)) }
}
