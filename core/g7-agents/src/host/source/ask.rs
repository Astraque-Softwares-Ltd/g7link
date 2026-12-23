// SPDX-License-Identifier: MPL-2.0
//! What "Ask <agent>" to write or review it sends, and the answer made to fit.

use std::sync::Arc;

use super::wording::{pr_link, repo_key, repo_of};
use super::{DONE_ON_LINK, THREAD_BUSY, name_ok, read_only, refusal};
use crate::api::*;
use crate::host::Host;
use crate::host::threads::{emit_state, err};

// ---- Text ----

/// The agent's answer as the commit or pull-request field takes it
/// (§SC5.4): the first fenced block's content when it has one, a leading
/// "Subject:" taken off, cleaned and cut to [`MAX_WROTE`] bytes.
pub fn wrote_text(answer: &str) -> String {
    let fenced = first_fence(answer);
    let text = fenced.as_deref().unwrap_or(answer).trim();
    let text = match text.get(..8) {
        Some(head) if head.eq_ignore_ascii_case("subject:") => text[8..].trim_start(),
        _ => text,
    };
    clean_cut(text.trim(), MAX_WROTE).0
}

/// The lines between the first fence and the next fence of the same kind.
fn first_fence(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let fence_char = |line: &str| {
        let t = line.trim_start();
        ["```", "~~~"].iter().find(|f| t.starts_with(**f)).and_then(|f| f.chars().next())
    };
    let open = lines.iter().position(|l| fence_char(l).is_some())?;
    let mark = fence_char(lines[open])?;
    let rest = lines.get(open + 1..)?;
    let close = rest.iter().position(|l| {
        let t = l.trim();
        t.len() >= 3 && t.chars().all(|c| c == mark)
    })?;
    Some(rest[..close].join("\n"))
}

/// A pull request's base as `scm` looks it up: `origin/main` as it came,
/// `main` (how the launcher names it) as the push remote's branch.
pub fn base_ref(base: &str, push_remote: &str, remotes: &[&str]) -> String {
    let named = remotes
        .iter()
        .any(|r| base.strip_prefix(r).and_then(|rest| rest.strip_prefix('/')).is_some_and(|b| !b.is_empty()));
    if named || push_remote.is_empty() { base.to_owned() } else { format!("{push_remote}/{base}") }
}

/// The message "Ask <agent> to write it" sends (§SC5.4); `None` for a
/// review, whose message is [`review_text`].
pub fn ask_text(purpose: Purpose, branch: &str, base: Option<&str>) -> Option<String> {
    match purpose {
        Purpose::Commit => Some(ASK_COMMIT_TEXT.to_owned()),
        Purpose::Pr => {
            Some(ASK_PR_TEXT.replace("%1", branch).replace("%2", base.unwrap_or(ASK_PR_DEFAULT_BASE)))
        }
        Purpose::Review => None,
    }
}

/// The message "Ask <agent> to review it" sends (§X6.4): the number, and
/// the link the host built from the repository's parts. Nothing else of the
/// pull request.
pub fn review_text(number: u32, link: &str) -> String {
    ASK_REVIEW_TEXT.replace("%1", &number.to_string()).replace("%2", link)
}

impl Host {
    // ---- "Ask <agent> to write it" (§SC5.4) ----

