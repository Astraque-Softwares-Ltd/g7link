// SPDX-License-Identifier: GPL-3.0-or-later
//! A thread or session as whole exchanges: your messages with their answers.
//! An answer can take thousands of steps, and once it's there they fold
//! behind "Worked for …"; so a page here and on phones comes without them
//! (`g7_agents_render::LeftOut`), and they're read when they're opened. The
//! host only knows single items.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use g7_agents::{
    api::{Item, ItemKind, SessionReadParams, SessionReadResult, ThreadReadParams, ThreadReadResult, Via},
    client::{Client, ClientError},
};
use g7link_core::{AgentLeftFile, AgentLeftOut, agent};

use super::timeline::{session_state, thread_state};
use super::*;

/// The items before a page are read until it has this many whole exchanges,
const EXCHANGES: usize = 10;
/// or this many items, or for this long: one answer can be longer than that.
const MOST_READ: usize = 6_000;
const MOST_TIME: Duration = Duration::from_millis(2_500);
/// Who asks for earlier messages gets one: an answer is read this far back
/// for the message it answers. (A phone waits 20 seconds for a page.)
const LONGEST_READ: usize = 24_000;
const LONGEST_TIME: Duration = Duration::from_secs(8);
/// A page has at most this much once its steps are left out: the oldest
/// exchanges past it wait for the next one, down to one.
const PAGE_ITEMS: usize = 100;
const PAGE_BYTES: usize = 200_000;
/// Steps shown of a turn that runs, or that ended without an answer.
const NEWEST_STEPS: usize = 40;
/// The same, for a view that has had them come in one by one.
const NEWEST_KEPT: usize = 200;
/// The open view keeps this many items while its end is shown, and shortens
/// what's further up only past [`READING_ITEMS`] while the user reads there.
pub(crate) const OPEN_ITEMS: usize = 1_000;
const READING_ITEMS: usize = 3_000;
// All that's held is drawn.
const _: () = assert!(render::bounds::MAX_ITEMS_IN >= 3 * READING_ITEMS);
/// How far past that it goes, so it isn't shortened for every new item.
const SPARE: usize = 100;
/// Reads of [`READ_PAGE`] steps for one click.
const STEP_READS: usize = 3;
/// A fold opens with its steps in it, unless they take longer than this.
const OPEN_WAIT: Duration = Duration::from_millis(250);

/// A page of a thread or session.
#[derive(Default)]
pub(super) struct Page {
    /// Oldest first.
    pub(super) items: Vec<Item>,
    /// The steps between them that were left out.
    pub(super) left_out: Vec<render::LeftOut>,
    pub(super) more: bool,
}

impl Page {
    /// Where it starts.
    fn start(&self) -> Option<u64> {
        first_of(self.items.first().map(|i| i.seq), &self.left_out)
    }
}

fn first_of(item: Option<u64>, left: &[render::LeftOut]) -> Option<u64> {
    item.into_iter().chain(left.first().map(|l| l.from)).min()
}

/// A page being put together, from its end back.
pub(super) struct Gather {
    before: Option<u64>,
    /// Not a chat's newest page.
    earlier: bool,
    items: Vec<Item>,
    entries: Vec<Entry>,
    more: bool,
    since: Instant,
}

impl Gather {
    pub(super) fn new(before: Option<u64>, now: Instant) -> Self {
        let earlier = before.is_some();
        Self { before, earlier, items: Vec::new(), entries: Vec::new(), more: true, since: now }
    }

    fn before(&self) -> Option<u64> {
        self.before
    }

    /// Items were read before [`before`](Self::before); `more`: there are
    /// others before them.
    pub(super) fn add(&mut self, mut items: Vec<Item>, more: bool) {
        // Nothing more can be asked for after an empty answer.
        self.more = more && !items.is_empty();
        self.before = items.first().map(|i| i.seq).or(self.before);
        items.retain(|i| i.kind != ItemKind::Unknown);
        self.entries.splice(0..0, items.iter().map(Entry::from_item));
        self.items.splice(0..0, items);
    }

    /// What was read isn't enough for a page yet.
    pub(super) fn wants_more(&self, now: Instant) -> bool {
        let whole = self.whole().len();
        let (most, time) =
            if self.earlier && whole == 0 { (LONGEST_READ, LONGEST_TIME) } else { (MOST_READ, MOST_TIME) };
        self.more
            && whole < EXCHANGES
            && self.items.len() < most
            && now.saturating_duration_since(self.since) < time
    }

