// SPDX-License-Identifier: MPL-2.0
//! `session.place` (reply on the PC, design §1.2 with the spike results of
//! §9.1): the one process a followed session runs in, the processes above it
//! with the terminals under each, and a few runs of its newest text, so that
//! G7 Link can find the session's window and prove it before it pastes.
//! Everything is read again on every call.
//!
//! - Claude: the process whose live status file names the session, else one
//!   whose command line resumes it without forking it.
//! - Codex: only a TUI whose command line resumes it (`codex resume <uuid>`).
//!   A TUI holds no session file open and the daemon that does is shared
//!   (spike S4), so any other open Codex session is refused `place`.
//! - Sessions in the Claude or Codex app are refused `place` (spike S2).
//! - Claude's working and waiting states come from its status file only,
//!   never from the transcript (spike S5); without one the state is a guess.
//!
//! - With Move to G7, a place also says what would still stop
//!   `session.continue` once the process is gone (`continue_block`): the
//!   same checks, in the same helper, as `session.continue` makes.
//!
//! Reads `stat`, `cmdline`, `comm` and the `exe` link of processes, Claude's
//! status files and the session's own file, as the session list does; never
//! `environ`. Blocking: called from `spawn_blocking`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::paths::Roots;
use super::procs::{self, Comm, Proc, Scan, Status};
use super::{Ctx, MAX_LOCKS, Tail, claude_source, codex_open, is_wrapper, not_found, tail};
use crate::api::*;
use crate::host::Host;
use crate::host::store::now_ms;

/// Text items the marks are taken from, newest first.
const MARK_ITEMS: usize = 3;
/// A run tells texts apart only with this many different characters.
const MARK_VARIETY: usize = 8;

impl Host {
    /// `session.place`. `NOT_FOUND` for a session that isn't listed or
    /// whose file can't be read. A place carries `continue_block`: what
    /// `session.continue` would still refuse once the process is gone.
    pub async fn session_place(self: &Arc<Self>, session_id: &str) -> Result<SessionPlaceResult, RpcError> {
        let listed = self.listed(session_id).await.ok_or_else(not_found)?;
        let roots = self.sessions.roots.clone();
        let (euid, host_pid) = (crate::client::euid(), std::process::id());
        let ctx = listed.ctx.clone();
        let mut found = tokio::task::spawn_blocking(move || find(&roots, euid, host_pid, &ctx, now_ms()))
            .await
            .map_err(|_| RpcError::new(ErrorCode::Internal, "The check failed."))??;
        if let SessionPlaceResult::Place(place) = &mut found {
            place.continue_block = self.continue_block(&listed.ctx).await?;
        }
        Ok(found)
    }
}

/// Where the session `ctx` runs now.
pub(super) fn find(
    roots: &Roots,
    euid: u32,
    host_pid: u32,
    ctx: &Ctx,
    now: u64,
) -> Result<SessionPlaceResult, RpcError> {
    find_with(roots, euid, host_pid, ctx, now, &procs::owner)
}

/// [`find`], with who owns a `/proc` entry decided by `owner`.
fn find_with(
    roots: &Roots,
    euid: u32,
    host_pid: u32,
    ctx: &Ctx,
    now: u64,
    owner: &dyn Fn(&Path) -> Option<u32>,
) -> Result<SessionPlaceResult, RpcError> {
    let refused =
        |reason, source| Ok(SessionPlaceResult::Refused(PlaceRefused { reason, agent: ctx.agent, source }));
    let scan = procs::scan(&roots.proc_root, euid, host_pid);
    let statuses = match ctx.agent {
        AgentId::Claude => procs::status_list(roots, &scan),
        AgentId::Codex => Vec::new(),
    };
    let agent = match holders(&scan, &statuses, ctx).as_slice() {
        [] => {
            let open = ctx.agent == AgentId::Codex && codex_still_open(roots, &scan, ctx, now);
            return refused(if open { PlaceRefusal::Place } else { PlaceRefusal::Ended }, ctx.source);
        }
        [one] => *one,
        _ => return refused(PlaceRefusal::Ambiguous, ctx.source),
    };
    let status = statuses.iter().find(|s| s.live && s.pid == agent.pid && s.uuid == ctx.uuid);
    let source = match ctx.agent {
        AgentId::Claude => {
            claude_source(status, agent.exe.as_deref(), agent.names_claude_session(&ctx.uuid), roots)
        }
        // Its command line resumes the session: a TUI, wherever the session began.
        AgentId::Codex => SessionSource::Terminal,
    };
    if source == SessionSource::DesktopApp {
        return refused(PlaceRefusal::Place, source);
    }
    let Newest { reader, items, mtime_ms, turn_unseen } = read_newest(ctx).map_err(|_| not_found())?;
    let (state, state_exact) = match status.and_then(|s| status_state(s.status.as_deref())) {
        Some(state) => (state, true),
        // A turn longer than the window: the reader saw neither its start nor its end.
        None if turn_unseen => (SessionState::Working, false),
        None => (reader.guess(now.saturating_sub(mtime_ms)), false),
    };
    let tree = procs::tree(&roots.proc_root);
    Ok(SessionPlaceResult::Place(SessionPlace {
        agent: ctx.agent,
        source,
        state,
        state_exact,
        pid: agent.pid,
        start_ticks: agent.start_ticks,
        pgrp: agent.pgrp,
        tty: agent.tty(),
        foreground: agent.foreground(),
        chain: chain(&roots.proc_root, euid, agent, &tree, owner),
        marks: marks(newest_texts(&items)),
        continue_block: None,
    }))
}

