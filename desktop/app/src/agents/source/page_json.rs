// SPDX-License-Identifier: GPL-3.0-or-later
//! The page's JSON: jobs in words, the pull request card, the panel, the list
//! and Setup.

use std::collections::BTreeSet;

use g7_agents::api::{
    self, CheckState, GhState, GitChange, GitStatus, Job, JobKind, JobPhase, PrInfo, RepoState, ThreadInfo,
};
use serde_json::{Value, json};

use super::{
    BridgeState, KEPT_LINES, OpenKind, Source, commit_blocked, picked_paths, scripts, subject_long, word,
};

// ---- Jobs (§SC5.2) ----

pub(super) fn running(job: &Job) -> bool {
    job.phase == JobPhase::Running
}

/// A `git.progress` event onto the job shown: its new lines go on when they
/// follow what is shown; true when the job must be read whole instead.
pub(crate) fn take_progress(shown: &mut Job, new: Job) -> bool {
    if new.id != shown.id {
        return false;
    }
    let next = shown.from + shown.lines.len() as u64;
    let gap = new.from > next;
    if !gap {
        let skip = usize::try_from(next - new.from).unwrap_or(usize::MAX);
        shown.lines.extend(new.lines.into_iter().skip(skip));
        let over = shown.lines.len().saturating_sub(KEPT_LINES);
        if over > 0 {
            shown.lines.drain(..over);
            shown.from += over as u64;
            shown.dropped = shown.dropped.saturating_add(u32::try_from(over).unwrap_or(u32::MAX));
        }
    }
    shown.phase = new.phase;
    shown.ended_ms = new.ended_ms.or(shown.ended_ms);
    if new.result.is_some() {
        shown.result = new.result;
    }
    if new.error.is_some() {
        shown.error = new.error;
    }
    gap
}

/// A job's last words, as a word and its values: the page words them.
pub(crate) fn job_words(job: &Job) -> (&'static str, Vec<String>) {
    let reason = job.error.as_ref().map(|e| e.reason.as_str()).unwrap_or_default();
    let result = job.result.clone().unwrap_or_default();
    match (job.kind, job.phase) {
        (JobKind::Commit, JobPhase::Running) => ("running_hooks", vec![]),
        (JobKind::Commit, JobPhase::Done) => {
            ("committed", vec![result.oid7.unwrap_or_default(), result.subject.unwrap_or_default()])
        }
        (JobKind::Commit, JobPhase::Stopped) => ("commit_stopped", vec![]),
        (JobKind::Commit, _) if reason == "hook" => ("commit_hook", vec![]),
        (JobKind::Commit, _) => ("commit_failed", vec![]),
        (JobKind::Push, JobPhase::Running) => ("pushing", vec![result.remote.unwrap_or_default()]),
        (JobKind::Push, JobPhase::Done) if result.up_to_date => ("up_to_date", vec![]),
        (JobKind::Push, JobPhase::Done) => {
            ("pushed", vec![result.branch.unwrap_or_default(), result.remote.unwrap_or_default()])
        }
        (JobKind::Push, JobPhase::Stopped) => ("push_failed", vec![]),
        (JobKind::Push, _) => match reason {
            "behind" => ("push_behind", vec![]),
            "remote_refused" => ("push_remote_refused", vec![]),
            "hook" => ("push_hook", vec![]),
            "sign_in" => ("push_sign_in", vec![]),
            "network" => ("push_network", vec![]),
            _ => ("push_failed", vec![]),
        },
        (JobKind::Switch, JobPhase::Done) if result.created => {
            ("created", vec![result.branch.unwrap_or_default()])
        }
        (JobKind::Switch, JobPhase::Done) => ("switched", vec![result.branch.unwrap_or_default()]),
        (JobKind::Switch, JobPhase::Running) => ("", vec![]),
        (JobKind::Switch, _) if reason == "would_overwrite" => ("would_overwrite", vec![]),
        (JobKind::Switch, _) => ("switch_failed", vec![]),
        (JobKind::PrCreate, JobPhase::Running) => ("opening", vec![]),
        (JobKind::PrCreate, JobPhase::Done) => {
            let number = result.number.or(result.pr.as_ref().map(|p| p.number)).unwrap_or(0);
            ("pr_opened", vec![number.to_string()])
        }
        (JobKind::PrCreate, _) => ("pr_failed", vec![]),
        (JobKind::PrMerge, JobPhase::Running) => ("", vec![]),
        (JobKind::PrMerge, JobPhase::Done) => {
            ("merged", vec![result.number.or(result.pr.as_ref().map(|p| p.number)).unwrap_or(0).to_string()])
        }
        (JobKind::PrMerge, _) => ("merge_failed", vec![]),
        (JobKind::Worktree, JobPhase::Running) => ("creating_worktree", vec![]),
        (JobKind::Worktree, JobPhase::Done) => ("", vec![]),
        (JobKind::Worktree, _) => ("worktree_failed", vec![]),
        (JobKind::Fetch, _) => ("", vec![]),
    }
}

