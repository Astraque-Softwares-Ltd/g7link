// SPDX-License-Identifier: MPL-2.0
//! Following one session: its new items, and the loop that looks.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use super::listing::{Ctx, build};
use super::reader::{Tail, read_tail};
use super::tail::{Follower, Poll};
use super::{Inner, not_found, tail};
use crate::api::*;
use crate::host::Host;
use crate::host::store::now_ms;

/// A watch to start: the session's id and what the scan knows of it.
type NewWatch = (String, Ctx);

/// A session some connection watches.
#[derive(Debug)]
pub(super) struct Watch {
    follower: Follower,
    pub(super) tail: Tail,
    pub(super) items: BTreeMap<u64, Item>,
}

impl Host {
    /// `session.watch`: names the one session this connection follows.
    pub async fn session_watch(
        self: &Arc<Self>,
        client: u64,
        session_id: Option<String>,
    ) -> Result<(), RpcError> {
        let Some(id) = session_id else {
            self.hub.set_watch(client, None);
            return Ok(());
        };
        let listed = self.listed(&id).await.ok_or_else(not_found)?;
        if !self.hub.set_watch(client, Some(id.clone())) {
            return Err(RpcError::new(ErrorCode::Limit, "4 sessions are being watched."));
        }
        let scan = self.sessions.scan_lock.lock().await;
        let missing = !self.sessions.lock().watches.contains_key(&id);
        if missing {
            let ctx = listed.ctx;
            let made = tokio::task::spawn_blocking(move || new_watch(&ctx)).await;
            if let Ok(Ok(watch)) = made {
                self.sessions.lock().watches.entry(id).or_insert(watch);
            }
        }
        drop(scan);
        self.sessions_wake();
        Ok(())
    }

    /// One loop tick: watched files every time, the list when `list_due`.
    async fn sessions_tick(self: &Arc<Self>, list_due: bool) {
        let _scan = self.sessions.scan_lock.lock().await;
        let watched = self.hub.watched_sessions();
        let (work, create): (Vec<(String, Ctx, Watch)>, Vec<NewWatch>) = {
            let mut inner = self.sessions.lock();
            inner.watches.retain(|id, _| watched.contains(id));
            let ctx_of = |inner: &Inner, id: &str| {
                inner.list.iter().find(|l| l.session.id == id).map(|l| l.ctx.clone())
            };
            let mut work = Vec::new();
            let mut create = Vec::new();
            for id in &watched {
                let Some(ctx) = ctx_of(&inner, id) else { continue };
                match inner.watches.remove(id) {
                    Some(watch) => work.push((id.clone(), ctx, watch)),
                    None => create.push((id.clone(), ctx)),
                }
            }
            (work, create)
        };
        let now = now_ms();
        let polled = tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            for (id, ctx) in create {
                if let Ok(watch) = new_watch(&ctx) {
                    out.push((id, ctx, watch, Vec::new(), None));
                }
            }
            for (id, ctx, mut watch) in work {
                let changed = poll_watch(&ctx, &mut watch);
                let stamp = tail::stamp(&ctx.path);
                out.push((id, ctx, watch, changed, stamp));
            }
            out
        })
        .await;
        if let Ok(polled) = polled
            && self.sessions.active()
        {
            let mut inner = self.sessions.lock();
            for (id, ctx, watch, changed, stamp) in polled {
                for item in &changed {
                    self.hub.broadcast(&Event::SessionItem(SessionItemEvent {
                        session_id: id.clone(),
                        item: item.clone(),
                    }));
                }
                if !changed.is_empty()
                    && let Some(stamp) = stamp
                {
                    let (mut session, _) = build(&id, &ctx, &watch.tail, stamp.mtime_ms(), now);
                    let since = match inner.since.get(&id) {
                        Some((state, since)) if *state == session.state => *since,
                        _ => now,
                    };
                    inner.since.insert(id.clone(), (session.state, since));
                    session.state_since_ms = since;
                    if let Some(listed) = inner.list.iter_mut().find(|l| l.session.id == id) {
                        listed.session = session.clone();
                    }
                    self.announce(&mut inner, &session);
                }
                inner.watches.insert(id, watch);
            }
        }
        if list_due {
            self.scan_locked().await;
        }
    }
}

/// Starts following a session: a window read, then appends from its end.
pub(super) fn new_watch(ctx: &Ctx) -> std::io::Result<Watch> {
    let (window, reader) = read_tail(ctx.agent, &ctx.path, Some(PathBuf::from(&ctx.cwd)))?;
    let mut items = BTreeMap::new();
    let mut replay = Tail::new(ctx.agent, Some(PathBuf::from(&ctx.cwd)));
    let mtime = window.stamp.mtime_ms();
    for line in &window.lines {
        for item in replay.feed(line, mtime) {
            items.insert(item.seq, item);
        }
    }
    trim(&mut items);
    Ok(Watch { follower: Follower::after(&window), tail: reader, items })
}

fn trim(items: &mut BTreeMap<u64, Item>) {
    while items.len() > SESSION_ITEMS_KEPT {
        items.pop_first();
    }
}

/// Reads what was appended; the items added or changed. After a rewrite
/// the window is read again and only items that differ are sent, with a
/// higher `rev`.
pub(super) fn poll_watch(ctx: &Ctx, watch: &mut Watch) -> Vec<Item> {
    let mut changed = Vec::new();
    match watch.follower.poll(&ctx.path) {
        Ok(Poll::Unchanged) | Err(_) => {}
        Ok(Poll::Lines(lines)) => {
            let mtime = tail::stamp(&ctx.path).map_or_else(now_ms, |s| s.mtime_ms());
            for line in &lines {
                for item in watch.tail.feed(line, mtime) {
                    watch.items.insert(item.seq, item.clone());
                    changed.push(item);
                }
            }
            trim(&mut watch.items);
        }
        Ok(Poll::Reset) => {
            let Ok(fresh) = new_watch(ctx) else { return changed };
            for (seq, item) in &fresh.items {
                match watch.items.get(seq) {
                    Some(old) if Item { rev: old.rev, ..item.clone() } == *old => {}
                    Some(old) => changed.push(Item { rev: old.rev.max(item.rev) + 1, ..item.clone() }),
                    None => changed.push(item.clone()),
                }
            }
            let mut items = fresh.items;
            for item in &changed {
                items.insert(item.seq, item.clone());
            }
            *watch = Watch { items, ..fresh };
        }
    }
    changed
}

pub(super) async fn scan_loop(host: Weak<Host>) {
    let every = SESSION_LIST_POLL_MS / SESSION_WATCH_POLL_MS;
    let mut tick: u64 = 0;
    loop {
        let Some(host) = host.upgrade() else { return };
        {
            let mut inner = host.sessions.lock();
            if !host.sessions.active() || !host.hub.wants_sessions() {
                inner.running = false;
                inner.watches.clear();
                inner.task = None;
                return;
            }
        }
        host.sessions_tick(tick.is_multiple_of(every)).await;
        drop(host);
        tick += 1;
        tokio::time::sleep(Duration::from_millis(SESSION_WATCH_POLL_MS)).await;
    }
}
