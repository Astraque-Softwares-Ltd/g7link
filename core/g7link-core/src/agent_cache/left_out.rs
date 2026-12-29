// SPDX-License-Identifier: MPL-2.0
//! The steps the saved pages left out (`AgentItems::left_out`), kept beside
//! their thread's items: none of them is among those.

use g7link_protocol::messages::{AgentItems, AgentLeftOut, types};
use rusqlite::{Connection, OptionalExtension, params};

use super::{decode, encode, ms};
use crate::Result;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS left_out (
        pc TEXT NOT NULL, thread TEXT NOT NULL, seq_from INTEGER NOT NULL, seq_to INTEGER NOT NULL,
        body BLOB NOT NULL, PRIMARY KEY (pc, thread, seq_from)
    ) WITHOUT ROWID;
";

fn put(conn: &Connection, pc: &str, thread: &str, run: &AgentLeftOut) -> Result<()> {
    conn.execute(
        "INSERT INTO left_out (pc, thread, seq_from, seq_to, body) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (pc, thread, seq_from) DO UPDATE SET seq_to = excluded.seq_to, body = excluded.body",
        params![pc, thread, ms(run.from), ms(run.to), encode(types::AGENT_READ, run)?],
    )?;
    Ok(())
}

/// Saves what `page` leaves out in place of what was known there, and
/// forgets the items it leaves out.
pub(super) fn save(conn: &Connection, pc: &str, page: &AgentItems) -> Result<()> {
    let thread = &page.thread.id;
    let seqs = || page.items.iter().map(|i| i.seq);
    let from = seqs().chain(page.left_out.iter().map(|l| l.from)).min();
    let to = seqs().chain(page.left_out.iter().map(|l| l.to)).max();
    let (Some(from), Some(to)) = (from, to) else { return Ok(()) };
    // One that began before the page goes on up to it.
    let before: Option<AgentLeftOut> = conn
        .query_row(
            "SELECT body FROM left_out WHERE pc = ?1 AND thread = ?2 AND seq_from < ?3 AND seq_to >= ?3",
            params![pc, thread, ms(from)],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .optional()?
        .and_then(|body| decode(&body));
    cut(conn, pc, thread, from, to)?;
    if let Some(before) = before {
        let steps = u64::from(before.steps).min(from - before.from) as u32;
        put(conn, pc, thread, &AgentLeftOut { to: from - 1, steps, ..before })?;
    }
    for run in &page.left_out {
        conn.execute(
            "DELETE FROM items WHERE pc = ?1 AND thread = ?2 AND seq BETWEEN ?3 AND ?4",
            params![pc, thread, ms(run.from), ms(run.to)],
        )?;
        put(conn, pc, thread, run)?;
    }
    Ok(())
}

/// Forgets the runs with any step among `from..=to`.
pub(super) fn cut(conn: &Connection, pc: &str, thread: &str, from: u64, to: u64) -> Result<()> {
    conn.execute(
        "DELETE FROM left_out WHERE pc = ?1 AND thread = ?2 AND seq_from <= ?4 AND seq_to >= ?3",
        params![pc, thread, ms(from), ms(to)],
    )?;
    Ok(())
}

/// Whether item `seq` is among the steps left out.
pub(super) fn has(conn: &Connection, pc: &str, thread: &str, seq: u64) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM left_out WHERE pc = ?1 AND thread = ?2 AND seq_from <= ?3 AND seq_to >= ?3",
            params![pc, thread, ms(seq)],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// A thread's runs after item `first`, in order: what's before the oldest
/// saved item is read from the PC.
pub(super) fn after(conn: &Connection, pc: &str, thread: &str, first: u64) -> Result<Vec<AgentLeftOut>> {
    let mut stmt = conn.prepare(
        "SELECT body FROM left_out WHERE pc = ?1 AND thread = ?2 AND seq_from > ?3 ORDER BY seq_from",
    )?;
    let runs = stmt
        .query_map(params![pc, thread, ms(first)], |r| r.get::<_, Vec<u8>>(0))?
        .filter_map(|row| row.ok().and_then(|body| decode::<AgentLeftOut>(&body)))
        .filter(AgentLeftOut::is_valid)
        .collect();
    Ok(runs)
}

/// Forgets the runs of threads whose items aren't kept, and those before a
/// thread's oldest saved item.
pub(super) fn trim(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM left_out WHERE seq_from < COALESCE((SELECT MIN(seq) FROM items
         WHERE items.pc = left_out.pc AND items.thread = left_out.thread), 9223372036854775807)",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use g7link_protocol::{
        DeviceId,
        messages::{AgentItem, AgentThread},
    };

    use super::*;
    use crate::agent_cache::AgentCache;

    const PC: DeviceId = DeviceId([1; 32]);

    fn run(from: u64, to: u64) -> AgentLeftOut {
        let steps = u32::try_from(to - from + 1).unwrap();
        AgentLeftOut { from, to, steps, ..Default::default() }
    }

    fn page(seqs: &[u64], left_out: Vec<AgentLeftOut>) -> AgentItems {
        let item = |seq: &u64| AgentItem {
            seq: *seq,
            id: format!("m:{seq}"),
            kind: "assistant".into(),
            text: Some("Done".into()),
            ..Default::default()
        };
        AgentItems {
            thread: AgentThread {
                id: "a".repeat(32),
                agent: "claude".into(),
                state: "done".into(),
                mode: "ask".into(),
                ..Default::default()
            },
            items: seqs.iter().map(item).collect(),
            left_out,
            ..Default::default()
        }
    }

    fn saved(cache: &AgentCache) -> (Vec<u64>, Vec<(u64, u64)>) {
        let saved = cache.items(&PC, &"a".repeat(32)).unwrap().value;
        let runs = saved.left_out.iter().map(|l| (l.from, l.to)).collect();
        (saved.items.iter().map(|i| i.seq).collect(), runs)
    }

    #[test]
    fn what_a_page_leaves_out_is_kept_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AgentCache::open(dir.path()).unwrap();
        cache.save_page(&PC, &page(&[1, 50, 51, 90], vec![run(2, 49), run(52, 89)]), 1, true).unwrap();
        assert_eq!(saved(&cache), (vec![1, 50, 51, 90], vec![(2, 49), (52, 89)]));
        // A step that changes on the PC isn't one that was read.
        let step = page(&[60], Vec::new()).items.remove(0);
        cache.save_item(&PC, &"a".repeat(32), &step).unwrap();
        assert_eq!(saved(&cache).0, [1, 50, 51, 90]);
        // The next turn's steps, seen as they came, then left out by a page.
        for seq in 91..=100 {
            let step = page(&[seq], Vec::new()).items.remove(0);
            cache.save_item(&PC, &"a".repeat(32), &step).unwrap();
        }
        assert_eq!(saved(&cache).0.len(), 14);
        cache.save_page(&PC, &page(&[91, 100], vec![run(92, 99)]), 2, false).unwrap();
        assert_eq!(saved(&cache), (vec![1, 50, 51, 90, 91, 100], vec![(2, 49), (52, 89), (92, 99)]));
        // A rewind takes the last two turns.
        cache.cut(&PC, &"a".repeat(32), 51, 100).unwrap();
        assert_eq!(saved(&cache), (vec![1, 50], vec![(2, 49)]));
        cache.clear().unwrap();
        assert_eq!(saved(&cache), (Vec::new(), Vec::new()));
    }

    #[test]
    fn a_run_that_began_before_a_page_goes_on_up_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AgentCache::open(dir.path()).unwrap();
        cache.save_page(&PC, &page(&[1, 100], vec![run(2, 99)]), 1, true).unwrap();
        cache.save_page(&PC, &page(&[60, 100], vec![run(61, 99)]), 2, true).unwrap();
        assert_eq!(saved(&cache), (vec![1, 60, 100], vec![(2, 59), (61, 99)]));
        let left_out = cache.items(&PC, &"a".repeat(32)).unwrap().value.left_out;
        assert_eq!(left_out.iter().map(|l| l.steps).collect::<Vec<_>>(), [58, 39]);
    }

    #[test]
    fn runs_go_with_the_items_around_them() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AgentCache::open(dir.path()).unwrap();
        cache.save_page(&PC, &page(&[1, 100], vec![run(2, 99)]), 1, true).unwrap();
        let many: Vec<u64> = (101..=101 + crate::agent_cache::MAX_ITEMS as u64).collect();
        cache.save_page(&PC, &page(&many, Vec::new()), 2, true).unwrap();
        assert_eq!(saved(&cache).1, []);
        let left: i64 = cache.lock().query_row("SELECT COUNT(*) FROM left_out", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }
}
