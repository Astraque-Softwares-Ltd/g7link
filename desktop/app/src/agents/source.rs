// SPDX-License-Identifier: GPL-3.0-or-later
//! Source control on the Agents page (phase 4, §SC9.2): the open thread's
//! git status and its strip, the commit box, jobs and their output, branches,
//! push, the branch's pull request, merge and Mark ready, the Pull Requests
//! list, worktrees, Setup's source-control section and the quote chip.
//!
//! The host runs every git and `gh` command; this keeps what the page shows
//! and turns the host's answers into what the page needs. The page maps the
//! reason words to copy. Every act (commit, push, switch, create, merge) runs
//! only when the user pressed its button: never on a timer, never when a
//! turn ends.

use std::collections::BTreeSet;

use g7_agents::api::{
    GhState, GitBranchesResult, GitChangedEvent, GitStatus, Job, MergeMethod, PrListResult, PrMethodsResult,
    PrShow, PrViewResult, Worktree,
};

use super::*;

mod branches;
mod fields;
mod jobs;
mod page_json;
mod pull_request;
mod setup;
mod status;

pub(crate) use branches::{branch_menu, branch_query, new_branch_then_push, switch};
use fields::split_title;
pub(super) use fields::{AskField, commit_blocked, picked_paths, subject_long};
pub(crate) use fields::{branch_name_ok, worktree_branch};
use jobs::{Then, follow, refused};
pub(crate) use jobs::{commit, push, reload, stop};
use page_json::running;
pub(super) use page_json::take_progress;
pub(super) use page_json::{add_folder_strip, git_json, prs_json, setup_json};
#[cfg(test)]
pub(super) use page_json::{checks_line, job_json, job_words};
pub(crate) use page_json::{pr_json, safe_url};
#[cfg(test)]
pub(super) use pull_request::merge_ready;
pub(crate) use pull_request::{
    merge, merge_close, merge_focus, merge_looked, merge_method, merge_open, open_url, pr_create, pr_form,
    prs_close, prs_open, prs_refresh, ready,
};
use pull_request::{method_word, pr_create_now, read_pr};
pub(crate) use setup::{
    creating_clear, read_bases, set_follow_remote, setup_read, start_in_worktree, worktree_remove,
    worktree_remove_open,
};
#[cfg(test)]
pub(super) use status::take_wrote;
pub(crate) use status::{
    ask, connected, field_edited, git_changed, git_progress, panel, read_status, refresh, thread_state, tick,
    tick_all, turn_ended, use_offer, use_title,
};

// ---- Bounds (§SC7.4) ----

/// Job lines the panel keeps.
const KEPT_LINES: usize = api::MAX_JOB_LINES;
/// Job lines a phone gets: the last 40, at most 8 KiB.
const PHONE_JOB_LINES: usize = 40;
const PHONE_JOB_BYTES: usize = 8 * 1024;
/// Files in a phone's status.
const PHONE_FILES: usize = 500;
/// Quote chips in one message, and characters in each.
const MAX_QUOTES: usize = 5;
const MAX_QUOTE_CHARS: usize = 2_000;
/// A new branch name, in bytes (§SC3.1).
const MAX_NEW_BRANCH: usize = 100;
/// A subject longer than this is "long" (never refused).
const SUBJECT_LONG: usize = 72;
/// `git.changed` is read again this long after the last one.
const CHANGED_QUIET: Duration = Duration::from_millis(300);
/// A running job is read this often when its events don't come.
const JOB_EVERY: Duration = Duration::from_secs(1);
/// The branch menu's search waits this long after the last key.
const BRANCH_QUIET: Duration = Duration::from_millis(150);

// ---- The quote chip (§SC9.1) ----

/// Lines of a diff quoted into a message: `path:first–last` and the lines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Quote {
    pub path: String,
    pub first: u32,
    pub last: u32,
    pub text: String,
}

