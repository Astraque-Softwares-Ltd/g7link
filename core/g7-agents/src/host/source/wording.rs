// SPDX-License-Identifier: MPL-2.0
//! The words of source control: refusals, links, and the notice a job leaves.

use super::{JOBS, LIMIT, SHARED_BUSY, THREAD_BUSY};
use crate::api::*;
use crate::host::scm;

/// What a client says for a reason word (§SC9.4's wording, short).
pub fn words(reason: &str) -> &'static str {
    match reason {
        "git_busy" => "Git is busy in this folder. Try again in a moment.",
        "doing" => "Git is in the middle of something here. Finish it in a terminal.",
        "detached" => "You're not on a branch. Create one to keep new commits.",
        "conflicts" => "Some files have conflicts. Resolve them first.",
        "nothing" => "Nothing to commit.",
        "identity" => "Git doesn't know your name and email. Set them in a terminal.",
        "changed" => "The files changed while you were looking.",
        THREAD_BUSY => "Wait until the agent finishes.",
        SHARED_BUSY => "Another thread is working in this folder.",
        JOBS => "Four source-control jobs are running. Try again when one ends.",
        LIMIT => "There are too many worktrees. Remove one in Setup.",
        "hook" => "A hook stopped it.",
        "stopped" => "It was stopped. Some files may be left staged.",
        "slow" => "It took too long.",
        "behind" => "The remote has commits you don't have.",
        "remote_refused" => "The remote refused the push.",
        "sign_in" => "Git couldn't sign in to the remote. Push once from a terminal to set it up.",
        "network" => "The remote couldn't be reached.",
        "pick_remote" => "Choose a remote.",
        "no_remote" => "This repository has no remote.",
        "no_commits" => "No commits yet.",
        "no_upstream" | "not_pushed" => "Push this branch to open a pull request.",
        "dirty" => "This folder has changes.",
        "would_overwrite" => "Git didn't switch: these files would be overwritten. Commit them first.",
        "in_worktree" => "This thread works in its own worktree.",
        "exists" => "A branch with that name exists.",
        "bad_name" => "That name can't be a branch.",
        "not_found" => "That isn't there any more.",
        "bad_message" => "The message must be 1 to 8192 bytes.",
        "large" => "That is too large.",
        "not_repo" => "This folder isn't a git repository.",
        "refused" => "Git won't work in this folder. It says the folder isn't safe.",
        "no_git" => "Git isn't installed on this PC.",
        "not_github" => "This folder's remote isn't on GitHub.",
        "no_gh" => "Pull requests need the GitHub CLI.",
        "signed_out" => "You're signed out of the GitHub CLI.",
        "old_gh" => "Your GitHub CLI is too old for this. Update it.",
        "pr_exists" => "This branch already has a pull request.",
        "not_allowed" => "This repository doesn't allow that way of merging.",
        "unavailable" => "Source control isn't available right now.",
        "not_listed" => "That pull request isn't one G7 has listed. Open it from the list again.",
        "too_large" => "This pull request is too large to show here.",
        "no_pr" => "This branch has no pull request.",
        "wrong_repo" => "That folder isn't a checkout of that repository.",
        "bad_request" => "That request isn't valid.",
        _ => "It didn't go through.",
    }
}

/// A repository as G7 compares it: `owner/name`, or `host/owner/name` off
/// `github.com`, in lower case (GitHub's names aren't case-sensitive).
pub fn repo_key(repo: &str) -> String {
    let lower = repo.to_ascii_lowercase();
    match lower.strip_prefix("github.com/") {
        Some(rest) if rest.contains('/') => rest.to_owned(),
        _ => lower,
    }
}

/// A folder's repository as `pr.list` and `pr.detail` name it.
pub fn repo_of(github: &GitHub) -> String {
    if github.host.eq_ignore_ascii_case("github.com") {
        github.repo.clone()
    } else {
        format!("{}/{}", github.host.to_ascii_lowercase(), github.repo)
    }
}

/// A pull request's page, built from its repository's parts and its
/// number: never a link a client or GitHub gave.
pub fn pr_link(repo: &str, number: u32) -> Option<String> {
    if number == 0 || !scm::gh::repo_ok(repo) {
        return None;
    }
    let parts: Vec<&str> = repo.split('/').collect();
    let (host, owner, name) = match parts.as_slice() {
        [owner, name] => ("github.com".to_owned(), *owner, *name),
        [host, owner, name] => (host.to_ascii_lowercase(), *owner, *name),
        _ => return None,
    };
    Some(format!("https://{host}/{owner}/{name}/pull/{number}"))
}

/// The notice a job that went through leaves in its thread (§SC5.3).
pub fn notice_text(job: &Job) -> Option<(String, NoticeKind)> {
    let result = job.result.as_ref().filter(|_| job.phase == JobPhase::Done)?;
    let (text, kind) = match job.kind {
        JobKind::Commit => {
            let files = result.files.unwrap_or(0);
            let noun = if files == 1 { "file" } else { "files" };
            let subject = result.subject.as_deref().unwrap_or_default();
            (format!("Committed {files} {noun}: {subject}"), NoticeKind::Committed)
        }
        JobKind::Push if !result.up_to_date => {
            let branch = result.branch.as_deref().unwrap_or_default();
            let remote = result.remote.as_deref().unwrap_or_default();
            (format!("Pushed {branch} to {remote}"), NoticeKind::Pushed)
        }
        JobKind::Switch => {
            let branch = result.branch.as_deref().unwrap_or_default();
            let text =
                if result.created { format!("Created {branch}") } else { format!("Switched to {branch}") };
            (text, NoticeKind::Switched)
        }
        JobKind::PrCreate => {
            let number = result.pr.as_ref().map(|p| p.number).or(result.number)?;
            (format!("Opened pull request #{number}"), NoticeKind::PrOpened)
        }
        JobKind::PrMerge => (format!("Merged pull request #{}", result.number?), NoticeKind::PrMerged),
        JobKind::Push | JobKind::Fetch | JobKind::Worktree => return None,
    };
    let text = match phone_name(&job.by) {
        Some(device) => format!("{text} · from {device}"),
        None => text,
    };
    Some((clean_cut(&text, MAX_ITEM_TEXT).0, kind))
}

pub(super) fn phone_name(by: &Origin) -> Option<&str> {
    (by.kind == OriginKind::Phone).then(|| by.device_name.as_deref().unwrap_or("a phone"))
}
