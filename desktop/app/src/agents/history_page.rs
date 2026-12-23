// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 3 on the Agents page and for phones, with the host: a thread's
//! turns and what each changed, marks and shelves, search, bringing in
//! sessions found on this PC, the diff, rewind with its undo, fork, and the
//! restore points' switch. The state these read and write is in
//! [`history`](super::history); this is the I/O around it.

use g7_agents::api::{
    FoldersSetParams, ThreadCutEvent, ThreadMarkParams, ThreadRenameParams, ThreadShow, ThreadTurnsParams,
    ThreadsListParams, ThreadsSearchParams, TurnFilesParams,
};

use super::*;

mod diff;
mod import;
mod phones;
mod rewind;

pub(crate) use diff::{
    diff_close, diff_open, diff_scope, diff_select, diff_step, diff_uncommitted, pr_diff_open,
};
pub(crate) use import::{
    import_agent, import_cancel, import_clear, import_close, import_more, import_open, import_pick,
    import_pick_group, import_query, import_start, preview_close, preview_open,
};
pub(super) use import::{import_progress, preview_row, sessions_scanned};
pub(super) use phones::phone;
pub(crate) use rewind::{
    edit_from_here, fork_turn, rewind_apply, rewind_choose, rewind_close, rewind_focus, rewind_later,
    rewind_open, undo_rewind,
};

/// How long search waits after the last key.
const SEARCH_QUIET: Duration = Duration::from_millis(150);
/// Turns read for the open thread.
const TURNS_READ: u32 = api::MAX_TURNS_LIMIT;
/// Pages of one patch read at most (the host cuts a file at 1 MiB).
const PATCH_PAGES: usize = 64;

fn origin_of(from: &DeviceId) -> Origin {
    Origin::phone(from.to_string(), device_name(from))
}

// ---- Turns ----

/// The recorded turns of the open view whose files its Changes rows need,
/// among the items it shows; marked as asked.
fn want_paths(open: &mut OpenView) -> Vec<u32> {
    let shown: HashSet<u32> = open.entries.iter().filter_map(|e| e.item.turn).collect();
    let mut wanted = history::paths_wanted(&open.turns, &open.turn_paths, &open.paths_asked);
    wanted.retain(|n| shown.contains(n));
    open.paths_asked.extend(wanted.iter().copied());
    wanted
}

/// Reads the open thread's turns, then the files of its recorded ones.
pub(super) async fn read_turns(client: Client, generation: u64, thread_id: String) {
    let params =
        ThreadTurnsParams { thread_id: thread_id.clone(), before_turn: None, limit: Some(TURNS_READ) };
    let turns = match client.thread_turns(params).await {
        Ok(turns) => turns,
        Err(e) => {
            tracing::debug!(error = %e, "the thread's turns weren't read");
            return;
        }
    };
    let wanted = {
        let mut s = lock();
        let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
        let mut turns = turns;
        turns.sort_by_key(|t| t.turn);
        turns.dedup_by_key(|t| t.turn);
        open.turns = Arc::new(turns);
        want_paths(open)
    };
    rerender();
    read_paths(client, generation, thread_id, wanted).await;
}

/// Reads the first files of each of `turns`, for their Changes rows.
async fn read_paths(client: Client, generation: u64, thread_id: String, turns: Vec<u32>) {
    for turn in turns {
        let params = TurnFilesParams::new(thread_id.clone(), api::TurnRange::One(turn));
        let files = match client.turn_files(params).await {
            Ok(r) => r.files.into_iter().take(history::PATHS_KEPT).collect(),
            Err(e) => {
                tracing::debug!(error = %e, "a turn's files weren't read");
                Vec::new()
            }
        };
        {
            let mut s = lock();
            let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
            Arc::make_mut(&mut open.turn_paths).insert(turn, files);
        }
        rerender();
    }
}

/// A turn of a thread started, ended, or its restore point settled.
pub(super) fn turn_event(bridge: &Bridge, client: &Client, thread_id: &str, turn: &api::TurnInfo) {
    let read = {
        let mut s = bridge.lock();
        let Some(open) = s.open.as_mut().filter(|o| o.is(OpenKind::Thread, thread_id)) else { return };
        let new = open.turns.binary_search_by_key(&turn.turn, |t| t.turn).is_err();
        history::upsert_turn(Arc::make_mut(&mut open.turns), turn.clone());
        if new {
            // The next turn ends what the last rewind left to say.
            open.left.clear();
        }
        // A restore point recorded again names its files again.
        if turn.checkpoint == api::Checkpoint::Ready && !open.turn_paths.contains_key(&turn.turn) {
            open.paths_asked.remove(&turn.turn);
        }
        let wanted = want_paths(open);
        (!wanted.is_empty()).then_some((open.generation, wanted))
    };
    rerender();
    if let Some((generation, wanted)) = read
        && core_host::try_host().is_some()
    {
        core_host::spawn(read_paths(client.clone(), generation, thread_id.to_owned(), wanted));
    }
}

