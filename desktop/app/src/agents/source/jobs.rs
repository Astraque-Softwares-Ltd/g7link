// SPDX-License-Identifier: GPL-3.0-or-later
//! Jobs: commits, pushes and what the host tells of them.

use g7_agents::{
    api::{self, GitCommitParams, GitJobParams, GitPushParams, GitStatusParams, Job, JobKind, JobPhase},
    client::{Client, ClientError},
};

use super::*;
use crate::core_host;

// ---- Jobs ----

pub(super) type Then = Box<dyn FnOnce() + Send>;

/// Shows a job and follows it to its end (events bring its lines; it's read
/// now and then in case one was lost); then the status is read, and the
/// pull request after a push, an open or a merge. `then` runs when it's done.
pub(super) fn follow(client: Client, job: Job, then: Option<Then>) {
    let id = job.id.clone();
    let thread_id = job.thread_id.clone();
    {
        let mut s = lock();
        if s.source.panel.thread_id == thread_id {
            s.source.panel.job = Some(job);
        }
    }
    changed();
    core_host::spawn(async move {
        let mut last = None;
        loop {
            let shown = lock().source.panel.job.clone().filter(|j| j.id == id);
            if let Some(job) = shown.as_ref().filter(|j| !running(j)) {
                last = Some(job.clone());
                break;
            }
            tokio::time::sleep(JOB_EVERY).await;
            match client.git_job(id.clone()).await {
                Ok(job) => {
                    let done = !running(&job);
                    {
                        let mut s = lock();
                        if s.source.panel.thread_id == job.thread_id {
                            s.source.panel.job = Some(job.clone());
                        }
                    }
                    changed();
                    if done {
                        last = Some(job);
                        break;
                    }
                }
                Err(e) if e.is_unreachable() => {}
                Err(e) => {
                    tracing::debug!(error = %e, "a job wasn't read");
                    break;
                }
            }
        }
        let Some(job) = last else { return };
        if job.kind == JobKind::Commit && job.phase == JobPhase::Done {
            let mut s = lock();
            let p = &mut s.source.panel;
            if p.thread_id == job.thread_id {
                p.message = AskField { set_n: p.message.set_n, ..Default::default() };
                p.message.put(String::new());
                p.unticked.clear();
            }
        }
        if job.kind == JobKind::Push && job.phase != JobPhase::Done {
            // "Push, then open" stops at a push that didn't go through.
            lock().source.panel.form.then_open = None;
        }
        read_status(false);
        if matches!(job.kind, JobKind::Push | JobKind::PrCreate | JobKind::PrMerge) {
            read_pr(true);
        }
        if job.phase == JobPhase::Done
            && let Some(then) = then
        {
            then();
        }
    });
}

/// A refusal before anything ran, in the panel's state line.
pub(super) fn refused(e: &ClientError) {
    let reason = reason_of(e);
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        match reason.as_str() {
            "changed" => p.stale = true,
            "pick_remote" => p.pick_remote = data_list(e, "names"),
            _ => {}
        }
        p.form.then_open = None;
        p.refused = Some((reason.clone(), data_list(e, "lines")));
    }
    changed();
    if matches!(reason.as_str(), "unreachable" | "denied" | "unavailable") {
        tell(&reason);
    }
}

/// Commits the ticked files (`all`: every file, past 2,000). The status is
/// read first: when the files moved since they were shown, nothing is
/// committed and the panel offers Reload.
pub fn commit(all: bool) {
    let Some(thread_id) = panel_thread() else { return };
    let params = {
        let mut s = lock();
        let busy = s.threads.get(&thread_id).is_some_and(|t| t.state.is_running());
        let p = &mut s.source.panel;
        let Some(st) = p.status.as_ref() else { return };
        let paths = picked_paths(st, &p.unticked);
        if p.stale || commit_blocked(st, paths.len(), busy, p.job.as_ref().is_some_and(running)).is_some() {
            return;
        }
        let message = p.message.text.trim().to_owned();
        if message.is_empty() || message.len() > api::MAX_COMMIT_MESSAGE {
            return;
        }
        p.refused = None;
        let all = all && st.more;
        let params = GitCommitParams {
            thread_id: thread_id.clone(),
            paths: if all { Vec::new() } else { paths },
            all,
            message,
            review: None,
            by: by(),
        };
        (params, st.fingerprint.clone())
    };
    let (params, seen) = params;
    with_client(move |client| async move {
        let now = client.git_status(GitStatusParams { thread_id: Some(thread_id), folder_id: None }).await;
        if now.as_ref().is_ok_and(|st| st.fingerprint != seen) {
            {
                let mut s = lock();
                s.source.panel.stale = true;
                s.source.panel.refused = Some(("changed".into(), Vec::new()));
            }
            changed();
            return;
        }
        match client.git_commit(params).await {
            Ok(job) => follow(client, job, None),
            Err(e) => refused(&e),
        }
    });
}

/// "Reload" after the files changed.
pub fn reload() {
    {
        let mut s = lock();
        s.source.panel.stale = false;
        s.source.panel.refused = None;
    }
    read_status(false);
}

/// Stop, while a commit or a push runs.
pub fn stop() {
    let Some(job) = lock().source.panel.job.as_ref().filter(|j| running(j)).map(|j| j.id.clone()) else {
        return;
    };
    with_client(move |client| async move {
        if let Err(e) = client.git_stop(GitJobParams { job, by: by() }).await {
            tracing::debug!(error = %e, "a job wasn't stopped");
        }
    });
}

/// Push, to `remote` ("" for the branch's own).
pub fn push(remote: String) {
    let Some(thread_id) = panel_thread() else { return };
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        if p.job.as_ref().is_some_and(running) {
            return;
        }
        p.refused = None;
        p.pick_remote.clear();
    }
    changed();
    let params = GitPushParams { thread_id, remote: (!remote.is_empty()).then_some(remote), by: by() };
    let then =
        lock().source.panel.form.then_open.clone().map(|pr| Box::new(move || pr_create_now(pr)) as Then);
    with_client(move |client| async move {
        match client.git_push(params).await {
            Ok(job) => follow(client, job, then),
            Err(e) => refused(&e),
        }
    });
}