/// What a status file's `status` says, when it is a word this version knows.
fn status_state(status: Option<&str>) -> Option<SessionState> {
    match status? {
        "busy" => Some(SessionState::Working),
        "waiting" => Some(SessionState::NeedsYou),
        "idle" => Some(SessionState::Idle),
        _ => None,
    }
}

/// The processes that have the session, by pid; of an agent started by
/// another that names the session too (a launcher script), the inner one.
fn holders<'a>(scan: &'a Scan, statuses: &[Status], ctx: &Ctx) -> Vec<&'a Proc> {
    let uuid = ctx.uuid.as_str();
    let mut pids: HashSet<u32> = HashSet::new();
    match ctx.agent {
        AgentId::Claude => {
            pids.extend(statuses.iter().filter(|s| s.live && s.uuid == uuid).map(|s| s.pid));
            // A command line says only what the process started on: one whose
            // live status file names another session has moved on (`/resume`).
            let moved: HashSet<u32> =
                statuses.iter().filter(|s| s.live && s.uuid != uuid).map(|s| s.pid).collect();
            pids.extend(
                scan.procs
                    .values()
                    .filter(|p| p.comm == Comm::Claude && p.names_claude_session(uuid))
                    .filter(|p| !p.forks_session() && !moved.contains(&p.pid))
                    .map(|p| p.pid),
            );
        }
        AgentId::Codex => {
            pids.extend(scan.procs.values().filter(|p| p.resumes_codex_session(uuid)).map(|p| p.pid));
        }
    }
    let wraps = |outer: u32| pids.iter().any(|&inner| inner != outer && is_above(scan, outer, inner));
    let mut out: Vec<&Proc> =
        pids.iter().filter(|&&pid| !wraps(pid)).filter_map(|p| scan.procs.get(p)).collect();
    out.sort_by_key(|p| p.pid);
    out
}

/// `outer` is an ancestor of `inner` through agent processes.
fn is_above(scan: &Scan, outer: u32, inner: u32) -> bool {
    let mut at = inner;
    for _ in 0..MAX_PLACE_CHAIN {
        let Some(p) = scan.procs.get(&at) else { return false };
        if p.ppid == outer {
            return true;
        }
        at = p.ppid;
    }
    false
}

/// A Codex session no TUI names is still open by the list's other signs (a
/// write lock, a recent write, a Codex in its folder): it runs somewhere G7
/// can't tell.
fn codex_still_open(roots: &Roots, scan: &Scan, ctx: &Ctx, now: u64) -> bool {
    let locks: Vec<String> =
        tail::list_dir(&roots.codex_locks(), MAX_LOCKS).into_iter().map(|(name, _)| name).collect();
    let mtime = tail::stamp(&ctx.path).map_or(0, |s| s.mtime_ms());
    codex_open(scan, &ctx.uuid, &locks, now, mtime, Some(&ctx.cwd), None)
}

/// What the session file's newest window holds.
struct Newest {
    reader: Tail,
    /// Its items by `seq`.
    items: BTreeMap<u64, Item>,
    mtime_ms: u64,
    /// A Codex rollout whose window starts after the file's start and holds
    /// no turn marker: a turn may be running that the reader can't see, and
    /// its guess (idle) is not to be trusted.
    turn_unseen: bool,
}

fn read_newest(ctx: &Ctx) -> std::io::Result<Newest> {
    let window = tail::read_window(&ctx.path, None, 0)?;
    let mtime_ms = window.stamp.mtime_ms();
    let mut reader = Tail::new(ctx.agent, Some(PathBuf::from(&ctx.cwd)));
    let mut items = BTreeMap::new();
    for line in &window.lines {
        for item in reader.feed(line, mtime_ms) {
            items.insert(item.seq, item);
        }
    }
    let turn_unseen = ctx.agent == AgentId::Codex
        && window.more_before()
        && !window.lines.iter().any(|line| is_turn_marker(&line.bytes));
    Ok(Newest { reader, items, mtime_ms, turn_unseen })
}

/// A rollout line that starts or ends a Codex turn.
fn is_turn_marker(line: &[u8]) -> bool {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { return false };
    v.get("type").and_then(serde_json::Value::as_str) == Some("event_msg")
        && matches!(
            v.get("payload").and_then(|p| p.get("type")).and_then(serde_json::Value::as_str),
            Some("task_started" | "task_complete" | "turn_aborted")
        )
}

