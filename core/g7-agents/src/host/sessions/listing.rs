// SPDX-License-Identifier: MPL-2.0
//! The list: a scan of both agents' files, and what holds each session open.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::codex_files::CodexMeta;
use super::paths::Roots;
use super::procs::{Comm, Status};
use super::reader::{Tail, read_tail};
use super::tail::Stamp;
use super::{
    MAX_DAY_ENTRIES, MAX_LOCKS, MAX_META_LINE, MAX_PROJECT_FOLDERS, MAX_TRANSCRIPTS, OWN_WRITE_SLACK_MS,
    RECENT_WRITE_MS, UNHELD_QUIET_MS, codex_app, codex_files, paths, procs, tail,
};
use crate::api::*;

// ---- The list ----

/// What a scan learned about a session besides its file's tail.
#[derive(Debug, Clone)]
pub(super) struct Ctx {
    pub(super) agent: AgentId,
    pub(super) uuid: String,
    pub(super) path: PathBuf,
    pub(super) open: bool,
    /// A live process runs the session now. Claude: a live status file names
    /// it, or a `claude` whose command line names it that neither forks it
    /// nor has a live status file naming another session (it moved on, as
    /// `session.place` finds). Codex: the same as `open`.
    pub(super) held: bool,
    /// Claude's live status file: its `status`, `waitingFor`, and when it changed.
    pub(super) live: Option<(Option<String>, Option<String>, u64)>,
    pub(super) title_hint: Option<String>,
    pub(super) cwd: String,
    pub(super) source: SessionSource,
    pub(super) folder_id: Option<String>,
    pub(super) folder_label: String,
    pub(super) blocked: Option<ContinueBlock>,
}

#[derive(Debug, Clone)]
pub(super) struct Listed {
    pub(super) session: Session,
    pub(super) ctx: Ctx,
}

/// A file's reader, kept while the file is unchanged.
#[derive(Debug)]
pub(super) struct Cached {
    pub(super) stamp: Stamp,
    pub(super) tail: Tail,
    /// Codex: the first line's facts, for this device and inode.
    meta: Option<(u64, u64, CodexMeta)>,
}

/// The session's state and its time, from the scan's facts and the tail.
///
/// A turn the usage limit stopped (the tail's last entry) reads as idle with
/// `limit`, over a live status written no later than that entry; a newer
/// "busy" or "waiting" means the session went on.
///
/// A guess of working or needing you for a session no live process holds
/// (its process went on to another session) turns idle after
/// [`UNHELD_QUIET_MS`] of quiet: nothing will end that turn in the file.
pub(super) fn build(id: &str, ctx: &Ctx, reader: &Tail, mtime_ms: u64, now: u64) -> (Session, u64) {
    let quiet = now.saturating_sub(mtime_ms);
    let guessed = || match reader.guess(quiet) {
        SessionState::Working | SessionState::NeedsYouGuess if !ctx.held && quiet >= UNHELD_QUIET_MS => {
            (SessionState::Idle, true, None, mtime_ms)
        }
        state => (state, true, None, mtime_ms),
    };
    let stopped = reader.limit().filter(|_| ctx.open);
    let live_after = |limit_at: u64| ctx.live.as_ref().filter(|(_, _, at)| *at > limit_at);
    let (state, state_guess, waiting_for, since_hint) = if !ctx.open {
        (SessionState::Ended, false, None, mtime_ms)
    } else if let Some((_, limit_at)) = stopped
        && live_after(limit_at)
            .is_none_or(|(status, _, _)| !matches!(status.as_deref(), Some("busy" | "waiting")))
    {
        // The transcript records the limit: not a guess.
        (SessionState::Idle, false, None, limit_at)
    } else {
        match &ctx.live {
            Some((status, waiting, at)) => match status.as_deref() {
                Some("waiting") => (
                    SessionState::NeedsYou,
                    false,
                    waiting.as_deref().map(|w| clean_cut(w, MAX_WAITING_FOR).0).filter(|w| !w.is_empty()),
                    *at,
                ),
                Some("busy") => (SessionState::Working, false, None, *at),
                Some("idle") => (SessionState::Idle, false, None, *at),
                _ => guessed(),
            },
            None => guessed(),
        }
    };
    let limit = stopped.filter(|_| state == SessionState::Idle).map(|(resets_ms, _)| SessionLimit {
        resets_ms: resets_ms.filter(|t| *t > now && *t <= now.saturating_add(SESSION_LIMIT_AHEAD_MS)),
    });
    let active =
        matches!(state, SessionState::Working | SessionState::NeedsYou | SessionState::NeedsYouGuess);
    let finished = matches!(state, SessionState::Idle | SessionState::Ended);
    let title = ctx
        .title_hint
        .clone()
        .or_else(|| reader.title())
        .map(|t| clean_cut(t.trim(), MAX_TITLE).0)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| ctx.agent.display_name().to_owned());
    let session = Session {
        id: id.to_owned(),
        agent: ctx.agent,
        title,
        cwd: ctx.cwd.clone(),
        folder_id: ctx.folder_id.clone(),
        folder_label: ctx.folder_label.clone(),
        state,
        state_guess,
        state_since_ms: 0,
        waiting_for,
        source: ctx.source,
        open: ctx.open,
        updated_ms: mtime_ms,
        last_seq: reader.last_seq(),
        step: if active { reader.step().map(|s| clean_cut(&s, MAX_STEP).0) } else { None },
        summary: if finished {
            reader
                .summary()
                .map(|t| cut(&collapse_whitespace(&clean(t)), MAX_SUMMARY).to_owned())
                .filter(|t| !t.is_empty())
        } else {
            None
        },
        can_continue: ctx.blocked.is_none(),
        blocked: ctx.blocked,
        limit,
    };
    (session, since_hint)
}

