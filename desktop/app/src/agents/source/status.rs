// SPDX-License-Identifier: GPL-3.0-or-later
//! A folder's status as it changes, and the panel that shows it.

use std::collections::{BTreeSet, HashSet};

use g7_agents::api::{
    GitChangedEvent, GitFetchParams, GitStatusParams, Job, Origin, Purpose, ThreadInfo, ThreadSendParams,
    Wrote,
};

use super::*;
use crate::core_host;

// ---- Status ----

/// Reads the open thread's status; `pr`: its pull request too.
pub(crate) fn read_status(pr: bool) {
    let Some((thread_id, seq)) = ({
        let mut s = lock();
        let id = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread).map(|o| o.id.clone());
        let cap = s.source.cap;
        match id {
            Some(id) if cap => {
                s.source.follow_thread(&id);
                let p = &mut s.source.panel;
                p.seq += 1;
                p.loading = true;
                Some((id, p.seq))
            }
            _ => None,
        }
    }) else {
        return;
    };
    changed();
    with_client(move |client| async move {
        let params = GitStatusParams { thread_id: Some(thread_id.clone()), folder_id: None };
        let read = client.git_status(params).await;
        {
            let mut s = lock();
            let p = &mut s.source.panel;
            if p.thread_id != thread_id || p.seq != seq {
                return;
            }
            p.loading = false;
            match read {
                Ok(st) => {
                    // A file that went is forgotten; one that came starts ticked.
                    p.unticked.retain(|path| st.files.iter().any(|f| &f.path == path));
                    p.failed = false;
                    p.status = Some(st);
                }
                Err(e) => {
                    tracing::debug!(error = %e, "git status wasn't read");
                    p.failed = true;
                }
            }
        }
        changed();
        if pr {
            read_pr(false);
        }
    });
}

/// `git.changed`: the strip changes at once; the open thread's status is
/// read 300 ms after the last one.
pub(crate) fn git_changed(event: GitChangedEvent) {
    let seq = {
        let mut s = lock();
        let open = s.open.as_ref().is_some_and(|o| o.kind == OpenKind::Thread && o.id == event.thread_id);
        let thread = event.thread_id.clone();
        s.source.changed.insert(thread.clone(), event);
        if s.source.changed.len() > KNOWN_THREADS {
            let known: HashSet<String> = s.threads.keys().cloned().collect();
            s.source.changed.retain(|k, _| known.contains(k) || *k == thread);
        }
        open.then(|| {
            s.source.panel.seq += 1;
            s.source.panel.seq
        })
    };
    changed();
    let Some(seq) = seq else { return };
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        tokio::time::sleep(CHANGED_QUIET).await;
        if lock().source.panel.seq == seq {
            read_status(false);
        }
    });
}

/// `git.progress`: the shown job takes the new lines, or is read whole.
pub(crate) fn git_progress(job: Job) {
    let read = {
        let mut s = lock();
        let p = &mut s.source.panel;
        match p.job.as_mut().filter(|shown| shown.id == job.id) {
            Some(shown) => take_progress(shown, job).then(|| shown.id.clone()),
            None => None,
        }
    };
    changed();
    if let Some(id) = read {
        with_client(move |client| async move {
            if let Ok(job) = client.git_job(id).await {
                let mut s = lock();
                if let Some(shown) = s.source.panel.job.as_mut().filter(|j| j.id == job.id) {
                    *shown = job;
                }
                drop(s);
                changed();
            }
        });
    }
}

/// A thread's state arrived: the answer to an ask (`wrote`) fills its field.
pub(crate) fn thread_state(info: &ThreadInfo) {
    let Some(wrote) = info.wrote.as_ref() else { return };
    if take_wrote(&mut lock().source.panel, &info.id, wrote) {
        changed();
    }
}

/// `wrote` onto the panel's fields; true when anything changed.
pub(crate) fn take_wrote(p: &mut Panel, thread_id: &str, wrote: &Wrote) -> bool {
    if p.thread_id != thread_id {
        return false;
    }
    match wrote.purpose {
        Purpose::Commit => {
            let before = p.message.taken;
            p.message.answered(wrote.turn, wrote.at_ms, &wrote.text);
            before != p.message.taken
        }
        Purpose::Pr => {
            let before = p.form.title.taken;
            if p.form.title.answered(wrote.turn, wrote.at_ms, &wrote.text) {
                let (title, body) = split_title(&wrote.text);
                p.form.title.put(title);
                p.form.body.put(body);
            }
            let took = before != p.form.title.taken;
            if took {
                p.form.body.gave_up();
                p.form.body.asked_ms = None;
            }
            took
        }
        // A review is an ordinary message: nothing fills a field.
        Purpose::Review => false,
    }
}