    fn ins(&self) -> Vec<render::ItemIn<'_>> {
        self.entries.iter().filter_map(Entry::item_in).collect()
    }

    /// Where each exchange that's here from its start begins.
    fn whole(&self) -> Vec<usize> {
        let mut starts = render::turn_starts(&self.ins());
        let begins = |i: &Item| i.kind == ItemKind::User && i.deny_of.is_none() && i.via != Some(Via::Steer);
        if self.more && !self.items.first().is_some_and(begins) && !starts.is_empty() {
            starts.remove(0);
        }
        starts
    }

    /// The page. `state` is the thread's when this is its end, else `None`.
    pub(super) fn page(self, state: Option<render::ThreadState>) -> Page {
        let whole = self.whole();
        // An answer longer than all that was read is shown from there.
        let mut from = whole.first().copied().unwrap_or(0);
        let (keep, mut left_out) = render::shorten(&self.ins()[from..], state, NEWEST_STEPS, &[]);
        let kept = |n: usize| n >= from && keep[n - from];
        let (mut count, mut bytes, mut end) = (0, 0, self.items.len());
        let mut fits = from;
        for (k, &start) in whole.iter().enumerate().rev() {
            for n in (start..end).filter(|&n| kept(n)) {
                count += 1;
                bytes += size(&self.items[n]);
            }
            if k + 1 < whole.len() && (count > PAGE_ITEMS || bytes > PAGE_BYTES) {
                fits = end;
                break;
            }
            end = start;
        }
        // One exchange can still be more messages than a page may have.
        let over =
            (fits..self.items.len()).filter(|&n| kept(n)).count().saturating_sub(agent::MAX_PAGE_ITEMS);
        if over > 0 {
            fits = (fits..self.items.len()).filter(|&n| kept(n)).nth(over).unwrap_or(fits);
        }
        let more = self.more || fits > 0;
        let first = self.items.get(fits).map_or(0, |i| i.seq);
        left_out.retain(|l| l.from >= first);
        let keep: Vec<bool> = (0..self.items.len()).map(|n| n >= fits && kept(n)).collect();
        from = fits;
        let items =
            self.items.into_iter().zip(keep).skip(from).filter(|(_, keep)| *keep).map(|(i, _)| i).collect();
        Page { items, left_out, more }
    }
}

/// The text an item is sent with.
fn size(item: &Item) -> usize {
    let len = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    len(&item.text) + item.tool.as_ref().map_or(0, |t| len(&t.detail) + len(&t.output))
}

/// A thread's newest exchanges, or those before item `before`, with the
/// thread as it was read (its items are the page's).
pub(super) async fn thread(
    client: &Client,
    id: &str,
    before: Option<u64>,
) -> Result<(ThreadReadResult, Page), ClientError> {
    let mut gather = Gather::new(before, Instant::now());
    let mut head: Option<ThreadReadResult> = None;
    loop {
        let params = ThreadReadParams {
            thread_id: id.to_owned(),
            before_seq: gather.before(),
            limit: Some(READ_PAGE),
            ..Default::default()
        };
        let read = client.thread_read(params).await;
        let failed = read.is_err();
        let head = match (read, &mut head) {
            (Ok(mut read), head) => {
                gather.add(std::mem::take(&mut read.items), read.more_before);
                head.get_or_insert(read)
            }
            // What's here is worth showing.
            (Err(_), Some(head)) => head,
            (Err(e), None) => return Err(e),
        };
        if failed || !gather.wants_more(Instant::now()) {
            let state = before.is_none().then(|| thread_state(head.thread.state));
            return Ok((head.clone(), gather.page(state)));
        }
    }
}

/// [`thread`], for a session.
pub(super) async fn session(
    client: &Client,
    id: &str,
    before: Option<u64>,
) -> Result<(SessionReadResult, Page), ClientError> {
    let mut gather = Gather::new(before, Instant::now());
    let mut head: Option<SessionReadResult> = None;
    loop {
        let params = SessionReadParams {
            session_id: id.to_owned(),
            before_seq: gather.before(),
            limit: Some(READ_PAGE),
        };
        let read = client.session_read(params).await;
        let failed = read.is_err();
        let head = match (read, &mut head) {
            (Ok(mut read), head) => {
                gather.add(std::mem::take(&mut read.items), read.more_before);
                head.get_or_insert(read)
            }
            (Err(_), Some(head)) => head,
            (Err(e), None) => return Err(e),
        };
        if failed || !gather.wants_more(Instant::now()) {
            let state = before.is_none().then(|| session_state(head.session.state));
            return Ok((head.clone(), gather.page(state)));
        }
    }
}