    /// `thread.send { purpose }` made into the message it sends: refused
    /// unless the thread is idle with nothing queued. The last answer goes,
    /// except for a review, which leaves it.
    pub(crate) async fn ask_params(
        self: &Arc<Self>,
        mut p: ThreadSendParams,
    ) -> Result<ThreadSendParams, RpcError> {
        let Some(purpose) = p.purpose else {
            if p.pr.is_some() {
                return Err(refusal(ErrorCode::BadRequest, "bad_request"));
            }
            return Ok(p);
        };
        if !p.text.is_empty() || !p.images.is_empty() {
            return Err(err(ErrorCode::BadRequest, "Ask without text: G7 sends its own."));
        }
        if purpose == Purpose::Review {
            return self.review_params(p).await;
        }
        if p.pr.is_some() {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        if p.base.as_deref().is_some_and(|b| !name_ok(b, MAX_BRANCH_NAME)) {
            return Err(refusal(ErrorCode::BadRequest, "not_found"));
        }
        let w = self.git_where(&p.thread_id)?;
        if w.readonly {
            return Err(read_only());
        }
        if w.running || w.queued {
            return Err(refusal(ErrorCode::Busy, THREAD_BUSY));
        }
        let branch = w.branch.unwrap_or_else(|| "this branch".to_owned());
        // `main` (the launcher's) or `origin/main` (a remote's, as listed): the branch's own name.
        let remotes: Vec<String> = self
            .source
            .lock_known()
            .get(&p.thread_id)
            .map(|k| k.status.remotes.iter().map(|r| r.name.clone()).collect())
            .unwrap_or_default();
        let base = p.base.as_deref().map(|b| {
            remotes
                .iter()
                .find_map(|r| b.strip_prefix(r.as_str()).and_then(|rest| rest.strip_prefix('/')))
                .filter(|rest| !rest.is_empty())
                .unwrap_or(b)
        });
        let Some(text) = ask_text(purpose, &branch, base) else {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        };
        p.text = text;
        let mut reg = self.lock_reg();
        if let Some(entry) = reg.threads.get_mut(&p.thread_id)
            && entry.info.wrote.take().is_some()
        {
            emit_state(self, entry);
        }
        Ok(p)
    }

    /// `thread.send { purpose: review, pr }` (§X6.4): the thread idle, not
    /// read-only, its folder on a repository whose pull request `pr` the host
    /// knows. The message is [`ASK_REVIEW_TEXT`] with the number and a link
    /// the host builds; `wrote` is left as it is.
    async fn review_params(self: &Arc<Self>, mut p: ThreadSendParams) -> Result<ThreadSendParams, RpcError> {
        let number = p.pr.filter(|n| *n > 0).ok_or_else(|| refusal(ErrorCode::BadRequest, "bad_request"))?;
        if p.base.is_some() {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        let w = self.git_where(&p.thread_id)?;
        if w.readonly {
            return Err(read_only());
        }
        if w.running || w.queued {
            return Err(refusal(ErrorCode::Busy, THREAD_BUSY));
        }
        let (_, status) = self.git_known(&p.thread_id).await?;
        let github = status.github.as_ref().ok_or_else(|| refusal(ErrorCode::BadRequest, "not_github"))?;
        let repo = repo_of(github);
        if !self.pr_known(&repo, number, Some(&p.thread_id)) {
            return Err(refusal(ErrorCode::BadRequest, "not_listed"));
        }
        let link = pr_link(&repo, number).ok_or_else(|| refusal(ErrorCode::BadRequest, "bad_request"))?;
        p.text = review_text(number, &link);
        Ok(p)
    }

    /// `thread.start { purpose: review, pr, repo }` (§X6.4; G7 Link and the
    /// launcher, never for a phone): a listed pull request, a folder that is
    /// a checkout of its repository, no worktree; the prompt is
    /// [`ASK_REVIEW_TEXT`]. A start without `purpose` is as it came.
    pub(crate) async fn review_start(
        self: &Arc<Self>,
        kind: ClientKind,
        mut p: ThreadStartParams,
    ) -> Result<ThreadStartParams, RpcError> {
        let Some(purpose) = p.purpose else {
            if p.pr.is_some() || p.repo.is_some() {
                return Err(refusal(ErrorCode::BadRequest, "bad_request"));
            }
            return Ok(p);
        };
        if p.origin.kind == OriginKind::Phone || !matches!(kind, ClientKind::Link | ClientKind::Launcher) {
            return Err(err(ErrorCode::Denied, DONE_ON_LINK));
        }
        if purpose != Purpose::Review || p.worktree.is_some() || !p.prompt.is_empty() || !p.images.is_empty()
        {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        let (Some(number), Some(repo)) = (p.pr.filter(|n| *n > 0), p.repo.clone()) else {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        };
        let link = pr_link(&repo, number).ok_or_else(|| refusal(ErrorCode::BadRequest, "bad_request"))?;
        if !self.pr_known(&repo, number, None) {
            return Err(refusal(ErrorCode::BadRequest, "not_listed"));
        }
        let status = self.folder_status(&p.folder_id).await?;
        if !status.github.as_ref().is_some_and(|g| repo_key(&repo_of(g)) == repo_key(&repo)) {
            let mut wrong = refusal(ErrorCode::BadRequest, "wrong_repo");
            wrong.message =
                clean_cut(&format!("That folder isn't a checkout of {repo}."), MAX_RPC_ERROR_MESSAGE).0;
            return Err(wrong);
        }
        p.prompt = review_text(number, &link);
        Ok(p)
    }
}
