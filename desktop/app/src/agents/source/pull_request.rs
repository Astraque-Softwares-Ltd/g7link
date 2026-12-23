// SPDX-License-Identifier: GPL-3.0-or-later
//! The pull request: opening, merging, and the Pull Requests list.

use g7_agents::api::{
    self, MergeMethod, PrCreateParams, PrInfo, PrListParams, PrMergeParams, PrMethodsResult, PrReadyParams,
    PrShow, PrViewParams,
};

use super::*;

// ---- The pull request ----

/// Reads the branch's pull request (`refresh`: past the host's cache).
pub(crate) fn read_pr(refresh: bool) {
    let Some(thread_id) = panel_thread() else { return };
    let seq = {
        let mut s = lock();
        if !s.source.shown {
            return;
        }
        let p = &mut s.source.panel;
        p.pr_seq += 1;
        p.pr_loading = true;
        p.pr_seq
    };
    changed();
    with_client(move |client| async move {
        let read = client.pr_view(PrViewParams { thread_id: thread_id.clone(), refresh }).await;
        {
            let mut s = lock();
            if s.source.panel.thread_id != thread_id || s.source.panel.pr_seq != seq {
                return;
            }
            s.source.panel.pr_loading = false;
            match read {
                Ok(view) => {
                    s.source.gh = Some(view.gh.clone());
                    s.source.panel.pr = Some(view);
                }
                Err(e) => tracing::debug!(error = %e, "the pull request wasn't read"),
            }
        }
        changed();
    });
}

/// The pull request dialog opens (the thread's title offered) or closes.
pub fn pr_form(open: bool) {
    {
        let mut s = lock();
        let title =
            s.open.as_ref().and_then(|o| s.threads.get(&o.id)).map(|t| t.title.clone()).unwrap_or_default();
        let form = &mut s.source.panel.form;
        form.open = open;
        if open && form.title.text.is_empty() && !form.title.asking {
            form.title.put(title);
        }
    }
    changed();
}

/// Opens a pull request; when the branch isn't pushed, after a push.
pub fn pr_create(title: String, body: String, base: String, draft: bool) {
    let title = title.trim().to_owned();
    if title.is_empty() || title.len() > api::MAX_PR_TITLE || body.len() > api::MAX_PR_BODY {
        return;
    }
    let pr = NewPr { title, body, base, draft };
    let pushed = lock()
        .source
        .panel
        .status
        .as_ref()
        .is_some_and(|st| st.upstream.is_some() && st.ahead.unwrap_or(0) == 0);
    if pushed {
        pr_create_now(pr);
    } else {
        lock().source.panel.form.then_open = Some(pr);
        push(String::new());
    }
}

pub(super) fn pr_create_now(pr: NewPr) {
    let Some(thread_id) = panel_thread() else { return };
    lock().source.panel.form.then_open = None;
    let params = PrCreateParams {
        thread_id,
        title: pr.title,
        body: pr.body,
        base: (!pr.base.is_empty()).then_some(pr.base),
        draft: pr.draft,
        by: by(),
    };
    let done: Then = Box::new(|| {
        {
            let mut s = lock();
            let form = &mut s.source.panel.form;
            form.open = false;
            form.title.put(String::new());
            form.body.put(String::new());
        }
        changed();
    });
    with_client(move |client| async move {
        match client.pr_create(params).await {
            Ok(job) => follow(client, job, Some(done)),
            Err(e) => refused(&e),
        }
    });
}

fn repo_of(p: &Panel) -> String {
    p.pr.as_ref().and_then(|v| v.github.as_ref()).map(|g| g.repo.clone()).unwrap_or_default()
}

pub(super) fn method_word(m: MergeMethod) -> &'static str {
    match m {
        MergeMethod::Squash => "squash",
        MergeMethod::Merge => "merge",
        MergeMethod::Rebase => "rebase",
    }
}

fn allows(methods: PrMethodsResult, m: MergeMethod) -> bool {
    match m {
        MergeMethod::Squash => methods.squash,
        MergeMethod::Merge => methods.merge,
        MergeMethod::Rebase => methods.rebase,
    }
}

/// The merge dialog opens: it reads the methods the repository allows.
pub fn merge_open() {
    let Some(thread_id) = panel_thread() else { return };
    let repo = {
        let mut s = lock();
        let p = &mut s.source.panel;
        let Some(pr) = p.pr.as_ref().and_then(|v| v.pr.as_ref()) else { return };
        let merge = Merge { number: pr.number, head: pr.head_oid.clone(), ..Default::default() };
        p.merge = Some(merge);
        repo_of(p)
    };
    changed();
    with_client(move |client| async move {
        let read = client.pr_methods(thread_id).await;
        {
            let mut s = lock();
            let last = s.source.methods.get(&repo).copied();
            let Some(m) = s.source.panel.merge.as_mut() else { return };
            match read {
                Ok(methods) => {
                    let order = [MergeMethod::Squash, MergeMethod::Merge, MergeMethod::Rebase];
                    m.method = last
                        .filter(|l| allows(methods, *l))
                        .or_else(|| order.into_iter().find(|x| allows(methods, *x)));
                    m.methods = Some(methods);
                }
                Err(_) => m.failed = true,
            }
        }
        changed();
    });
}

pub fn merge_method(word: &str) {
    let method = match word {
        "squash" => MergeMethod::Squash,
        "merge" => MergeMethod::Merge,
        "rebase" => MergeMethod::Rebase,
        _ => return,
    };
    if let Some(m) = lock().source.panel.merge.as_mut() {
        m.method = Some(method);
    }
    changed();
}