/// What a page leaves out, as phones get it (the core cleans the paths).
pub(super) fn wire_left_out(left: &render::LeftOut) -> AgentLeftOut {
    AgentLeftOut {
        from: left.from,
        to: left.to,
        turn: (left.turn > 0).then_some(left.turn),
        steps: left.steps,
        start: left.start_ms,
        end: left.end_ms,
        files: left
            .files
            .iter()
            .map(|f| AgentLeftFile { path: f.path.clone(), adds: f.adds, dels: f.dels })
            .collect(),
        more: left.more.into(),
        adds: left.adds,
        dels: left.dels,
    }
}

// ---- The open view ----

impl OpenView {
    fn ins(&self) -> Vec<render::ItemIn<'_>> {
        self.entries.iter().filter_map(|e| e.item_in()).collect()
    }

    /// Keeps the entries `keep` says yes to, one word per [`ins`](Self::ins).
    fn retain(&mut self, keep: Vec<bool>) {
        let gone: HashSet<u64> =
            self.ins().iter().zip(keep).filter(|(_, keep)| !keep).map(|(i, _)| i.seq).collect();
        self.entries.retain(|e| !gone.contains(&e.item.seq));
    }

    /// Where what's here starts: what's before it is asked for.
    pub(super) fn oldest(&self) -> Option<u64> {
        first_of(self.entries.first().map(|e| e.item.seq), &self.left_out)
    }

    /// Item `seq` is one of the steps left out.
    pub(super) fn is_left_out(&self, seq: u64) -> bool {
        self.left_out.iter().any(|l| l.has(seq))
            && self.entries.binary_search_by_key(&seq, |e| e.item.seq).is_err()
    }

    /// The thread's newest page: what's held stays around it.
    pub(super) fn take_newest(&mut self, page: Page) {
        let Some(from) = page.start() else {
            self.more |= page.more;
            return;
        };
        let last = self.entries.last().map(|e| e.item.seq).max(self.left_out.last().map(|l| l.to));
        if self.oldest().is_none_or(|oldest| oldest >= from) {
            self.more = page.more;
        } else if last.is_none_or(|last| last < from) {
            // Items between the two may be missing.
            self.entries.clear();
            self.left_out.clear();
            self.more = true;
        }
        let (keep, left_out) = render::meet(&self.ins(), &self.left_out, &page.left_out, from);
        self.retain(keep);
        self.left_out = left_out;
        for item in &page.items {
            self.apply(Entry::from_item(item));
        }
    }

    /// The page before `before`, where this one started when it was asked for.
    pub(super) fn take_older(&mut self, before: u64, page: Page) {
        // What it would join was let go meanwhile, or another reply brought it.
        if self.oldest().is_some_and(|oldest| oldest != before) {
            return;
        }
        self.more = page.more;
        for item in &page.items {
            self.apply(Entry::from_item(item));
        }
        self.left_out.splice(0..0, page.left_out);
    }

    /// The item to read before for the next steps of the run `from`; `None`
    /// when all of them are here.
    pub(super) fn unread_before(&self, from: u64) -> Option<u64> {
        let run = self.left_out.iter().find(|l| l.from == from)?;
        match self.entries.iter().map(|e| e.item.seq).find(|&seq| run.has(seq)) {
            Some(oldest) => (oldest > run.from).then_some(oldest),
            None => Some(run.to.saturating_add(1)),
        }
    }

    /// Steps of the run `from` were read before item `before`; `more`: others
    /// come before them.
    pub(super) fn take_steps(&mut self, from: u64, before: u64, items: &[Item], more: bool) {
        if self.unread_before(from) != Some(before) {
            return;
        }
        let Some(at) = self.left_out.iter().position(|l| l.from == from) else { return };
        let run = self.left_out[at].clone();
        for item in items.iter().filter(|i| run.has(i.seq)) {
            self.insert(Entry::from_item(item));
        }
        if !more || items.first().is_none_or(|i| i.seq <= from) {
            self.left_out.remove(at);
        }
    }

    /// Lets go of what a view that got long needn't have: the steps behind
    /// closed folds, then, while its end is shown, its oldest exchanges.
    pub(super) fn fit(&mut self, state: render::ThreadState) {
        if !std::mem::take(&mut self.grew) {
            return;
        }
        let reading = self.reading_at.is_some();
        let room = if reading { READING_ITEMS } else { OPEN_ITEMS };
        if self.entries.len() <= room + SPARE {
            return;
        }
        // Steps in view don't go from under who reads there.
        let newest = if reading { READING_ITEMS } else { NEWEST_KEPT };
        let (keep, left_out) =
            render::trim(&self.ins(), &self.left_out, Some(state), newest, &self.open_keys);
        self.retain(keep);
        self.left_out = left_out;
        let over = self.entries.len().saturating_sub(room);
        if reading || over == 0 {
            return;
        }
        let starts = render::turn_starts(&self.ins());
        self.entries.drain(..starts.into_iter().find(|&n| n >= over).unwrap_or(over));
        let first = self.entries.first().map_or(0, |e| e.item.seq);
        self.left_out.retain(|l| l.from > first);
        self.more = true;
    }
}

