// SPDX-License-Identifier: MPL-2.0
//! Claude's side: a cut copy of the transcript, and the check that Claude opens it.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc;

use super::{
    CHECK_REQUEST, CHECK_WAIT, CUT_DIR, Job, LaunchHint, MAX_LINE, MAX_PROJECT_FOLDERS, MAX_SWEPT,
    MAX_TRANSCRIPT, NativeMark, copy_failed, not_found,
};
use crate::api::{AgentId, ErrorCode, RpcError};
use crate::host::agents::{AgentProcess, OutLine};
use crate::host::claude::{self, CutFile};
use crate::host::sessions::{paths, tail};

/// The cut (or the session's id when the copy is the whole session),
/// ready for `--resume`. Blocking.
pub(super) fn cut_start(
    hint: &LaunchHint,
    cwd: &Path,
    claude_home: &Path,
    cut_dir: &Path,
) -> Result<claude::ForkStart, CutError> {
    let from = hint.from.clone();
    let Some(mark) = &hint.mark else {
        return Ok(claude::ForkStart { resume: from.clone(), from, cut: None });
    };
    let transcript = find_transcript(claude_home, cwd, &from).ok_or(CutError::NoTranscript)?;
    let cut = make_cut(&transcript, mark, cut_dir)?;
    // `--resume` takes the copy by its absolute path [docs: cli-reference].
    let resume =
        cut.path().to_str().filter(|_| cut.path().is_absolute()).map(str::to_owned).ok_or_else(|| {
            CutError::Io(io::Error::new(io::ErrorKind::InvalidInput, "not an absolute UTF-8 path"))
        })?;
    Ok(claude::ForkStart { from, resume, cut: Some(cut) })
}

/// Removes cut copies and check configs a host before this one left (§U6.2
/// step 4: "in any case … when the host starts"). Only names this module
/// makes, only regular files.
pub fn sweep(runtime_dir: &Path) {
    let dir = runtime_dir.join(CUT_DIR);
    if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return;
    }
    for (name, path) in tail::list_dir(&dir, MAX_SWEPT) {
        let ours = claude::is_cut_name(&name) || is_check_config_name(&name);
        if ours && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// ---- Claude: the cut ----

/// Why a cut wasn't made.
#[derive(Debug)]
pub enum CutError {
    /// The session's transcript isn't there.
    NoTranscript,
    /// No line has the mark as its own `uuid`.
    NoMark,
    /// Two lines do: which one is meant can't be told.
    Twice,
    /// The transcript is over [`MAX_TRANSCRIPT`].
    TooLarge,
    Io(io::Error),
}

impl From<io::Error> for CutError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl CutError {
    pub(super) fn rpc(&self) -> RpcError {
        match self {
            Self::NoTranscript | Self::NoMark => not_found(AgentId::Claude),
            Self::Twice => RpcError::new(ErrorCode::Unavailable, "Claude's session has that message twice."),
            Self::TooLarge => RpcError::new(ErrorCode::Unavailable, "Claude's session is too large to copy."),
            Self::Io(_) => RpcError::new(ErrorCode::Internal, "Couldn't copy Claude's session."),
        }
    }
}

/// A working directory as Claude names its project folder: every character
/// but an ASCII letter or digit becomes `-`, one per UTF-16 unit
/// [docs: sessions, "Where transcripts are stored"; spike S-3.1].
pub fn project_folder(cwd: &Path) -> String {
    cwd.to_string_lossy()
        .chars()
        .flat_map(|c| {
            let n = if c.is_ascii_alphanumeric() { 1 } else { c.len_utf16() };
            std::iter::repeat_n(if c.is_ascii_alphanumeric() { c } else { '-' }, n)
        })
        .collect()
}

/// The transcript of Claude's session `session` run in `cwd`:
/// `<claude home>/projects/<project folder>/<session>.jsonl`, else the same
/// name in another project folder (a long path's folder is named
/// differently). Folders and the file are taken only when they are not
/// links; the file is opened later without following one.
pub fn find_transcript(claude_home: &Path, cwd: &Path, session: &str) -> Option<PathBuf> {
    if !paths::is_uuid(session) {
        return None;
    }
    let projects = claude_home.join("projects");
    let name = format!("{session}.jsonl");
    let is_dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let is_file = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    if !is_dir(&projects) {
        return None;
    }
    let derived = projects.join(project_folder(cwd));
    if is_dir(&derived) && is_file(&derived.join(&name)) {
        return Some(derived.join(name));
    }
    tail::list_dir(&projects, MAX_PROJECT_FOLDERS)
        .into_iter()
        .map(|(_, folder)| folder)
        .filter(|folder| is_dir(folder))
        .map(|folder| folder.join(&name))
        .find(|path| is_file(path))
}

/// The top-level `uuid` of a JSON line, when it is `mark`. Lines that don't
/// hold the mark's bytes at all are not parsed.
pub(super) fn has_mark(line: &[u8], mark: &str) -> bool {
    #[derive(Deserialize)]
    struct Head {
        uuid: Option<Value>,
    }
    let needle = mark.as_bytes();
    // An object only: serde would also read a struct from an array.
    let object = line.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    if !object || !line.windows(needle.len()).any(|w| w == needle) {
        return false;
    }
    serde_json::from_slice::<Head>(line).ok().and_then(|h| h.uuid).is_some_and(|u| u.as_str() == Some(mark))
}

/// Copies every byte of `transcript` before the line whose own `uuid` is
/// `mark` into a new cut file in `dir` (§U6.2 step 2). Lines are copied
/// verbatim; nothing else of them is read. The mark must be on exactly one
/// line. Blocking: run it with `spawn_blocking`.
pub fn make_cut(transcript: &Path, mark: &NativeMark, dir: &Path) -> Result<CutFile, CutError> {
    let (file, meta) = tail::open_regular(transcript).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => CutError::NoTranscript,
        _ => CutError::Io(e),
    })?;
    if meta.len() > MAX_TRANSCRIPT {
        return Err(CutError::TooLarge);
    }
    crate::client::ensure_private_dir(dir).map_err(|e| CutError::Io(io::Error::other(e.to_string())))?;
    let (cut, out) = CutFile::create(dir)?;
    let mut out = io::BufWriter::with_capacity(256 << 10, out);
    let mut reader = BufReader::with_capacity(256 << 10, file.take(MAX_TRANSCRIPT + 1));
    let mark = mark.as_str();
    let mut found = false;
    let mut line: Vec<u8> = Vec::new();
    // A line past MAX_LINE is copied in pieces and never taken for the mark.
    let mut long = false;
    let mut total: u64 = 0;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let (take, ends) = match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (chunk.len(), false),
        };
        total += take as u64;
        if total > MAX_TRANSCRIPT {
            return Err(CutError::TooLarge);
        }
        if long {
            if !found {
                out.write_all(&chunk[..take])?;
            }
        } else {
            line.extend_from_slice(&chunk[..take]);
            if line.len() > MAX_LINE {
                if !found {
                    out.write_all(&line)?;
                }
                line.clear();
                long = true;
            }
        }
        reader.consume(take);
        if ends {
            if !long {
                take_line(&line, mark, &mut found, &mut out)?;
            }
            line.clear();
            long = false;
        }
    }
    if !long && !line.is_empty() {
        take_line(&line, mark, &mut found, &mut out)?;
    }
    if !found {
        return Err(CutError::NoMark);
    }
    out.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()?;
    Ok(cut)
}