/// The job as the panel shows it.
pub(crate) fn job_json(job: &Job) -> Value {
    let (words, args) = job_words(job);
    let shown = job.lines.len().min(KEPT_LINES);
    let cut = job.lines.len() - shown;
    json!({
        "id": job.id,
        "kind": word(&job.kind),
        "phase": word(&job.phase),
        "running": running(job),
        "lines": job.lines[cut..],
        "dropped": u64::from(job.dropped) + cut as u64,
        "words": words,
        "args": args,
        "reason": job.error.as_ref().map(|e| e.reason.clone()).unwrap_or_default(),
        "stoppable": running(job) && matches!(job.kind, JobKind::Commit | JobKind::Push),
    })
}

// ---- The pull request card (§SC9.1) ----

/// The card's checks line: "passed" (all of `total`), "failed" or "running"
/// (`n` of `total`), or "none". Skipped and cancelled checks are out of the total.
pub(crate) fn checks_line(pr: &PrInfo) -> (&'static str, u32, u32) {
    let total = pr.pass + pr.fail + pr.pending;
    if total == 0 {
        ("none", 0, 0)
    } else if pr.fail > 0 {
        ("failed", pr.fail, total)
    } else if pr.pending > 0 {
        ("running", pr.pending, total)
    } else {
        ("passed", total, total)
    }
}

pub(crate) fn pr_json(pr: &PrInfo) -> Value {
    let (line, n, total) = checks_line(pr);
    let mut checks: Vec<_> = pr.checks.iter().collect();
    // CheckState orders failing first.
    checks.sort_by_key(|c| c.state);
    json!({
        "number": pr.number,
        "title": pr.title,
        "state": word(&pr.state),
        "draft": pr.draft,
        "url": pr.url,
        "base": pr.base,
        "head": pr.head,
        "oid7": pr.head_oid.get(..7).unwrap_or_default(),
        "review": pr.review.as_ref().map(word).unwrap_or_default(),
        "conflicts": pr.mergeable == Some(api::Mergeable::Conflicts),
        "checksLine": line,
        "checksN": n,
        "checksTotal": total,
        "failed": pr.fail,
        "running": pr.pending,
        "checks": checks.iter().filter(|c| c.state != CheckState::Skipped).map(|c| json!({
            "name": c.name, "state": word(&c.state), "url": c.url.clone().unwrap_or_default(),
        })).collect::<Vec<_>>(),
        "readMs": pr.read_ms,
    })
}

/// A link that may open: `https` on a host the GitHub CLI is signed in to.
pub(crate) fn safe_url(url: &str, hosts: &[String]) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && !host.contains(['@', ':']) && hosts.iter().any(|h| h.eq_ignore_ascii_case(host))
}

fn gh_json(gh: &GhState) -> Value {
    json!({ "gh": word(&gh.gh), "version": gh.version.clone().unwrap_or_default(), "hosts": gh.hosts, "checkedMs": gh.checked_ms })
}

// ---- The page's JSON ----