impl Render {
    /// The runs left out behind the row `key` (or the changed file with that
    /// key), newest first, and whether the row stands for the run itself.
    fn unread_behind(&self, key: &str) -> (Vec<u64>, bool) {
        use render::RowKind as K;
        let kind = |key: &str| self.built.get(key).map(|(row, _, _)| &row.kind);
        let newest_first = |left: &[u64]| left.iter().rev().copied().collect();
        match kind(key) {
            Some(K::LeftOut { from, .. }) => (vec![*from], true),
            Some(K::Fold { left, .. }) => (newest_first(left), false),
            Some(_) => (Vec::new(), false),
            None => match key.rsplit_once(':').and_then(|(row, _)| kind(row)) {
                Some(K::Changes { left, .. }) => (newest_first(left), false),
                _ => (Vec::new(), false),
            },
        }
    }
}

/// Opens or closes a row; the steps left out behind it are read first, and
/// a row that stands for some brings them in.
pub fn toggle(key: String) {
    let (runs, stands_for_them) = bridge().render().unread_behind(&key);
    let work = {
        let mut s = lock();
        let client = s.client.clone();
        let Some(open) = s.open.as_mut() else { return };
        let opens = !open.open_keys.contains(&key);
        let runs: Vec<u64> = runs.into_iter().filter(|run| !open.reading.contains(run)).collect();
        match client {
            Some(client) if (opens || stands_for_them) && !runs.is_empty() => {
                open.reading.extend(&runs);
                let row = (!stands_for_them).then(|| key.clone());
                Some((client, open.generation, open.kind, open.id.clone(), runs, row))
            }
            _ if stands_for_them => return,
            _ => {
                open.toggle(&key);
                None
            }
        }
    };
    match work {
        None => rerender(),
        Some((client, generation, kind, id, runs, row)) => {
            if row.is_none() {
                rerender();
            }
            core_host::spawn(open_with_steps(client, generation, kind, id, runs, row));
        }
    }
}

async fn open_with_steps(
    client: Client,
    generation: u64,
    kind: OpenKind,
    id: String,
    runs: Vec<u64>,
    row: Option<String>,
) {
    // Once: whoever closes it while its steps are read keeps it closed.
    let mut row = row;
    let mut open_row = |s: &mut BridgeState| {
        if let Some(row) = row.take()
            && let Some(open) = s.open.as_mut().filter(|o| o.generation == generation)
            && !open.open_keys.contains(&row)
        {
            open.toggle(&row);
        }
    };
    {
        let mut reads = std::pin::pin!(read_steps(&client, generation, kind, &id, &runs));
        tokio::select! {
            () = &mut reads => {}
            () = tokio::time::sleep(OPEN_WAIT) => {
                open_row(&mut lock());
                rerender();
                reads.await;
            }
        }
    }
    {
        let mut s = lock();
        open_row(&mut s);
        if let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) {
            open.reading.retain(|run| !runs.contains(run));
        }
    }
    rerender();
    // The inspector's steps.
    changed();
}

/// Reads the steps of `runs`, one run after the other, as far as one click goes.
async fn read_steps(client: &Client, generation: u64, kind: OpenKind, id: &str, runs: &[u64]) {
    let mut reads = 0;
    for &run in runs {
        while reads < STEP_READS {
            let before = {
                let s = lock();
                let Some(open) = s.open.as_ref().filter(|o| o.generation == generation) else { return };
                open.unread_before(run)
            };
            let Some(before) = before else { break };
            reads += 1;
            let read = match kind {
                OpenKind::Thread => {
                    let params = ThreadReadParams {
                        thread_id: id.to_owned(),
                        before_seq: Some(before),
                        limit: Some(READ_PAGE),
                        ..Default::default()
                    };
                    client.thread_read(params).await.map(|page| (page.items, page.more_before))
                }
                OpenKind::Session => {
                    let params = SessionReadParams {
                        session_id: id.to_owned(),
                        before_seq: Some(before),
                        limit: Some(READ_PAGE),
                    };
                    client.session_read(params).await.map(|page| (page.items, page.more_before))
                }
                // A preview is read whole.
                OpenKind::Preview => return,
            };
            let (items, more) = match read {
                Ok(read) => read,
                Err(e) => {
                    crate::bridge::app::show_message(request_error(&e, Request::Read));
                    return;
                }
            };
            let mut s = lock();
            let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
            open.take_steps(run, before, &items, more);
        }
    }
}