/// The same session apart from the fields that change on every write.
pub(super) fn same_but_progress(a: &Session, b: &Session) -> bool {
    let quiet = |s: &Session| Session { updated_ms: 0, last_seq: 0, step: None, ..s.clone() };
    quiet(a) == quiet(b)
}

pub(super) fn claude_source(
    status: Option<&Status>,
    proc_exe: Option<&Path>,
    matched_argv: bool,
    roots: &Roots,
) -> SessionSource {
    let in_app = |exe: &Path| roots.claude_app_dir.as_ref().is_some_and(|dir| exe.starts_with(dir));
    match status.and_then(|s| s.entrypoint.as_deref()) {
        Some("claude-desktop") => SessionSource::DesktopApp,
        Some("cli") => SessionSource::Terminal,
        _ if proc_exe.is_some_and(in_app) => SessionSource::DesktopApp,
        // Started with the session's id on its command line, outside the app: a terminal.
        _ if matched_argv => SessionSource::Terminal,
        _ => SessionSource::Other,
    }
}

/// What one list scan needs, owned, for `spawn_blocking`.
pub(super) struct ScanJob {
    pub(super) roots: Roots,
    pub(super) euid: u32,
    pub(super) host_pid: u32,
    pub(super) now: u64,
    pub(super) ours: HashSet<String>,
    /// `(id, label, canonical path)`.
    pub(super) folders: Vec<(String, String, PathBuf)>,
    /// Ready to start a thread, by agent (`None`: not probed yet).
    pub(super) ready: [Option<bool>; 2],
    pub(super) cache: HashMap<String, Cached>,
    pub(super) index: Option<(Stamp, HashMap<String, String>)>,
}

pub(super) struct ScanDone {
    pub(super) list: Vec<Listed>,
    pub(super) cache: HashMap<String, Cached>,
    pub(super) index: Option<(Stamp, HashMap<String, String>)>,
}

/// The agent folder holding `cwd`: the longest whose path is a
/// component-wise prefix of it once links are resolved.
pub(super) fn folder_of<'a>(
    cwd: &str,
    folders: &'a [(String, String, PathBuf)],
) -> (PathBuf, Option<&'a (String, String, PathBuf)>) {
    let canonical = std::fs::canonicalize(cwd).unwrap_or_else(|_| PathBuf::from(cwd));
    let best = folders
        .iter()
        .filter(|(_, _, path)| paths::is_within(&canonical, path))
        .max_by_key(|(_, _, path)| path.components().count());
    (canonical, best)
}

