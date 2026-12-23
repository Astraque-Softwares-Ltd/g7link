// SPDX-License-Identifier: GPL-3.0-or-later
//! The diff on the page: its files, its patches and the pull request's.

use g7_agents::{
    api::{
        self, GitChange, GitPatchParams, PrDiffParams, TurnFile, TurnFilesParams, TurnFilesResult,
        TurnPatchParams,
    },
    client::{Client, ClientError},
};

use super::{OpenKind, PATCH_PAGES, bridge, changed, connected_client, history, lock};
use crate::core_host;

// ---- The diff ----

/// Opens what turn `turn` of the open thread changed, at file `path` ("" for the first).
pub fn diff_open(turn: u32, path: String) {
    let Some((seq, thread_id, range, total)) = ({
        let mut s = lock();
        let Some(open) = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread) else { return };
        let thread_id = open.id.clone();
        let whole = history::whole_span(&open.turns);
        let total = open.turns.iter().find(|t| t.turn == turn).map_or(0, |t| t.files);
        let diff = history::Diff {
            thread_id: thread_id.clone(),
            turn,
            want: path,
            whole,
            seq: 1,
            loading: true,
            ..Default::default()
        };
        let range = diff.range();
        s.diff = Some(diff);
        Some((1, thread_id, range, total))
    }) else {
        return;
    };
    changed();
    list_files(seq, thread_id, range, total);
}

/// Reads the diff's file list, then the first file's patch.
fn list_files(seq: u64, thread_id: String, range: api::TurnRange, total: u32) {
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        let result = match connected_client().await {
            Some(client) => client.turn_files(TurnFilesParams::new(thread_id, range)).await.ok(),
            None => None,
        };
        let total = match range {
            api::TurnRange::One(_) => total,
            api::TurnRange::Span { .. } => 0,
        };
        let read = {
            let mut s = lock();
            let Some(diff) = s.diff.as_mut() else { return };
            if !diff.listed(seq, result, total) {
                return;
            }
            patch_wanted(diff)
        };
        changed();
        if let Some(read) = read {
            read_patch(read);
        }
    });
}

/// Where a file's patch is read from.
#[derive(Debug, Clone)]
enum PatchFrom {
    /// A turn's range.
    Turn(api::TurnRange),
    /// What isn't committed in the thread's folder.
    Uncommitted,
    /// A pull request (`pr.diff`).
    Pr(history::PrScope),
}

/// A file's patch to read: its number, thread, where from, and path.
type PatchRead = (u64, String, PatchFrom, String);

/// What to read for the file the diff shows, if it has text.
fn patch_wanted(diff: &mut history::Diff) -> Option<PatchRead> {
    let path = diff.files.get(diff.selected)?.path.clone();
    diff.patch_seq += 1;
    diff.patch = history::Patch { path: path.clone(), ..Default::default() };
    diff.wants_patch()?;
    // An untracked folder has no patch; the page names it.
    if diff.uncommitted && path.ends_with('/') {
        return None;
    }
    diff.patch.loading = true;
    let from = match diff.pr.clone() {
        Some(pr) => PatchFrom::Pr(pr),
        None if diff.uncommitted => PatchFrom::Uncommitted,
        None => PatchFrom::Turn(diff.range()),
    };
    Some((diff.patch_seq, diff.thread_id.clone(), from, path))
}

/// A page of a file's patch: of a turn's range, of what isn't committed, or
/// of a pull request.
async fn patch_page(
    client: &Client,
    thread_id: &str,
    from: &PatchFrom,
    path: &str,
    offset: Option<u64>,
) -> Result<api::TurnPatchResult, ClientError> {
    let page = match from {
        PatchFrom::Turn(range) => {
            return client
                .turn_patch(TurnPatchParams::new(thread_id.to_owned(), *range, path.to_owned(), offset))
                .await;
        }
        PatchFrom::Uncommitted => {
            let params = GitPatchParams { thread_id: thread_id.to_owned(), path: path.to_owned(), offset };
            client.git_patch(params).await?
        }
        PatchFrom::Pr(pr) => {
            let params = PrDiffParams {
                repo: pr.repo.clone(),
                number: pr.number,
                path: path.to_owned(),
                offset,
                thread_id: (!thread_id.is_empty()).then(|| thread_id.to_owned()),
            };
            client.pr_diff(params).await?
        }
    };
    Ok(api::TurnPatchResult {
        patch: page.patch,
        next: page.next,
        truncated: page.truncated,
        binary: page.binary,
    })
}

/// Reads a file's patch a page at a time (at most 1 MiB), and parses it on a worker.
fn read_patch((seq, thread_id, from, path): PatchRead) {
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        let mut text = String::new();
        let (mut cut, mut binary, mut failed) = (false, false, false);
        let mut offset = None;
        if let Some(client) = connected_client().await {
            let mut pages = 0;
            loop {
                pages += 1;
                match patch_page(&client, &thread_id, &from, &path, offset).await {
                    Ok(page) => {
                        binary |= page.binary;
                        cut |= page.truncated;
                        let room = api::MAX_PATCH_FILE.saturating_sub(text.len());
                        let kept = api::cut(&page.patch, room);
                        cut |= kept.len() < page.patch.len();
                        text.push_str(kept);
                        match page.next {
                            None => break,
                            // A page that doesn't move on, or too many: what came is shown, cut.
                            Some(next)
                                if offset.is_some_and(|at| next <= at) || pages >= PATCH_PAGES || cut =>
                            {
                                cut = true;
                                break;
                            }
                            Some(next) => offset = Some(next),
                        }
                    }
                    Err(e) => {
                        tracing::debug!(error = %e, "a patch wasn't read");
                        failed = text.is_empty();
                        cut |= !failed;
                        break;
                    }
                }
            }
        } else {
            failed = true;
        }
        // The diff's word grounds are the page's; taken before the lock below.
        let palette = bridge().render().palette.clone();
        let parsed =
            tokio::task::spawn_blocking(move || history::patch_doc(&text, cut, binary, &palette)).await;
        {
            let mut s = lock();
            let Some(diff) = s.diff.as_mut().filter(|d| d.patch_seq == seq) else { return };
            match parsed {
                Ok(mut patch) if !failed => {
                    patch.path = path;
                    diff.patch = patch;
                }
                _ => diff.patch = history::Patch { path, failed: true, ..Default::default() },
            }
        }
        changed();
    });
}