fn status_json(st: &GitStatus, unticked: &BTreeSet<String>) -> Value {
    let files: Vec<Value> = st
        .files
        .iter()
        .map(|f| {
            let conflict = f.status == GitChange::Conflict;
            json!({
                "path": f.path,
                "from": f.from.clone().unwrap_or_default(),
                "status": word(&f.status),
                "folder": f.folder,
                "adds": f.adds.map_or(-1, i64::from),
                "dels": f.dels.map_or(-1, i64::from),
                "binary": f.binary,
                "ticked": !conflict && !unticked.contains(&f.path),
                "conflict": conflict,
            })
        })
        .collect();
    let total = st.total.max(u32::try_from(st.files.len()).unwrap_or(u32::MAX));
    json!({
        "repo": word(&st.repo),
        "branch": st.branch.clone().unwrap_or_default(),
        "detached": st.detached.clone().unwrap_or_default(),
        "unborn": st.unborn,
        "upstream": st.upstream.clone().unwrap_or_default(),
        "ahead": st.ahead.map_or(-1, i64::from),
        "behind": st.behind.map_or(-1, i64::from),
        "remote": st.remote.clone().unwrap_or_default(),
        "remotes": st.remotes.iter().map(|r| json!({ "name": r.name, "label": r.label })).collect::<Vec<_>>(),
        "defaultBranch": st.default_branch.clone().unwrap_or_default(),
        "onDefault": st.on_default,
        "doing": st.doing.as_ref().map(word).unwrap_or_default(),
        "locked": st.locked,
        "files": files,
        "more": st.more,
        "total": total,
        "unlisted": (total as usize).saturating_sub(st.files.len()),
        "adds": st.adds,
        "dels": st.dels,
        "conflicts": st.conflicts,
        "last": st.last.as_ref().map_or_else(|| json!({}), |l| json!({ "oid7": l.oid7, "subject": l.subject, "ms": l.ms })),
        "worktree": st.worktree.as_ref().map_or_else(|| json!({}), |w| json!({ "id": w.id, "branch": w.branch, "label": w.label, "missing": w.missing })),
        "checkedMs": st.checked_ms,
        "fetchedMs": st.fetched_ms.unwrap_or(0),
        "github": st.github.as_ref().map_or_else(|| json!({}), |g| json!({ "repo": g.repo, "host": g.host })),
    })
}

/// The strip in a thread's header: the status when it was read, else the
/// thread's own summary and its last `git.changed`.
pub(super) fn strip_json(src: &Source, info: &ThreadInfo) -> Value {
    let brief = |p: &api::PrBrief| json!({ "number": p.number, "state": word(&p.state), "draft": p.draft, "pass": p.pass, "fail": p.fail, "pending": p.pending });
    let pr = src.panel.pr.as_ref().filter(|_| src.panel.thread_id == info.id).and_then(|v| v.pr.as_ref());
    let changed = src.changed.get(&info.id);
    let pr = pr.map(|p| brief(&p.brief())).or_else(|| changed.and_then(|c| c.pr.as_ref()).map(brief));
    if let Some(st) = src.panel.status.as_ref().filter(|_| src.panel.thread_id == info.id) {
        if st.repo != RepoState::Ok {
            return json!({ "repo": word(&st.repo) });
        }
        return json!({
            "repo": word(&st.repo),
            "branch": st.branch.clone().unwrap_or_default(),
            "detached": st.detached.clone().unwrap_or_default(),
            "worktree": st.worktree.is_some(),
            "changed": st.total.max(u32::try_from(st.files.len()).unwrap_or(u32::MAX)),
            "ahead": st.ahead.unwrap_or(0),
            "behind": st.behind.unwrap_or(0),
            "locked": st.locked,
            "pr": pr.unwrap_or_else(|| json!({})),
        });
    }
    let branch = changed.and_then(|c| c.branch.clone()).or_else(|| info.branch.clone());
    let Some(branch) = branch else { return json!({}) };
    json!({
        "repo": "ok",
        "branch": branch,
        "detached": "",
        "worktree": info.worktree.is_some(),
        "changed": changed.map(|c| c.changed).or(info.changed).unwrap_or(0),
        "ahead": changed.and_then(|c| c.ahead).unwrap_or(0),
        "behind": changed.and_then(|c| c.behind).unwrap_or(0),
        "locked": false,
        "pr": pr.unwrap_or_else(|| json!({})),
    })
}