pub(super) fn last_component(cwd: &str) -> String {
    let name = Path::new(cwd)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| cwd.to_owned());
    clean_cut(&name, MAX_LABEL).0
}

/// A Codex rollout's first-line facts: from the window when it reached the
/// start, else from the cache for the same file, else read (1 MiB at most).
fn codex_meta(
    path: &Path,
    stamp: &Stamp,
    reader: &Tail,
    cached: Option<(u64, u64, CodexMeta)>,
) -> Option<CodexMeta> {
    if let Tail::Codex(t) = reader
        && let Some(meta) = &t.meta
    {
        return Some(meta.clone());
    }
    if let Some((dev, ino, meta)) = cached
        && dev == stamp.dev
        && ino == stamp.ino
    {
        return Some(meta);
    }
    let head = tail::read_head(path, MAX_META_LINE).ok()?;
    let end = head.iter().position(|&b| b == b'\n')?;
    codex_files::parse_meta(&head[..end])
}

pub(super) fn scan_blocking(job: ScanJob) -> ScanDone {
    let ScanJob { roots, euid, host_pid, now, ours, folders, ready, mut cache, mut index } = job;
    let scan = procs::scan(&roots.proc_root, euid, host_pid);
    let statuses = procs::statuses(&roots, &scan);
    let oldest = now.saturating_sub(SESSION_WINDOW_MS);
    let live: HashSet<&str> = statuses.values().filter(|s| s.live).map(|s| s.uuid.as_str()).collect();
    let live_by_pid: HashMap<u32, &str> =
        statuses.values().filter(|s| s.live).map(|s| (s.pid, s.uuid.as_str())).collect();
    let mut found: HashMap<String, (AgentId, String, PathBuf, Stamp)> = HashMap::new();
    let mut keep = |agent: AgentId, uuid: &str, path: PathBuf, stamp: Stamp| {
        let Some(id) = paths::session_id(agent, uuid) else { return };
        if ours.contains(uuid) {
            return;
        }
        if found.get(&id).is_none_or(|(_, _, _, old)| stamp.mtime_ns > old.mtime_ns) {
            found.insert(id, (agent, uuid.to_owned(), path, stamp));
        }
    };
    for (_, folder) in tail::list_dir(&roots.claude_projects(), MAX_PROJECT_FOLDERS) {
        if !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        for (name, path) in tail::list_dir(&folder, MAX_TRANSCRIPTS) {
            let Some(uuid) = paths::transcript_uuid(&name) else { continue };
            let Some(stamp) = tail::stamp(&path) else { continue };
            if stamp.mtime_ms() >= oldest || live.contains(uuid) {
                keep(AgentId::Claude, uuid, path, stamp);
            }
        }
    }
    for day in paths::codex_days(now) {
        for (name, path) in tail::list_dir(&roots.codex_day(day), MAX_DAY_ENTRIES) {
            let Some(uuid) = paths::rollout_uuid(&name) else { continue };
            let Some(stamp) = tail::stamp(&path) else { continue };
            if stamp.mtime_ms() >= oldest {
                keep(AgentId::Codex, uuid, path, stamp);
            }
        }
    }
    let mut found: Vec<(String, (AgentId, String, PathBuf, Stamp))> = found.into_iter().collect();
    found.sort_by(|a, b| b.1.3.mtime_ns.cmp(&a.1.3.mtime_ns).then_with(|| a.0.cmp(&b.0)));
    found.truncate(MAX_SESSIONS);

    let any_codex = found.iter().any(|(_, (agent, ..))| *agent == AgentId::Codex);
    let locks: Vec<String> = if any_codex {
        tail::list_dir(&roots.codex_locks(), MAX_LOCKS).into_iter().map(|(name, _)| name).collect()
    } else {
        Vec::new()
    };
    if any_codex {
        let path = roots.codex_index();
        match tail::stamp(&path) {
            Some(stamp) if index.as_ref().is_some_and(|(old, _)| *old == stamp) => {}
            Some(stamp) => {
                let titles = tail::read_window(&path, None, 0).map(|w| {
                    let mut joined = Vec::new();
                    for line in w.lines {
                        joined.extend_from_slice(&line.bytes);
                        joined.push(b'\n');
                    }
                    codex_files::index_titles(&joined)
                });
                index = titles.ok().map(|t| (stamp, t));
            }
            None => index = None,
        }
    }

    let mut next_cache = HashMap::new();
    let mut list = Vec::new();
    for (id, (agent, uuid, path, stamp)) in found {
        let status = statuses.get(&uuid);
        let live_status = status.filter(|s| s.live);
        let old = cache.remove(&id);
        let old_meta = old.as_ref().and_then(|c| c.meta.clone());
        let reader = match old {
            Some(c) if c.stamp == stamp => c.tail,
            _ => {
                let cwd = live_status.and_then(|s| s.cwd.clone()).map(PathBuf::from);
                match read_tail(agent, &path, cwd) {
                    Ok((_, reader)) => reader,
                    Err(e) => {
                        tracing::debug!("a session file couldn't be read: {}", e.kind());
                        continue;
                    }
                }
            }
        };
        let mtime = stamp.mtime_ms();
        let (ctx_open, held, cwd, source, title_hint, meta) = match agent {
            AgentId::Claude => {
                let argv =
                    scan.procs.values().find(|p| p.comm == Comm::Claude && p.names_claude_session(&uuid));
                let open = live_status.is_some() || argv.is_some();
                let held = live_status.is_some()
                    || scan.procs.values().any(|p| {
                        p.comm == Comm::Claude
                            && p.names_claude_session(&uuid)
                            && !p.forks_session()
                            && live_by_pid.get(&p.pid).is_none_or(|named| *named == uuid)
                    });
                let cwd =
                    live_status.and_then(|s| s.cwd.clone()).or_else(|| reader.line_cwd().map(str::to_owned));
                let exe =
                    live_status.and_then(|s| scan.procs.get(&s.pid)).or(argv).and_then(|p| p.exe.as_deref());
                let source = claude_source(status, exe, argv.is_some(), &roots);
                (open, held, cwd, source, live_status.and_then(|s| s.name.clone()), None)
            }
            AgentId::Codex => {
                let meta = codex_meta(&path, &stamp, &reader, old_meta);
                let cwd = meta.as_ref().and_then(|m| m.cwd.clone());
                let open = codex_open(&scan, &uuid, &locks, now, mtime, cwd.as_deref(), None);
                let source = meta.as_ref().map_or(SessionSource::Other, CodexMeta::source);
                let title = index.as_ref().and_then(|(_, t)| t.get(&uuid).cloned());
                (open, open, cwd, source, title, meta)
            }
        };
        let Some(cwd) = cwd.filter(|c| c.starts_with('/')) else {
            next_cache
                .insert(id, Cached { stamp, tail: reader, meta: meta.map(|m| (stamp.dev, stamp.ino, m)) });
            continue;
        };
        let (_, folder) = folder_of(&cwd, &folders);
        let blocked = if ctx_open || codex_app(agent, source) {
            Some(ContinueBlock::Open)
        } else if folder.is_none() {
            Some(ContinueBlock::Folder)
        } else if ready[agent as usize] == Some(false) {
            Some(ContinueBlock::Agent)
        } else {
            None
        };
        let ctx = Ctx {
            agent,
            uuid,
            path,
            open: ctx_open,
            held,
            live: live_status.map(|s| (s.status.clone(), s.waiting_for.clone(), s.updated_ms)),
            title_hint,
            folder_id: folder.map(|f| f.0.clone()),
            folder_label: folder.map_or_else(|| last_component(&cwd), |f| f.1.clone()),
            cwd: cut(&cwd, MAX_PATH).to_owned(),
            source,
            blocked,
        };
        let (session, _) = build(&id, &ctx, &reader, mtime, now);
        list.push(Listed { session, ctx });
        next_cache.insert(id, Cached { stamp, tail: reader, meta: meta.map(|m| (stamp.dev, stamp.ino, m)) });
    }
    ScanDone { list, cache: next_cache, index }
}

