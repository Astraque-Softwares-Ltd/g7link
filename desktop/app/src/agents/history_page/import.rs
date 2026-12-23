// SPDX-License-Identifier: GPL-3.0-or-later
//! Bringing in sessions, and looking at one before it is brought in.

use std::time::Duration;

use g7_agents::{
    api::{
        self, AgentId, Folder, FoundShow, ImportProgressEvent, Origin, SessionsScanParams,
        SessionsScannedEvent,
    },
    client::Client,
};
use serde_json::{Value, json};

use super::*;
use crate::core_host;

// ---- Bringing in sessions ----

/// Asks the host for the sessions it found (the first page, or the next),
/// after `wait` (the user may still be typing).
fn scan(more: bool, wait: Duration) {
    let seq = {
        let mut s = lock();
        let Some(import) = s.import.as_mut() else { return };
        if more && import.next_ms.is_none() {
            return;
        }
        import.rescan()
    };
    changed();
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        tokio::time::sleep(wait).await;
        let params = {
            let s = lock();
            let Some(import) = s.import.as_ref().filter(|i| i.seq == seq) else { return };
            SessionsScanParams {
                query: Some(import.query.clone()).filter(|q| !q.is_empty()),
                agent: import.agent,
                show: Some(FoundShow::All),
                before_ms: if more { import.next_ms } else { None },
                limit: Some(api::MAX_SCAN_LIMIT),
            }
        };
        let result = match connected_client().await {
            Some(client) => client.sessions_scan(params).await.ok(),
            None => None,
        };
        let finished = {
            let mut s = lock();
            let Some(import) = s.import.as_mut() else { return };
            if !import.scanned(seq, more, result) {
                return;
            }
            // A job that ended is told once the list says which came in.
            let ended = import.job.as_ref().is_some_and(|j| j.done.saturating_add(j.failed) >= j.total);
            if ended {
                import.finish();
            }
            ended
        };
        if finished {
            refresh();
        }
        changed();
    });
}

/// Opens "Bring in earlier sessions": the host starts looking at once.
pub fn import_open() {
    {
        let mut s = lock();
        if s.import.is_some() {
            return;
        }
        s.import = Some(history::Import::default());
    }
    scan(false, Duration::ZERO);
}

/// Leaves it; an import that runs goes on.
pub fn import_close() {
    let closed = {
        let mut s = lock();
        let preview = s.open.as_ref().is_some_and(|o| o.kind == OpenKind::Preview);
        (s.import.take().is_some(), preview)
    };
    if closed.1 {
        close();
    }
    if closed.0 {
        changed();
    }
}

pub fn import_query(query: String) {
    let changed_query = {
        let mut s = lock();
        let Some(import) = s.import.as_mut() else { return };
        let query = api::cut(query.trim(), api::MAX_SCAN_QUERY).to_owned();
        let differs = import.query != query;
        import.query = query;
        differs
    };
    if changed_query {
        scan(false, SEARCH_QUIET);
    }
}

/// "all", "claude" or "codex".
pub fn import_agent(word: &str) {
    let agent = AgentId::parse(word);
    {
        let mut s = lock();
        let Some(import) = s.import.as_mut() else { return };
        if import.agent == agent {
            return;
        }
        import.agent = agent;
    }
    scan(false, Duration::ZERO);
}

/// The next page of sessions.
pub fn import_more() {
    scan(true, Duration::ZERO);
}

pub fn import_pick(id: String) {
    if let Some(import) = lock().import.as_mut() {
        import.toggle(&id);
    }
    changed();
}

pub fn import_pick_group(key: String) {
    if let Some(import) = lock().import.as_mut() {
        import.toggle_group(&key);
    }
    changed();
}

/// Leaves every session picked.
pub fn import_clear() {
    if let Some(import) = lock().import.as_mut() {
        import.selected.clear();
    }
    changed();
}

/// Brings in the sessions picked, or only `only` (a preview's "Bring in 1").
pub fn import_start(only: String) {
    let ids = {
        let mut s = lock();
        let Some(import) = s.import.as_mut().filter(|i| i.job.is_none()) else { return };
        let ids = if only.is_empty() { import.selected.clone() } else { vec![only] };
        if ids.is_empty() {
            return;
        }
        import.done = None;
        ids
    };
    let asked = ids.clone();
    page_request(
        Request::Import,
        move |client| async move { client.sessions_import(ids, Origin::launcher()).await },
        move |job: api::SessionsImportResult| {
            if let Some(import) = lock().import.as_mut() {
                import.job =
                    Some(history::Job { id: job.job, ids: asked, done: 0, failed: 0, total: job.total });
            }
            changed();
        },
    );
}

/// Stops the import that runs; what came in stays.
pub fn import_cancel() {
    let Some(job) = lock().import.as_ref().and_then(|i| i.job.as_ref()).map(|j| j.id.clone()) else { return };
    page_request(Request::Import, move |client| async move { client.import_cancel(job).await }, |()| {});
}

/// How an import goes; when it ends the list is read again to say which
/// sessions came in.
pub(in crate::agents) fn import_progress(bridge: &Bridge, _client: &Client, e: &ImportProgressEvent) {
    let ended = {
        let mut s = bridge.lock();
        let Some(import) = s.import.as_mut() else { return };
        import.progress(&e.job, e.done, e.failed, e.total)
    };
    changed();
    if ended {
        scan(false, Duration::ZERO);
    }
}

/// The host found more sessions: the screen reads its list again (at most
/// once a second, as the host tells).
pub(in crate::agents) fn sessions_scanned(bridge: &Bridge, _client: &Client, e: &SessionsScannedEvent) {
    let again = {
        let mut s = bridge.lock();
        let Some(import) = s.import.as_mut() else { return };
        // The event counts every session; a filtered list keeps its own count.
        if import.query.is_empty() && import.agent.is_none() {
            import.total = e.total;
        }
        import.scanning = e.scanning;
        import.partial = e.partial;
        !import.loading && import.next_ms.is_none_or(|_| import.found.len() < api::MAX_SCAN_LIMIT as usize)
    };
    changed();
    if again {
        scan(false, Duration::ZERO);
    }
}

/// Looks at a found session before bringing it in.
pub fn preview_open(id: String) {
    open_at(OpenKind::Preview, id, None);
}

pub fn preview_close() {
    if lock().open.as_ref().is_some_and(|o| o.kind == OpenKind::Preview) {
        close();
    }
}

/// The session previewed, as the page's header and details show it.
pub(in crate::agents) fn preview_row(
    f: &api::Found,
    folders: &[Folder],
    home: Option<&std::path::Path>,
) -> Value {
    let path = match &f.folder_id {
        Some(id) => folders.iter().find(|x| &x.id == id).map(|x| shown_path(&x.path, home)),
        None => None,
    }
    .unwrap_or_else(|| shown_path(&f.cwd, home));
    json!({
        "id": f.id,
        "title": f.title,
        "agent": f.agent.as_str(),
        "agent_name": f.agent.display_name(),
        "folder": f.folder_label,
        "shown_cwd": path,
        "updated_ms": f.updated_ms,
        "state": "done",
        "source": word(&f.source),
        "selectable": history::Import::selectable(f),
        "brought_in": f.thread_id.is_some(),
    })
}