/// "uncommitted", "turn" or "thread".
pub fn diff_scope(word: &str) {
    if word == "uncommitted" {
        let want = lock().diff.as_ref().and_then(|d| d.files.get(d.selected)).map(|f| f.path.clone());
        diff_uncommitted(want.unwrap_or_default());
        return;
    }
    let read = {
        let mut s = lock();
        let turn = s.diff.as_ref().map_or(0, |d| d.turn);
        let turn_files =
            s.open.as_ref().and_then(|o| o.turns.iter().find(|t| t.turn == turn)).map_or(0, |t| t.files);
        let Some(diff) = s.diff.as_mut().filter(|d| d.pr.is_none()) else { return };
        let whole = word == "thread" && diff.whole.is_some();
        if diff.uncommitted {
            if diff.turn == 0 {
                return;
            }
            // From what isn't committed back to the turn's own files.
            diff.uncommitted = false;
            diff.total = turn_files;
            diff.scope_whole = !whole;
        }
        if whole == diff.scope_whole {
            return;
        }
        diff.scope_whole = whole;
        diff.seq += 1;
        diff.loading = true;
        diff.patch_seq += 1;
        diff.patch = history::Patch::default();
        let total = if whole { 0 } else { diff.total };
        (diff.seq, diff.thread_id.clone(), diff.range(), total)
    };
    changed();
    list_files(read.0, read.1, read.2, read.3);
}

/// Shows file `index` of the diff.
pub fn diff_select(index: usize) {
    diff_moved(|diff| diff.select(index));
}

/// The next (`by` 1) or previous (-1) file, wrapping.
pub fn diff_step(by: i32) {
    diff_moved(|diff| diff.step(by.clamp(-1, 1)));
}

fn diff_moved(move_to: impl FnOnce(&mut history::Diff) -> bool) {
    let read = {
        let mut s = lock();
        let Some(diff) = s.diff.as_mut() else { return };
        if !move_to(diff) {
            return;
        }
        patch_wanted(diff)
    };
    changed();
    if let Some(read) = read {
        read_patch(read);
    }
}

/// The status's files as the diff lists them.
fn uncommitted_files(st: &api::GitStatus) -> TurnFilesResult {
    let files = st
        .files
        .iter()
        .map(|f| TurnFile {
            path: f.path.clone(),
            status: match f.status {
                GitChange::Added | GitChange::Untracked => api::FileStatus::Added,
                GitChange::Deleted => api::FileStatus::Deleted,
                GitChange::Renamed => api::FileStatus::Renamed,
                GitChange::Type => api::FileStatus::Type,
                GitChange::Modified | GitChange::Conflict => api::FileStatus::Modified,
            },
            from: f.from.clone(),
            adds: f.adds.unwrap_or(0),
            dels: f.dels.unwrap_or(0),
            binary: f.binary,
        })
        .collect();
    TurnFilesResult { files, more: st.more, adds: st.adds, dels: st.dels }
}

/// Opens what the open thread's folder hasn't committed, at `path` ("" for
/// the first file): the diff's "Uncommitted" scope, from the panel's status.
pub fn diff_uncommitted(path: String) {
    let read = {
        let mut s = lock();
        let Some(open) = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread) else { return };
        let thread_id = open.id.clone();
        let whole = history::whole_span(&open.turns);
        let Some(st) = s.source.panel.status.as_ref().filter(|_| s.source.panel.thread_id == thread_id)
        else {
            return;
        };
        let listed = uncommitted_files(st);
        let total = st.total;
        let (turn, seq) = s.diff.as_ref().map_or((whole.map_or(0, |w| w.1), 1), |d| (d.turn, d.seq + 1));
        let mut diff = history::Diff {
            thread_id,
            turn,
            uncommitted: true,
            want: path,
            whole,
            seq,
            ..Default::default()
        };
        diff.listed(seq, Some(listed), total);
        let read = patch_wanted(&mut diff);
        s.diff = Some(diff);
        read
    };
    changed();
    if let Some(read) = read {
        read_patch(read);
    }
}

pub fn diff_close() {
    if lock().diff.take().is_some() {
        changed();
    }
}

/// Opens a pull request's changed files at `path` (the diff's "Pull
/// request" scope): the list is the detail's, each patch comes from `pr.diff`.
pub(crate) fn pr_diff_open(
    pr: history::PrScope,
    thread_id: String,
    files: TurnFilesResult,
    total: u32,
    path: String,
) {
    let read = {
        let mut s = lock();
        let seq = s.diff.as_ref().map_or(1, |d| d.seq + 1);
        let mut diff = history::Diff { thread_id, pr: Some(pr), want: path, seq, ..Default::default() };
        diff.listed(seq, Some(files), total);
        let read = patch_wanted(&mut diff);
        s.diff = Some(diff);
        read
    };
    changed();
    if let Some(read) = read {
        read_patch(read);
    }
}