/// Whether some process has a Codex session: its id on a command line, a
/// write lock naming it, a write in the last 90 s (after `ours_until`, when
/// the last writer may have been us), or a Codex in the same folder that
/// started before the last write.
pub(super) fn codex_open(
    scan: &procs::Scan,
    uuid: &str,
    locks: &[String],
    now: u64,
    mtime: u64,
    cwd: Option<&str>,
    ours_until: Option<u64>,
) -> bool {
    let argv = scan.procs.values().any(|p| p.comm == Comm::Codex && p.mentions(uuid));
    let locked = locks.iter().any(|name| name.contains(uuid));
    let recent = now.saturating_sub(mtime) < RECENT_WRITE_MS
        && ours_until.is_none_or(|ours| mtime > ours + OWN_WRITE_SLACK_MS);
    let same_folder = ours_until.is_none()
        && cwd.is_some_and(|cwd| {
            scan.boot_ms.is_some_and(|boot| {
                scan.procs.values().any(|p| {
                    p.comm == Comm::Codex
                        && !p.is_codex_app_server()
                        && p.cwd.as_deref() == Some(Path::new(cwd))
                        && p.started_ms(boot) < mtime
                })
            })
        });
    argv || locked || recent || same_folder
}

/// A Codex rollout by UUID, in the day folders the scan looks at.
fn find_rollout(roots: &Roots, uuid: &str, now: u64) -> Option<PathBuf> {
    paths::codex_days(now).into_iter().find_map(|day| {
        tail::list_dir(&roots.codex_day(day), MAX_DAY_ENTRIES)
            .into_iter()
            .find(|(name, _)| paths::rollout_uuid(name) == Some(uuid))
            .map(|(_, path)| path)
    })
}