impl Quote {
    /// The text a message carries: the path line, then the lines in a fence
    /// longer than any run of backticks inside them.
    pub fn text_form(&self) -> String {
        let body = self.text.strip_suffix('\n').unwrap_or(&self.text);
        let (mut longest, mut run) = (0, 0);
        for c in body.chars() {
            run = if c == '`' { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        let fence = "`".repeat((longest + 1).max(3));
        format!("{}:{}\u{2013}{}\n{fence}\n{body}\n{fence}", self.path, self.first, self.last)
    }
}

/// The message with each chip's quote before the user's words.
pub(crate) fn with_quotes(quotes: &[Quote], text: &str) -> String {
    if quotes.is_empty() {
        return text.to_owned();
    }
    let mut parts: Vec<String> = quotes.iter().map(Quote::text_form).collect();
    if !text.trim().is_empty() {
        parts.push(text.to_owned());
    }
    parts.join("\n\n")
}

/// One row of a file's diff as a quote needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct QuoteRow {
    /// Old and new line numbers (0: none).
    pub old: u32,
    pub new: u32,
    pub hunk: bool,
    pub text: String,
}

/// The quote of rows `a..=b` (either order); `None` when they hold no
/// line. Hunk headers are left out; a line counts by its new number, a
/// removed one by its old.
pub(crate) fn quote_rows(path: &str, rows: &[QuoteRow], a: usize, b: usize) -> Option<Quote> {
    let (a, b) = (a.min(b), a.max(b).min(rows.len().checked_sub(1)?));
    let picked: Vec<&QuoteRow> = rows.get(a..=b)?.iter().filter(|r| !r.hunk).collect();
    let number = |r: &QuoteRow| if r.new > 0 { r.new } else { r.old };
    let first = number(picked.first()?);
    let last = number(picked.last()?).max(first);
    let joined = picked.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("\n");
    Some(Quote { path: path.to_owned(), first, last, text: joined.chars().take(MAX_QUOTE_CHARS).collect() })
}

// ---- What a phone may get (§SC6.1; the core checks again) ----

/// `st` as a phone may see it: at most 500 files, no folder on this PC
/// named, a worktree by its label and branch only.
pub(crate) fn phone_status(st: &GitStatus) -> GitStatus {
    let mut out = st.clone();
    out.files.retain(|f| !f.path.starts_with('/') && !f.from.as_deref().is_some_and(|p| p.starts_with('/')));
    if out.files.len() > PHONE_FILES {
        out.files.truncate(PHONE_FILES);
        out.more = true;
    }
    for r in out.remotes.iter_mut().filter(|r| r.local) {
        r.label = String::new();
    }
    if let Some(w) = out.worktree.as_mut() {
        w.id = String::new();
    }
    out
}

/// A job as a phone may see it: its last 40 lines, at most 8 KiB.
pub(crate) fn phone_job(job: &Job) -> Job {
    let mut out = job.clone();
    let mut bytes = 0;
    let mut kept: Vec<String> = Vec::new();
    for line in job.lines.iter().rev().take(PHONE_JOB_LINES) {
        if bytes + line.len() > PHONE_JOB_BYTES {
            break;
        }
        bytes += line.len();
        kept.push(line.clone());
    }
    kept.reverse();
    let cut = job.lines.len() - kept.len();
    out.from = job.from + cut as u64;
    out.dropped = job.dropped.saturating_add(u32::try_from(cut).unwrap_or(u32::MAX));
    out.lines = kept;
    out
}

// ---- What the page keeps ----

#[derive(Debug, Default)]
pub(crate) struct BranchMenu {
    pub open: bool,
    pub query: String,
    pub seq: u64,
    pub loading: bool,
    pub list: Option<GitBranchesResult>,
}

#[derive(Debug, Default)]
pub(crate) struct Merge {
    pub number: u32,
    /// The head commit the dialog shows; the merge is pinned to it.
    pub head: String,
    pub methods: Option<PrMethodsResult>,
    pub failed: bool,
    pub method: Option<MergeMethod>,
    pub looked: bool,
    /// The Merge button has the keyboard (reached with Tab).
    pub focused: bool,
}

#[derive(Debug, Default)]
pub(crate) struct PrList {
    pub open: bool,
    pub show: Option<PrShow>,
    pub folder_id: String,
    pub seq: u64,
    pub loading: bool,
    pub rows: Option<PrListResult>,
    pub failed: bool,
    pub read_ms: u64,
}

/// What "Push, then open" opens once the push is done.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewPr {
    pub title: String,
    pub body: String,
    pub base: String,
    pub draft: bool,
}

