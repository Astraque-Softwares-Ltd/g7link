// SPDX-License-Identifier: GPL-3.0-or-later
//! Branches: the menu, switching and new ones.

use std::time::Duration;

use g7_agents::api::{self, GitBranchesParams, GitSwitchParams};

use super::{
    BRANCH_QUIET, Then, branch_name_ok, by, changed, follow, lock, panel_thread, push, refused, running,
    with_client,
};

// ---- Branches ----

/// The branch menu opens (it reads the branches) or closes.
pub fn branch_menu(open: bool) {
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        p.branches.open = open;
        p.branches.query.clear();
        if !open {
            p.push_after_switch = false;
        }
    }
    changed();
    if open {
        read_branches(Duration::ZERO);
    }
}

pub fn branch_query(query: String) {
    lock().source.panel.branches.query = query.chars().take(api::MAX_BRANCH_QUERY).collect();
    read_branches(BRANCH_QUIET);
}

fn read_branches(wait: Duration) {
    let Some(thread_id) = panel_thread() else { return };
    let (seq, query) = {
        let mut s = lock();
        let b = &mut s.source.panel.branches;
        b.seq += 1;
        b.loading = true;
        (b.seq, b.query.clone())
    };
    changed();
    with_client(move |client| async move {
        tokio::time::sleep(wait).await;
        if lock().source.panel.branches.seq != seq {
            return;
        }
        let params = GitBranchesParams {
            thread_id: Some(thread_id),
            folder_id: None,
            query: (!query.is_empty()).then_some(query),
        };
        let read = client.git_branches(params).await;
        {
            let mut s = lock();
            let b = &mut s.source.panel.branches;
            if b.seq != seq {
                return;
            }
            b.loading = false;
            match read {
                Ok(list) => b.list = Some(list),
                Err(e) => tracing::debug!(error = %e, "branches weren't read"),
            }
        }
        changed();
    });
}

/// Switches to `branch` (`create`: a new one; `carry`: with the changes,
/// after the dialog). After "New branch first…", the push follows.
pub fn switch(branch: String, create: bool, carry: bool) {
    let Some(thread_id) = panel_thread() else { return };
    if create && !branch_name_ok(&branch) {
        return;
    }
    let (track, push_after) = {
        let mut s = lock();
        let p = &mut s.source.panel;
        if p.job.as_ref().is_some_and(running) {
            return;
        }
        p.refused = None;
        p.branches.open = false;
        let track = !create
            && p.branches
                .list
                .as_ref()
                .is_some_and(|l| l.branches.iter().any(|b| b.name == branch && b.remote.is_some()));
        (track, std::mem::take(&mut p.push_after_switch))
    };
    changed();
    let params = GitSwitchParams { thread_id, branch, create, track, carry, by: by() };
    let then = push_after.then(|| Box::new(|| push(String::new())) as Then);
    with_client(move |client| async move {
        match client.git_switch(params).await {
            Ok(job) => follow(client, job, then),
            Err(e) => refused(&e),
        }
    });
}

/// "New branch first…": the branch menu opens on its name field, and the
/// push follows the switch.
pub fn new_branch_then_push() {
    {
        let mut s = lock();
        s.source.panel.push_after_switch = true;
        s.source.panel.branches.open = true;
    }
    changed();
    read_branches(Duration::ZERO);
}