/// Items left a thread (a rewind) or came back (its undo): the open view
/// drops them, or reads them again; its turns are read again either way.
pub(super) fn cut_event(bridge: &Bridge, client: &Client, e: &ThreadCutEvent) {
    let generation = {
        let mut s = bridge.lock();
        let Some(open) = s.open.as_mut().filter(|o| o.is(OpenKind::Thread, &e.thread_id)) else { return };
        apply_cut(open, e.from_seq, e.to_seq, e.restored);
        open.generation
    };
    rerender();
    changed();
    if core_host::try_host().is_none() {
        return;
    }
    let (client, thread_id, restored) = (client.clone(), e.thread_id.clone(), e.restored);
    core_host::spawn(async move {
        if restored {
            let params = ThreadReadParams {
                thread_id: thread_id.clone(),
                limit: Some(READ_PAGE),
                ..Default::default()
            };
            if let Ok(page) = client.thread_read(params).await {
                let mut s = lock();
                if let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) {
                    for item in &page.items {
                        open.apply(Entry::from_item(item));
                    }
                }
            }
        }
        {
            let mut s = lock();
            if let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) {
                open.turn_paths = Arc::default();
                open.paths_asked.clear();
            }
        }
        read_turns(client, generation, thread_id).await;
        changed();
    });
}

/// A rewind took items `from..=to` out of the open view; its undo brings
/// them back (read again), and the files the rewind left aren't news any more.
pub(super) fn apply_cut(open: &mut OpenView, from: u64, to: u64, restored: bool) {
    if restored {
        open.left.clear();
    } else {
        open.entries.retain(|x| x.item.seq < from || x.item.seq > to);
    }
}

/// The message a search hit opened the thread at, when it isn't among the
/// items shown yet.
pub(super) fn focus_missing(open: &OpenView) -> Option<u64> {
    open.focus.filter(|seq| !open.entries.iter().any(|e| e.item.seq == *seq))
}

/// Reads earlier items until message `seq` is among them, within what the
/// view keeps; past that, the page that ends with it takes the view's place
/// (so no gap is ever shown between two pages).
pub(super) async fn read_to(client: Client, generation: u64, thread_id: String, seq: u64) {
    loop {
        let before = {
            let s = lock();
            let Some(open) = s.open.as_ref().filter(|o| o.generation == generation) else { return };
            if focus_missing(open).is_none() {
                break;
            }
            match open.entries.first().map(|e| e.item.seq) {
                Some(oldest) if oldest > seq && open.entries.len() + READ_PAGE as usize <= OPEN_ITEMS => {
                    oldest
                }
                _ => 0,
            }
        };
        let jump = before == 0;
        let params = ThreadReadParams {
            thread_id: thread_id.clone(),
            before_seq: Some(if jump { seq.saturating_add(1) } else { before }),
            limit: Some(READ_PAGE),
            ..Default::default()
        };
        let Ok(page) = client.thread_read(params).await else { break };
        {
            let mut s = lock();
            let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
            if jump {
                open.entries.clear();
            }
            open.more = page.more_before;
            for item in &page.items {
                open.apply(Entry::from_item(item));
            }
            if jump || page.items.is_empty() {
                break;
            }
        }
    }
    let wanted = {
        let mut s = lock();
        s.open.as_mut().filter(|o| o.generation == generation).map(want_paths).unwrap_or_default()
    };
    rerender();
    changed();
    read_paths(client, generation, thread_id, wanted).await;
}

// ---- Shelves, marks, renames ----

/// A thread's state changed: the shelf shown follows it.
pub(super) fn shelf_update(bridge: &Bridge, info: &ThreadInfo) {
    let mut s = bridge.lock();
    let Some((show, list)) = s.shelf.as_mut() else { return };
    let belongs = match show {
        ThreadShow::Archived => info.archived,
        ThreadShow::Snoozed => !info.archived && history::is_snoozed(info, now_ms()),
        ThreadShow::Main => false,
    };
    match list.iter().position(|t| t.id == info.id) {
        Some(at) if belongs => list[at] = info.clone(),
        Some(at) => {
            list.remove(at);
        }
        None if belongs => {
            list.push(info.clone());
            list.sort_by_key(|t| std::cmp::Reverse(t.updated_ms));
        }
        None => {}
    }
}