#[derive(Debug, Default)]
pub(crate) struct PrForm {
    pub open: bool,
    pub title: AskField,
    pub body: AskField,
    pub then_open: Option<NewPr>,
}

/// The open thread's source control.
#[derive(Debug, Default)]
pub(crate) struct Panel {
    pub thread_id: String,
    pub seq: u64,
    pub loading: bool,
    pub status: Option<GitStatus>,
    pub failed: bool,
    /// Paths the user unticked: every file starts ticked.
    pub unticked: BTreeSet<String>,
    pub message: AskField,
    /// The files changed while the user looked: Commit waits for Reload.
    pub stale: bool,
    /// A request refused before it ran: its reason word and lines.
    pub refused: Option<(String, Vec<String>)>,
    pub job: Option<Job>,
    pub fetching: bool,
    pub branches: BranchMenu,
    pub pr: Option<PrViewResult>,
    pub pr_loading: bool,
    pub pr_seq: u64,
    pub form: PrForm,
    pub merge: Option<Merge>,
    /// "New branch first…": the push follows the switch.
    pub push_after_switch: bool,
    /// The remotes to choose from before pushing.
    pub pick_remote: Vec<String>,
}

/// `thread.start` with a worktree, while it runs or after it failed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Creating {
    pub running: bool,
    pub lines: Vec<String>,
    pub reason: String,
}

/// Everything source control keeps, in the bridge's state.
#[derive(Debug, Default)]
pub(crate) struct Source {
    /// The host has `git`.
    pub cap: bool,
    /// The panel beside the transcript is open.
    pub shown: bool,
    pub panel: Panel,
    /// The last `git.changed` by thread: ahead, behind and the pull request for the strip.
    pub changed: HashMap<String, GitChangedEvent>,
    /// Quote chips by thread.
    pub quotes: HashMap<String, Vec<Quote>>,
    pub gh: Option<GhState>,
    pub prs: PrList,
    pub worktrees: Option<Vec<Worktree>>,
    /// The merge method last used, by repository.
    pub methods: HashMap<String, MergeMethod>,
    /// Branches a new worktree may start from (and which is checked out), for the folder named.
    pub bases: (String, Vec<(String, bool)>),
    pub creating: Option<Creating>,
}

impl Source {
    /// The open thread changed: the panel starts over for another thread.
    fn follow_thread(&mut self, thread_id: &str) {
        if self.panel.thread_id != thread_id {
            self.panel = Panel { thread_id: thread_id.to_owned(), ..Default::default() };
        }
    }
}

// ---- Talking to the host ----

/// A refusal's reason word (`data.reason`), else one from its code.
pub(super) fn reason_of(e: &ClientError) -> String {
    match e {
        ClientError::Remote(rpc) => {
            let by_code = match rpc.code {
                ErrorCode::Busy => "busy",
                ErrorCode::Denied => "denied",
                ErrorCode::Unavailable => "unavailable",
                ErrorCode::NotFound => "not_found",
                ErrorCode::Conflict => "changed",
                _ => "failed",
            };
            let given = rpc.data.as_ref().and_then(|d| d.get("reason")).and_then(Value::as_str);
            given.unwrap_or(by_code).chars().take(24).collect()
        }
        e if e.is_unreachable() => "unreachable".to_owned(),
        _ => "failed".to_owned(),
    }
}

/// A refusal's lines or names (`data.lines`, `data.names`).
fn data_list(e: &ClientError, key: &str) -> Vec<String> {
    let ClientError::Remote(rpc) = e else { return Vec::new() };
    rpc.data
        .as_ref()
        .and_then(|d| d.get(key))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).take(KEPT_LINES).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn by() -> Option<Origin> {
    Some(Origin::launcher())
}

/// Runs `work` with the connected host.
pub(super) fn with_client<F, Fut>(work: F)
where
    F: FnOnce(Client) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        if let Some(client) = connected_client().await {
            work(client).await;
        }
    });
}