fn take_line(line: &[u8], mark: &str, found: &mut bool, out: &mut impl Write) -> Result<(), CutError> {
    if has_mark(line, mark) {
        if *found {
            return Err(CutError::Twice);
        }
        *found = true;
    } else if !*found {
        out.write_all(line)?;
    }
    Ok(())
}

/// [`cut_start`] off the async threads.
pub(super) async fn claude_start(job: &Job) -> Result<claude::ForkStart, RpcError> {
    let (hint, cwd, home, dir) =
        (job.hint.clone(), job.cwd.clone(), job.claude_home.clone(), job.cut_dir.clone());
    tokio::task::spawn_blocking(move || cut_start(&hint, &cwd, &home, &dir))
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "Couldn't copy Claude's session."))?
        .map_err(|e| {
            if let CutError::Io(io) = &e {
                tracing::warn!("couldn't cut a transcript: {}", io.kind());
            }
            e.rpc()
        })
}

const CHECK_CONFIG_PREFIX: &str = "check-";

/// A name of the check's MCP config: `check-<16 hex>.json`.
pub(super) fn is_check_config_name(name: &str) -> bool {
    name.strip_prefix(CHECK_CONFIG_PREFIX).and_then(|n| n.strip_suffix(".json")).is_some_and(|hex| {
        hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// A file removed when dropped.
#[derive(Debug)]
pub(super) struct Removed(pub(super) PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// An empty MCP config for the check, 0600 (Claude starts no MCP server).
pub(super) fn check_config(dir: &Path) -> io::Result<Removed> {
    use std::os::unix::fs::OpenOptionsExt;
    crate::client::ensure_private_dir(dir).map_err(|e| io::Error::other(e.to_string()))?;
    let name: u64 = rand::random();
    let path = dir.join(format!("{CHECK_CONFIG_PREFIX}{name:016x}.json"));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    let removed = Removed(path);
    file.write_all(br#"{"mcpServers":{}}"#)?;
    Ok(removed)
}

/// Asks Claude to open the copy (reconcile §5): opened = `initialize`
/// answered and the process alive; failed = a `result` (Claude's
/// `error_during_execution`) or an exit first. The cut is removed after.
pub(super) async fn claude_check(bin: &Path, job: &Job) -> Result<(), RpcError> {
    let start = claude_start(job).await?;
    let config = check_config(&job.cut_dir)
        .map_err(|_| RpcError::new(ErrorCode::Internal, "Couldn't copy Claude's session."))?;
    let args = claude::check_args(&config.0, &start.resume);
    let (mut process, mut lines) = AgentProcess::spawn(bin, &args, &job.cwd, &job.env).map_err(|e| {
        tracing::warn!("couldn't start Claude to check a copy: {}", e.kind());
        copy_failed(AgentId::Claude)
    })?;
    let answered = process.write_line(&claude::initialize_line(CHECK_REQUEST)).await
        && tokio::time::timeout(CHECK_WAIT, check_verdict(&mut lines)).await.unwrap_or(false);
    let alive = answered && process.child.try_wait().is_ok_and(|status| status.is_none());
    // No message was written: closing stdin ends it [spike S-3.7].
    let _ = process.finish().await;
    drop(start);
    if alive { Ok(()) } else { Err(copy_failed(AgentId::Claude)) }
}

async fn check_verdict(lines: &mut mpsc::Receiver<OutLine>) -> bool {
    while let Some(line) = lines.recv().await {
        let OutLine::Line(bytes) = line else { return false };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if let Some(verdict) = claude::check_answer(&value, CHECK_REQUEST) {
            return verdict;
        }
    }
    false
}