/// What a thread's row gives its folder's header in the list (AgentProjects):
/// the strip its own header shows and a script running for it ("" for none).
/// Read from what the host last said; the list runs no git.
pub(in crate::agents) fn add_folder_strip(src: &Source, info: &ThreadInfo, row: &mut Value) {
    if let Some(row) = row.as_object_mut() {
        row.insert("strip".into(), strip_json(src, info));
        row.insert("script".into(), json!(scripts::running_name(info)));
    }
}

/// The open thread's panel, strip and dialogs (`{}` when no thread is open).
pub(in crate::agents) fn git_json(s: &BridgeState) -> Value {
    let src = &s.source;
    let Some(open) = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread) else { return json!({}) };
    let Some(info) = s.threads.get(&open.id) else { return json!({}) };
    let p = &src.panel;
    let mine = p.thread_id == info.id;
    let status = p.status.as_ref().filter(|_| mine);
    let busy = info.state.is_running();
    let job = p.job.as_ref().filter(|_| mine);
    let job_running = job.is_some_and(running);
    let picked = status.map_or(0, |st| picked_paths(st, &p.unticked).len());
    let blocked = if p.stale {
        Some("changed")
    } else {
        status.map_or(Some("loading"), |st| commit_blocked(st, picked, busy, job_running))
    };
    let view = p.pr.as_ref().filter(|_| mine);
    let merge = p.merge.as_ref().map_or_else(
        || json!({}),
        |m| {
            let allowed: Vec<&str> = m.methods.map_or_else(Vec::new, |x| {
                [("squash", x.squash), ("merge", x.merge), ("rebase", x.rebase)]
                    .into_iter()
                    .filter_map(|(w, on)| on.then_some(w))
                    .collect()
            });
            json!({
                "number": m.number,
                "oid7": m.head.get(..7).unwrap_or_default(),
                "loading": m.methods.is_none() && !m.failed,
                "failed": m.failed,
                "methods": allowed,
                "method": m.method.as_ref().map(word).unwrap_or_default(),
                "looked": m.looked,
            })
        },
    );
    let branches = &p.branches;
    json!({
        "available": src.cap,
        "shown": src.shown,
        "threadId": info.id,
        "agentName": info.agent.display_name(),
        "title": info.title,
        "running": busy,
        "readonly": info.readonly.is_some(),
        "loading": status.is_none() && (p.loading || !mine),
        "failed": status.is_none() && p.failed,
        "strip": strip_json(src, info),
        "status": status.map_or_else(|| json!({}), |st| status_json(st, &p.unticked)),
        "picked": picked,
        "commit": {
            "blocked": blocked.unwrap_or_default(),
            "message": p.message.json(),
            "subjectLong": subject_long(&p.message.text),
            "all": status.is_some_and(|st| st.more),
        },
        "refused": p.refused.as_ref().filter(|_| mine).map_or_else(|| json!({}), |(w, lines)| json!({ "reason": w, "lines": lines })),
        "job": job.map_or_else(|| json!({}), job_json),
        "fetching": p.fetching,
        "pickRemote": p.pick_remote,
        "branches": {
            "open": branches.open,
            "query": branches.query,
            "loading": branches.loading && branches.list.is_none(),
            "pushAfter": p.push_after_switch,
            "more": branches.list.as_ref().is_some_and(|l| l.more),
            "list": branches.list.as_ref().map_or_else(Vec::new, |l| l.branches.iter().map(|b| json!({
                "name": b.name,
                "remote": b.remote.clone().unwrap_or_default(),
                "current": b.current,
                "worktree": b.worktree.clone().unwrap_or_default(),
                "lastMs": b.last_ms,
            })).collect::<Vec<_>>()),
        },
        "pr": {
            "loading": p.pr_loading && view.is_none(),
            "refreshing": p.pr_loading,
            "pr": view.and_then(|v| v.pr.as_ref()).map_or_else(|| json!({}), pr_json),
            "gh": view.map(|v| &v.gh).or(src.gh.as_ref()).map_or_else(|| json!({}), gh_json),
            "why": view.and_then(|v| v.why.as_ref()).map(word).unwrap_or_default(),
            "github": view.and_then(|v| v.github.as_ref()).map_or_else(|| json!({}), |g| json!({ "repo": g.repo, "host": g.host })),
        },
        "form": { "open": p.form.open, "title": p.form.title.json(), "body": p.form.body.json() },
        "merge": merge,
        // "Changes and comments" on the card (phase 6).
        "prDetail": s.review.cap,
        "quotes": src.quotes.get(&info.id).map_or_else(Vec::new, |q| q.iter().map(|q| json!({
            "path": q.path, "first": q.first, "last": q.last,
        })).collect::<Vec<_>>()),
    })
}