/// The list shows "main", "archived" or "snoozed".
pub fn show_shelf(word: &str) {
    let show = match word {
        "archived" => ThreadShow::Archived,
        "snoozed" => ThreadShow::Snoozed,
        _ => {
            if lock().shelf.take().is_some() {
                changed();
            }
            return;
        }
    };
    {
        let mut s = lock();
        // Shown at once (empty, or as last read) while it's read again.
        let keep =
            s.shelf.as_ref().filter(|(was, _)| *was == show).map(|(_, l)| l.clone()).unwrap_or_default();
        s.shelf = Some((show, keep));
    }
    changed();
    page_request(
        Request::Read,
        move |client| async move {
            let params =
                ThreadsListParams { limit: Some(LISTED_THREADS as u32), before_ms: None, show: Some(show) };
            client.threads_list_with(params).await
        },
        move |threads: Vec<ThreadInfo>| {
            let mut s = lock();
            if s.shelf.as_ref().is_some_and(|(was, _)| *was == show) {
                s.shelf = Some((show, threads));
            }
            drop(s);
            changed();
        },
    );
}

/// The marks the page sets: `what` is "pin", "unpin", "archive",
/// "unarchive", "unread", "read", "snooze" (until `until_ms`) or "unsnooze",
/// for up to 50 threads.
pub fn mark(ids: Vec<String>, what: &str, until_ms: u64) {
    let Some(params) = mark_params(ids, what, until_ms, now_ms()) else { return };
    page_request(
        Request::Mark,
        move |client| async move { client.thread_mark(params).await },
        |result: api::ThreadMarkResult| {
            for t in &result.threads {
                bridge().remember(t);
                shelf_update(bridge(), t);
            }
            lists_changed();
            if !result.busy.is_empty() {
                crate::bridge::app::show_message(tr!("Agents", "You can change it when the agent stops."));
            }
        },
    );
}

/// What `thread.mark` is asked: `None` for no thread, an unknown word, or
/// a snooze that isn't ahead and within 30 days.
pub(super) fn mark_params(
    mut ids: Vec<String>,
    what: &str,
    until_ms: u64,
    now_ms: u64,
) -> Option<ThreadMarkParams> {
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    ids.truncate(api::MAX_MARK_THREADS);
    if ids.is_empty() {
        return None;
    }
    let mut params = ThreadMarkParams::new(ids, Origin::launcher());
    match what {
        "pin" | "unpin" => params.pinned = Some(what == "pin"),
        "archive" | "unarchive" => params.archived = Some(what == "archive"),
        "unread" | "read" => params.unread = Some(what == "unread"),
        "snooze" if until_ms > 0 && history::snooze_ok(until_ms, now_ms) => {
            params.snooze_until_ms = Some(until_ms)
        }
        "unsnooze" => params.snooze_until_ms = Some(0),
        _ => return None,
    }
    Some(params)
}

/// Renames a thread (empty is refused).
pub fn rename(id: String, title: String) {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return;
    }
    let title = api::cut(&title, api::MAX_TITLE).to_owned();
    page_request(
        Request::Mark,
        move |client| async move {
            client.thread_rename(ThreadRenameParams { thread_id: id, title, by: None }).await
        },
        |info: ThreadInfo| {
            bridge().remember(&info);
            shelf_update(bridge(), &info);
            changed();
            lists_changed();
        },
    );
}

// ---- Search ----

/// The list's search field changed: threads are searched 150 ms after the
/// last key, and only the newest search's hits are shown.
pub fn search(query: String, archived: bool) {
    let seq = lock().search.typed(&query, archived);
    changed();
    let Some(seq) = seq else { return };
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        tokio::time::sleep(SEARCH_QUIET).await;
        let params = {
            let s = lock();
            if s.search.seq != seq {
                return;
            }
            ThreadsSearchParams {
                query: s.search.query.clone(),
                limit: Some(api::MAX_SEARCH_LIMIT),
                cursor: None,
                archived: s.search.archived,
            }
        };
        let Some(client) = connected_client().await else {
            lock().search.answered(seq, None);
            changed();
            return;
        };
        let result = client.threads_search(params).await;
        if let Err(e) = &result {
            tracing::debug!(error = %e, "the search failed");
        }
        if lock().search.answered(seq, result.ok()) {
            changed();
        }
    });
}

/// Opens the thread of a hit at its message (0: the title, the newest).
pub fn open_hit(thread_id: String, seq: u64) {
    open_at(OpenKind::Thread, thread_id, (seq > 0).then_some(seq));
}

// ---- Setup ----

/// A folder's "Keep a restore point for each turn".
pub fn set_folder_checkpoints(id: String, on: bool) {
    page_request(
        Request::Setting,
        move |client| async move {
            client
                .folders_set_with(FoldersSetParams { id, checkpoints: Some(on), ..Default::default() })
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

/// Reads what the host keeps, for Setup's History line.
pub fn store_info() {
    let Some(client) = ({
        let s = lock();
        s.client.clone().filter(|_| s.history)
    }) else {
        return;
    };
    if core_host::try_host().is_none() {
        return;
    }
    core_host::spawn(async move {
        if let Ok(info) = client.store_info().await {
            lock().store = Some(info);
            changed();
        }
    });
}
