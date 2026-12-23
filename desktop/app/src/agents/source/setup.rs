// SPDX-License-Identifier: GPL-3.0-or-later
//! Setup: the GitHub CLI, keep in step, worktrees.

use g7_agents::api::{
    Folder, FoldersSetParams, GitBranchesParams, ThreadStartParams, WorktreeRemoveParams, WorktreeWanted,
};

use super::*;

// ---- Setup: the GitHub CLI, keep in step, worktrees ----

/// Setup opened, or "Check again": the GitHub CLI and the worktrees.
pub fn setup_read(refresh: bool) {
    if !lock().source.cap {
        return;
    }
    with_client(move |client| async move {
        let gh = client.gh_status(refresh).await;
        let worktrees = client.worktree_list(None).await;
        {
            let mut s = lock();
            if let Ok(gh) = gh {
                s.source.gh = Some(gh);
            }
            if let Ok(list) = worktrees {
                s.source.worktrees = Some(list);
            }
        }
        changed();
    });
}

/// A folder's "Keep in step with the remote".
pub fn set_follow_remote(id: String, on: bool) {
    page_request(
        Request::Setting,
        move |client| async move {
            client
                .folders_set_with(FoldersSetParams { id, follow_remote: Some(on), ..Default::default() })
                .await
        },
        |folder: Folder| {
            let mut s = lock();
            if let Some(f) = s.folders.iter_mut().find(|f| f.id == folder.id) {
                *f = folder;
            }
            drop(s);
            changed();
        },
    );
}

/// Removes a worktree's folder (its branch stays), or forgets a missing one.
pub fn worktree_remove(id: String, forget: bool) {
    with_client(move |client| async move {
        match client.worktree_remove(WorktreeRemoveParams { id: id.clone(), forget, by: by() }).await {
            Ok(_) => {
                if let Some(list) = lock().source.worktrees.as_mut() {
                    list.retain(|w| w.id != id);
                }
                changed();
                setup_read(false);
                read_status(false);
            }
            Err(e) => tell(&reason_of(&e)),
        }
    });
}

/// The open thread's worktree, by its id (for Remove in the panel).
pub fn worktree_remove_open() {
    let id = {
        let s = lock();
        s.open
            .as_ref()
            .and_then(|o| s.threads.get(&o.id))
            .and_then(|t| t.worktree.as_ref())
            .map(|w| w.id.clone())
    };
    if let Some(id) = id {
        worktree_remove(id, false);
    }
}

/// The new-thread form's folder: the branches a worktree may start from.
pub fn read_bases(folder_id: String) {
    if !lock().source.cap || folder_id.is_empty() {
        return;
    }
    with_client(move |client| async move {
        let params = GitBranchesParams { thread_id: None, folder_id: Some(folder_id.clone()), query: None };
        let bases = client
            .git_branches(params)
            .await
            .map(|b| {
                b.branches.into_iter().filter(|b| b.remote.is_none()).map(|b| (b.name, b.current)).collect()
            })
            .unwrap_or_default();
        lock().source.bases = (folder_id, bases);
        changed();
    });
}

/// Starts a thread in a new worktree on `branch`, from `base` ("": the
/// folder's current commit). The host makes the worktree first.
pub(crate) fn start_in_worktree(mut params: ThreadStartParams, branch: String, base: String) {
    if !branch_name_ok(&branch) {
        tell("bad_name");
        return;
    }
    params.worktree = Some(WorktreeWanted { branch: Some(branch), base: (!base.is_empty()).then_some(base) });
    lock().source.creating = Some(Creating { running: true, ..Default::default() });
    changed();
    with_client(move |client| async move {
        let started = client.thread_start_with(params).await;
        let creating = match started {
            Ok(result) => {
                bridge().remember(&result.thread);
                lists_changed();
                open_thread(result.thread.id);
                None
            }
            Err(e) => Some(Creating { running: false, lines: data_list(&e, "lines"), reason: reason_of(&e) }),
        };
        lock().source.creating = creating;
        changed();
    });
}

/// The new-thread form started over: the worktree's last failure goes.
pub fn creating_clear() {
    if lock().source.creating.take().is_some() {
        changed();
    }
}