/// Which session `open_now` looks for.
pub(super) struct OpenQuery<'a> {
    pub(super) agent: AgentId,
    pub(super) uuid: &'a str,
    /// The session's file, when known.
    pub(super) path: Option<PathBuf>,
    pub(super) cwd: Option<&'a str>,
    /// Set for a thread of ours: a write before it was ours, and Codex's
    /// same-folder rule doesn't apply.
    pub(super) ours_until: Option<u64>,
}

/// Whether something other than this host has the session open now, from a
/// fresh process scan, and where.
pub(super) fn open_now(
    roots: &Roots,
    euid: u32,
    host_pid: u32,
    query: OpenQuery<'_>,
    now: u64,
) -> Option<SessionSource> {
    let OpenQuery { agent, uuid, path, cwd, ours_until } = query;
    let scan = procs::scan(&roots.proc_root, euid, host_pid);
    match agent {
        AgentId::Claude => {
            let statuses = procs::statuses(roots, &scan);
            let status = statuses.get(uuid);
            let live = status.filter(|s| s.live);
            let argv = scan.procs.values().find(|p| p.comm == Comm::Claude && p.names_claude_session(uuid));
            if live.is_none() && argv.is_none() {
                return None;
            }
            let exe = live.and_then(|s| scan.procs.get(&s.pid)).or(argv).and_then(|p| p.exe.as_deref());
            Some(claude_source(status, exe, argv.is_some(), roots))
        }
        AgentId::Codex => {
            let path = path.or_else(|| find_rollout(roots, uuid, now));
            let stamp = path.as_deref().and_then(tail::stamp);
            let locks: Vec<String> =
                tail::list_dir(&roots.codex_locks(), MAX_LOCKS).into_iter().map(|(name, _)| name).collect();
            let mtime = stamp.map_or(0, |s| s.mtime_ms());
            if !codex_open(&scan, uuid, &locks, now, mtime, cwd, ours_until) {
                return None;
            }
            let in_terminal = scan
                .procs
                .values()
                .any(|p| p.comm == Comm::Codex && !p.is_codex_app_server() && p.mentions(uuid));
            if in_terminal {
                return Some(SessionSource::Terminal);
            }
            let meta = path.and_then(|p| {
                let head = tail::read_head(&p, MAX_META_LINE).ok()?;
                let end = head.iter().position(|&b| b == b'\n')?;
                codex_files::parse_meta(&head[..end])
            });
            Some(meta.map_or(SessionSource::Other, |m| m.source()))
        }
    }
}