pub fn merge_looked(on: bool) {
    if let Some(m) = lock().source.panel.merge.as_mut() {
        m.looked = on;
    }
    changed();
}

/// The Merge button gained or lost the keyboard.
pub fn merge_focus(focused: bool) {
    if let Some(m) = lock().source.panel.merge.as_mut() {
        m.focused = focused;
    }
}

pub fn merge_close() {
    if lock().source.panel.merge.take().is_some() {
        changed();
    }
}

/// The merge may run: a method the repository allows; a click, or Enter on
/// the button reached with Tab (never a bare Enter); the tick when checks
/// failed or still run; the head the dialog showed.
pub(crate) fn merge_ready(m: &Merge, pr: &PrInfo, how: &str) -> bool {
    let allowed = m.methods.zip(m.method).is_some_and(|(x, method)| allows(x, method));
    let warned = pr.fail > 0 || pr.pending > 0;
    allowed
        && (how == "click" || (how == "key" && m.focused))
        && (!warned || m.looked)
        && pr.head_oid == m.head
}

/// Merges, pinned to the commit the dialog showed.
pub fn merge(how: &str) {
    let Some(thread_id) = panel_thread() else { return };
    let (params, repo, method) = {
        let mut s = lock();
        let p = &mut s.source.panel;
        let pr = p.pr.as_ref().and_then(|v| v.pr.as_ref());
        let (Some(m), Some(pr)) = (p.merge.as_ref(), pr) else { return };
        let Some(method) = m.method.filter(|_| merge_ready(m, pr, how)) else { return };
        let params = PrMergeParams { thread_id, number: m.number, method, head: m.head.clone(), by: by() };
        let repo = repo_of(p);
        p.merge = None;
        (params, repo, method)
    };
    changed();
    if !repo.is_empty() {
        lock().source.methods.insert(repo, method);
        save_prefs();
    }
    with_client(move |client| async move {
        match client.pr_merge(params).await {
            Ok(job) => follow(client, job, None),
            Err(e) => refused(&e),
        }
    });
}

/// Mark ready (a draft).
pub fn ready() {
    let Some(thread_id) = panel_thread() else { return };
    let Some(number) = lock().source.panel.pr.as_ref().and_then(|v| v.pr.as_ref()).map(|p| p.number) else {
        return;
    };
    with_client(move |client| async move {
        match client.pr_ready(PrReadyParams { thread_id, number, by: by() }).await {
            Ok(pr) => {
                if let Some(view) = lock().source.panel.pr.as_mut() {
                    view.pr = pr.or(view.pr.take());
                }
                changed();
                read_pr(true);
            }
            Err(e) => refused(&e),
        }
    });
}

/// Opens a pull request or a check, when it's on a host the GitHub CLI is
/// signed in to.
pub fn open_url(url: String) {
    let hosts = lock().source.gh.as_ref().map(|g| g.hosts.clone()).unwrap_or_default();
    if safe_url(&url, &hosts) {
        open_link(url);
    }
}

// ---- The Pull Requests list ----

/// Shows the list: "mine", "review" or "folder" (`folder_id`, "" for the open thread's).
pub fn prs_open(show: &str, folder_id: String) {
    let show = match show {
        "mine" => PrShow::Mine,
        "review" => PrShow::Review,
        "folder" => PrShow::Folder,
        _ => return,
    };
    {
        let mut s = lock();
        let folder_id = if folder_id.is_empty() {
            let open = s.open.as_ref().and_then(|o| s.threads.get(&o.id)).map(|t| t.folder_id.clone());
            open.unwrap_or_else(|| s.source.prs.folder_id.clone())
        } else {
            folder_id
        };
        let folder_id = if folder_id.is_empty() {
            s.folders.first().map(|f| f.id.clone()).unwrap_or_default()
        } else {
            folder_id
        };
        let list = &mut s.source.prs;
        if list.show != Some(show) || list.folder_id != folder_id {
            list.rows = None;
        }
        list.open = true;
        list.show = Some(show);
        list.folder_id = folder_id;
    }
    read_prs(false);
}

pub fn prs_close() {
    if std::mem::take(&mut lock().source.prs.open) {
        changed();
    }
}

pub fn prs_refresh() {
    read_prs(true);
}

fn read_prs(refresh: bool) {
    let Some((seq, show, folder_id)) = ({
        let mut s = lock();
        let list = &mut s.source.prs;
        match list.show {
            Some(show) if list.open => {
                list.seq += 1;
                list.loading = true;
                Some((list.seq, show, list.folder_id.clone()))
            }
            _ => None,
        }
    }) else {
        return;
    };
    changed();
    with_client(move |client| async move {
        let folder_id = (show == PrShow::Folder && !folder_id.is_empty()).then_some(folder_id);
        let read = client.pr_list(PrListParams { show, folder_id, refresh }).await;
        {
            let mut s = lock();
            if s.source.prs.seq != seq {
                return;
            }
            s.source.prs.loading = false;
            match read {
                Ok(rows) => {
                    s.source.gh = Some(rows.gh.clone());
                    s.source.prs.failed = false;
                    s.source.prs.read_ms = now_ms();
                    s.source.prs.rows = Some(rows);
                }
                Err(e) => {
                    tracing::debug!(error = %e, "pull requests weren't read");
                    s.source.prs.failed = true;
                }
            }
        }
        changed();
    });
}