/// The Pull Requests view (`{}` while it's closed).
pub(in crate::agents) fn prs_json(s: &BridgeState) -> Value {
    let list = &s.source.prs;
    if !list.open {
        return json!({});
    }
    let rows = list.rows.as_ref();
    let gh = rows.map(|r| &r.gh).or(s.source.gh.as_ref());
    let hosts = gh.map(|g| g.hosts.as_slice()).unwrap_or_default();
    json!({
        "show": list.show.as_ref().map(word).unwrap_or_default(),
        "folderId": list.folder_id,
        "loading": list.loading && rows.is_none(),
        "refreshing": list.loading,
        "failed": list.failed && rows.is_none(),
        "readMs": list.read_ms,
        // A row opens the pull request's view (phase 6).
        "detail": s.review.cap,
        "gh": gh.map_or_else(|| json!({}), gh_json),
        "more": rows.is_some_and(|r| r.more),
        "rows": rows.map_or_else(Vec::new, |r| r.prs.iter().map(|p| {
            let row = &p.row;
            json!({
                "number": row.number,
                "title": row.title,
                "repo": row.repo,
                "state": word(&row.state),
                "draft": row.draft,
                "updatedMs": row.updated_ms,
                "url": row.url,
                "canOpen": safe_url(&row.url, hosts),
                "thread": p.thread_id.clone().filter(|t| s.threads.contains_key(t)).unwrap_or_default(),
                "checks": row.checks.as_ref().map_or_else(|| json!({}), |c| json!({ "pass": c.pass, "fail": c.fail, "pending": c.pending })),
            })
        }).collect::<Vec<_>>()),
    })
}

/// Setup's Source control, and the new-thread form's worktree fields.
pub(in crate::agents) fn setup_json(s: &BridgeState) -> Value {
    let src = &s.source;
    json!({
        "available": src.cap,
        "gh": src.gh.as_ref().map_or_else(|| json!({}), gh_json),
        "worktreesRead": src.worktrees.is_some(),
        "worktrees": src.worktrees.as_deref().unwrap_or_default().iter().map(|w| json!({
            "id": w.id,
            "folder": s.folders.iter().find(|f| f.id == w.folder_id).map(|f| f.label.clone()).unwrap_or_default(),
            "label": w.label,
            "branch": w.branch,
            "thread": w.thread_id.as_ref().and_then(|t| s.threads.get(t)).map(|t| t.title.clone()).unwrap_or_default(),
            "missing": w.missing,
            "bytes": w.bytes.unwrap_or(0),
            "over": w.bytes_over,
            "unpushed": w.unpushed.unwrap_or(0),
        })).collect::<Vec<_>>(),
        "basesFolder": src.bases.0,
        "bases": src.bases.1.iter().map(|(name, current)| json!({ "name": name, "current": current })).collect::<Vec<_>>(),
        "creating": src.creating.as_ref().map_or_else(|| json!({}), |c| json!({
            "running": c.running, "lines": c.lines, "reason": c.reason,
        })),
    })
}