/// A turn ended: a field stops showing "Asking…". An answer written since
/// the ask still fills it when it comes after the turn's end.
pub(crate) fn turn_ended(thread_id: &str) {
    let mut s = lock();
    let p = &mut s.source.panel;
    if p.thread_id == thread_id && (p.message.asking || p.form.title.asking) {
        p.message.gave_up();
        p.form.title.gave_up();
        p.form.body.gave_up();
        drop(s);
        changed();
    }
}

/// The host connected: whether it has `git`. A thread already open reads its status.
pub(crate) fn connected(cap: bool) {
    lock().source.cap = cap;
    if cap {
        let shown = lock().source.shown;
        read_status(shown);
    }
}

// ---- The panel ----

/// Opens or closes the panel. Opening reads the status, fetches, and reads
/// the pull request: the user asked to look.
pub fn panel(open: bool) {
    if std::mem::replace(&mut lock().source.shown, open) == open {
        return;
    }
    if open {
        // One panel at a time beside the transcript.
        super::super::scripts::give_way();
    }
    changed();
    if open {
        read_status(true);
        fetch();
    }
}

/// Refresh: fetch, the status, and the pull request past the cache.
pub fn refresh() {
    read_status(false);
    fetch();
    read_pr(true);
}

/// A quiet fetch: it shows as "Checked" moving on.
fn fetch() {
    let Some(thread_id) = panel_thread() else { return };
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        if p.fetching || p.job.as_ref().is_some_and(running) {
            return;
        }
        p.fetching = true;
    }
    changed();
    with_client(move |client| async move {
        if let Ok(mut job) = client.git_fetch(GitFetchParams { thread_id: thread_id.clone(), by: by() }).await
        {
            while running(&job) {
                tokio::time::sleep(JOB_EVERY).await;
                match client.git_job(job.id.clone()).await {
                    Ok(next) => job = next,
                    Err(_) => break,
                }
            }
        }
        {
            let mut s = lock();
            if s.source.panel.thread_id == thread_id {
                s.source.panel.fetching = false;
            }
        }
        read_status(false);
    });
}

pub fn tick(path: String, on: bool) {
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        if on {
            p.unticked.remove(&path);
        } else if p.status.as_ref().is_some_and(|st| st.files.iter().any(|f| f.path == path)) {
            p.unticked.insert(path);
        }
    }
    changed();
}

pub fn tick_all(on: bool) {
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        p.unticked = match (on, p.status.as_ref()) {
            (false, Some(st)) => st.files.iter().map(|f| f.path.clone()).collect(),
            _ => BTreeSet::new(),
        };
    }
    changed();
}

/// The commit message, or the pull request's title or description, changed.
pub fn field_edited(which: &str, text: String) {
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        match which {
            "message" => p.message.typed(text),
            "title" => p.form.title.typed(text),
            "body" => p.form.body.typed(text),
            _ => return,
        }
    }
    changed();
}

/// "Use the thread's title" for the commit message.
pub fn use_title() {
    {
        let mut s = lock();
        let Some(title) = s.open.as_ref().and_then(|o| s.threads.get(&o.id)).map(|t| t.title.clone()) else {
            return;
        };
        s.source.panel.message.put(title);
    }
    changed();
}

/// "Use <agent>'s message": the answer kept aside because the user typed.
pub fn use_offer(which: &str) {
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        if which == "pr" {
            if let Some(text) = p.form.title.offer.take() {
                let (title, body) = split_title(&text);
                p.form.title.put(title);
                p.form.body.put(body);
            }
        } else if let Some(text) = p.message.offer.take() {
            p.message.put(text);
        }
    }
    changed();
}

/// "Ask <agent> to write it": a visible message in the thread (§SC5.4).
pub fn ask(purpose: &str) {
    let purpose = match purpose {
        "commit" => Purpose::Commit,
        "pr" => Purpose::Pr,
        _ => return,
    };
    let Some(thread_id) = panel_thread() else { return };
    {
        let mut s = lock();
        let p = &mut s.source.panel;
        if purpose == Purpose::Commit {
            p.message.ask(now_ms());
        } else {
            p.form.title.ask(now_ms());
            p.form.body.ask(now_ms());
        }
    }
    changed();
    with_client(move |client| async move {
        let params = ThreadSendParams::ask(thread_id, purpose, Origin::launcher());
        if let Err(e) = client.thread_send_with(params).await {
            {
                let mut s = lock();
                let p = &mut s.source.panel;
                p.message.gave_up();
                p.form.title.gave_up();
                p.form.body.gave_up();
            }
            changed();
            tell(&reason_of(&e));
        }
    });
}