/// The processes above `agent`, parent first: see [`SessionPlace::chain`].
fn chain(
    proc_root: &Path,
    euid: u32,
    agent: &Proc,
    tree: &procs::Tree,
    owner: &dyn Fn(&Path) -> Option<u32>,
) -> Vec<Ancestor> {
    let mut chain = Vec::new();
    let mut seen = HashSet::from([agent.pid]);
    let mut below_start = agent.start_ticks;
    let mut next = agent.ppid;
    while chain.len() < MAX_PLACE_CHAIN && next > 1 && seen.insert(next) {
        let dir = proc_root.join(next.to_string());
        if owner(&dir) != Some(euid) {
            break;
        }
        let Some(stat) = procs::read_stat(&dir) else { break };
        // A parent can't start after its child: the pid was reused.
        if stat.start_ticks > below_start {
            break;
        }
        chain.push(Ancestor {
            pid: next,
            start_ticks: stat.start_ticks,
            comm: clean_cut(&stat.comm, MAX_PLACE_NAME).0,
            exe_name: tail::read_link(&dir.join("exe")).as_deref().and_then(exe_name),
            ptys_under: tree.complete.then(|| tree.ttys_under(next)),
        });
        below_start = stat.start_ticks;
        next = stat.ppid;
    }
    chain
}

/// A program's file name, never its path, without the ` (deleted)` a
/// program replaced since it started has.
fn exe_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    let name = clean_cut(name.strip_suffix(" (deleted)").unwrap_or(&name), MAX_PLACE_NAME).0;
    (!name.is_empty()).then_some(name)
}

/// The session's newest user and assistant texts, newest first.
fn newest_texts(items: &BTreeMap<u64, Item>) -> impl Iterator<Item = &str> {
    items
        .values()
        .rev()
        .filter(|i| matches!(i.kind, ItemKind::User | ItemKind::Assistant))
        .filter_map(|i| i.text.as_deref())
        .filter(|t| !t.trim().is_empty() && !is_wrapper(t))
        .take(MARK_ITEMS)
}

/// Up to [`MAX_PLACE_MARKS`] runs of [`PLACE_MARK_CHARS`] characters from
/// `texts` (newest first), whitespace removed, each from the end of a piece
/// of text a terminal shows as written: see [`pieces`]. Runs of mostly
/// punctuation, or of few different characters, are skipped.
pub(crate) fn marks<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in texts {
        for piece in pieces(text).iter().rev() {
            let mut end = piece.len();
            while end >= PLACE_MARK_CHARS {
                let run = &piece[end - PLACE_MARK_CHARS..end];
                end -= PLACE_MARK_CHARS;
                if !strong(run) {
                    continue;
                }
                let run: String = run.iter().collect();
                if !out.contains(&run) {
                    out.push(run);
                }
                if out.len() == MAX_PLACE_MARKS {
                    return out;
                }
            }
        }
    }
    out
}

fn strong(run: &[char]) -> bool {
    let alphanumeric = run.iter().filter(|c| c.is_alphanumeric()).count();
    alphanumeric * 2 >= run.len() && run.iter().collect::<HashSet<_>>().len() >= MARK_VARIETY
}

/// A character a terminal may draw as something else (markdown's marks):
/// a piece never holds one.
fn breaks_piece(c: char) -> bool {
    c.is_control()
        || matches!(c, '*' | '_' | '`' | '#' | '<' | '>' | '|' | '~' | '[' | ']' | '(' | ')' | '\\')
}

/// A line that starts a block the terminal draws its own way (a heading, a
/// quote, a table row, a code fence, a list item): its text without the
/// list marker.
fn block_line(line: &str) -> Option<&str> {
    if line.starts_with(['#', '>', '|', '`', '~']) {
        return Some(line);
    }
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        return Some(rest);
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        return line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") "));
    }
    None
}

/// `text` without whitespace, in pieces a run may come from: lines of one
/// paragraph join (wrapping only moves whitespace), while a markdown mark, a
/// block's line, or a line without letters or digits (a rule, a fence)
/// ends a piece.
fn pieces(text: &str) -> Vec<Vec<char>> {
    fn flush(piece: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
        if !piece.is_empty() {
            out.push(std::mem::take(piece));
        }
    }
    let mut out = Vec::new();
    let mut piece = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        if !line.chars().any(char::is_alphanumeric) {
            flush(&mut piece, &mut out);
            continue;
        }
        let block = block_line(line);
        if block.is_some() {
            flush(&mut piece, &mut out);
        }
        for c in block.unwrap_or(line).chars().filter(|c| !c.is_whitespace()) {
            if breaks_piece(c) {
                flush(&mut piece, &mut out);
            } else {
                piece.push(c);
            }
        }
        if block.is_some() {
            flush(&mut piece, &mut out);
        }
    }
    flush(&mut piece, &mut out);
    out
}

#[cfg(test)]
pub(crate) mod tests;