/// A refusal that has no place in the panel, as a message.
pub(super) fn tell(reason: &str) {
    let text = match reason {
        "unreachable" => tr!("Agents", "Couldn't reach the agent host"),
        "denied" => tr!("Agents", "That is done from G7 Link on this PC."),
        "unavailable" => outdated_host(),
        "busy" | "thread_busy" | "shared_busy" | "git_busy" | "jobs" => {
            tr!("Agents", "Wait until it finishes.")
        }
        "dirty" => tr!("Agents", "This worktree has uncommitted changes. Commit or delete them first."),
        "bad_name" => tr!("Agents", "That name can't be a branch."),
        "exists" => tr!("Agents", "A branch with that name exists."),
        "limit" => tr!("Agents", "Too many worktrees. Remove one in Setup first."),
        _ => tr!("Agents", "Something went wrong. Try again."),
    };
    crate::bridge::app::show_message(text);
}

/// The panel's thread, while it is the open one.
fn panel_thread() -> Option<String> {
    let s = lock();
    let open = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread)?;
    (s.source.panel.thread_id == open.id).then(|| open.id.clone())
}

// ---- Quote chips ----

/// A chip for rows `a..=b` of the diff's file, in the open thread's composer.
pub fn quote_add(a: usize, b: usize) {
    let full = {
        let mut s = lock();
        let Some(thread_id) = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread).map(|o| o.id.clone())
        else {
            return;
        };
        let Some(quote) = s.diff.as_ref().and_then(|d| quote_rows(&d.patch.path, &d.patch.rows, a, b)) else {
            return;
        };
        let quotes = s.source.quotes.entry(thread_id).or_default();
        if quotes.len() >= MAX_QUOTES {
            true
        } else {
            if !quotes.contains(&quote) {
                quotes.push(quote);
            }
            false
        }
    };
    if full {
        crate::bridge::app::show_message(tr!("Agents", "Up to 5 quotes in a message."));
    }
    changed();
}

pub fn quote_remove(index: usize) {
    {
        let mut s = lock();
        let Some(id) = s.open.as_ref().map(|o| o.id.clone()) else { return };
        if let Some(quotes) = s.source.quotes.get_mut(&id)
            && index < quotes.len()
        {
            quotes.remove(index);
        }
    }
    changed();
}

/// The message to send: the thread's chips, then `text`. The chips go.
pub(super) fn take_quotes(s: &mut BridgeState, thread_id: &str, text: &str) -> String {
    s.source.quotes.remove(thread_id).map_or_else(|| text.to_owned(), |q| with_quotes(&q, text))
}

// ---- Saved choices ----

const PREFS_FILE: &str = "agents-source.json";
/// Repositories whose merge method is remembered.
const SAVED_METHODS: usize = 200;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    methods: HashMap<String, String>,
}

/// Reads the merge methods last used, at start.
pub(crate) fn load_prefs() {
    core_host::spawn(async {
        let read = tokio::task::spawn_blocking(|| {
            core_host::try_data_dir().map(|dir| crate::atomic_file::read_json::<Saved>(&dir.join(PREFS_FILE)))
        });
        if let Ok(Some(saved)) = read.await {
            let mut s = lock();
            for (repo, word) in saved.methods.into_iter().take(SAVED_METHODS) {
                let method = match word.as_str() {
                    "squash" => MergeMethod::Squash,
                    "merge" => MergeMethod::Merge,
                    "rebase" => MergeMethod::Rebase,
                    _ => continue,
                };
                s.source.methods.entry(repo).or_insert(method);
            }
        }
    });
}

fn save_prefs() {
    let Some(dir) = core_host::try_data_dir() else { return };
    core_host::spawn(async move {
        static SAVING: Mutex<()> = Mutex::new(());
        let written = tokio::task::spawn_blocking(move || {
            let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
            let methods = lock()
                .source
                .methods
                .iter()
                .take(SAVED_METHODS)
                .map(|(repo, m)| (repo.clone(), method_word(*m).to_owned()))
                .collect();
            crate::atomic_file::write_json(&dir.join(PREFS_FILE), &Saved { methods })
        })
        .await;
        if let Ok(Err(error)) = written {
            tracing::warn!(%error, "the merge method wasn't saved");
        }
    });
}
