// SPDX-License-Identifier: MPL-2.0
//! Reading a found session whole: its files in order, and the items kept.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::{FIRST_PROMPT_SCAN, MAX_BASES, MAX_KEPT_ITEMS, MAX_LINE, MAX_LINES};
use crate::api::*;
use crate::host::db::{FoundFile, FoundRow};
use crate::host::sessions::claude_files::ClaudeTail;
use crate::host::sessions::codex_files::{self, CodexTail};
use crate::host::sessions::paths;
use crate::host::sessions::tail;
use crate::host::sessions::zst::{self, ZstReader};
use crate::host::sessions::{FoundStore, MAX_META_LINE};

// ---- Reading files ----

/// A session file from its start, decompressed when it is `.zst`. Opened
/// without following a link, and only when it is a regular file.
pub fn open(path: &Path, packed: bool) -> io::Result<Box<dyn Read + Send>> {
    let (file, _) = tail::open_regular(path)?;
    if packed {
        Ok(Box::new(ZstReader::new(BufReader::new(file), zst::MAX_DECODED)?))
    } else {
        Ok(Box::new(file))
    }
}

/// Whole lines from a reader: where each starts and its bytes without the
/// `\n`. A line past `max` bytes is skipped, a blank one too; a last line
/// without its `\n` (still being written, or cut at `end`) is not given.
pub struct LineReader<R: Read> {
    src: BufReader<R>,
    pos: u64,
    pub(super) end: Option<u64>,
    max: u64,
}

impl<R: Read> std::fmt::Debug for LineReader<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineReader").field("pos", &self.pos).field("end", &self.end).finish_non_exhaustive()
    }
}

impl<R: Read> LineReader<R> {
    /// Lines of `src`, up to byte `end` when given.
    pub fn new(src: R, end: Option<u64>, max: u64) -> Self {
        Self { src: BufReader::with_capacity(65_536, src), pos: 0, end, max }
    }

    /// Bytes consumed so far.
    pub fn pos(&self) -> u64 {
        self.pos
    }

    /// Skips to just past the next `\n`: for a reader that starts mid-line.
    fn skip_partial(&mut self) -> io::Result<()> {
        loop {
            let avail = self.src.fill_buf()?;
            if avail.is_empty() {
                return Ok(());
            }
            match avail.iter().position(|&b| b == b'\n') {
                Some(nl) => {
                    self.src.consume(nl + 1);
                    self.pos += nl as u64 + 1;
                    return Ok(());
                }
                None => {
                    let n = avail.len();
                    self.src.consume(n);
                    self.pos += n as u64;
                }
            }
        }
    }

    /// The next line into `out`; its offset, or `None` at the end.
    pub fn next_line(&mut self, out: &mut Vec<u8>) -> io::Result<Option<u64>> {
        out.clear();
        let mut start = self.pos;
        let mut skipping = false;
        loop {
            let room = self.end.map_or(u64::MAX, |end| end.saturating_sub(self.pos));
            if room == 0 {
                return Ok(None);
            }
            let avail = self.src.fill_buf()?;
            if avail.is_empty() {
                return Ok(None);
            }
            let chunk = &avail[..avail.len().min(usize::try_from(room).unwrap_or(usize::MAX))];
            match chunk.iter().position(|&b| b == b'\n') {
                Some(nl) => {
                    if !skipping {
                        out.extend_from_slice(&chunk[..nl]);
                    }
                    self.src.consume(nl + 1);
                    self.pos += nl as u64 + 1;
                    if skipping || out.len() as u64 > self.max || out.iter().all(u8::is_ascii_whitespace) {
                        skipping = false;
                        out.clear();
                        start = self.pos;
                        continue;
                    }
                    return Ok(Some(start));
                }
                None => {
                    let n = chunk.len();
                    if !skipping {
                        out.extend_from_slice(chunk);
                        if out.len() as u64 > self.max {
                            skipping = true;
                            out.clear();
                        }
                    }
                    self.src.consume(n);
                    self.pos += n as u64;
                }
            }
        }
    }
}

/// One file in a session's reading order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub path: PathBuf,
    pub packed: bool,
    /// Read up to this many bytes (decompressed): where the next piece's
    /// history ends. `None`: to the end.
    pub end: Option<u64>,
    pub mtime_ms: u64,
}

impl Piece {
    fn of(file: &FoundFile, end: Option<u64>) -> Self {
        Self { path: PathBuf::from(&file.path), packed: file.packed, end, mtime_ms: file.mtime_ms }
    }

    /// Its lines from `start` on, plain files only; a `.zst` file always
    /// reads from its start.
    fn lines(&self, start: u64) -> io::Result<LineReader<Box<dyn Read + Send>>> {
        if self.packed || start == 0 {
            return Ok(LineReader::new(open(&self.path, self.packed)?, self.end, MAX_LINE));
        }
        // One byte early, so a start right after a `\n` keeps its line.
        let (mut file, _) = tail::open_regular(&self.path)?;
        file.seek(SeekFrom::Start(start - 1))?;
        let mut lines = LineReader::new(Box::new(file) as Box<dyn Read + Send>, self.end, MAX_LINE);
        lines.pos = start - 1;
        lines.skip_partial()?;
        Ok(lines)
    }

    /// Where reading starts: a plain file longer than the limit is read from
    /// its last [`zst::MAX_DECODED`] bytes, at the next line.
    fn start(&self) -> u64 {
        if self.packed {
            return 0;
        }
        let size = tail::stamp(&self.path).map_or(0, |s| s.size);
        self.end.unwrap_or(size).min(size).saturating_sub(zst::MAX_DECODED)
    }
}

/// The id other rollouts' `history_base` names a file by.
fn segment_of(path: &str) -> Option<&str> {
    let name = Path::new(path).file_name()?.to_str()?;
    paths::rollout_name(name).map(|n| n.part.unwrap_or(n.thread))
}

/// Rollout files the scan found, by the id their history links use; the
/// whole list is read from the store only when a link leaves the session.
pub struct Segments {
    pub(super) store: Arc<dyn FoundStore>,
    all: Option<HashMap<String, FoundFile>>,
}

impl std::fmt::Debug for Segments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Segments").field("loaded", &self.all.as_ref().map(HashMap::len)).finish()
    }
}

impl Segments {
    pub fn new(store: Arc<dyn FoundStore>) -> Self {
        Self { store, all: None }
    }

    pub(super) fn find(&mut self, row: &FoundRow, segment: &str) -> io::Result<Option<FoundFile>> {
        if let Some(file) = row.files.iter().find(|f| segment_of(&f.path) == Some(segment)) {
            return Ok(Some(file.clone()));
        }
        if self.all.is_none() {
            let mut all = HashMap::new();
            for (_, file) in self.store.found_files()? {
                if let Some(segment) = segment_of(&file.path) {
                    all.insert(segment.to_owned(), file);
                }
            }
            self.all = Some(all);
        }
        Ok(self.all.as_ref().and_then(|all| all.get(segment).cloned()))
    }
}

/// A rollout's first line, as the history links need it.
fn first_meta(path: &Path, packed: bool) -> io::Result<Option<codex_files::CodexMeta>> {
    let mut lines = LineReader::new(open(path, packed)?, None, MAX_META_LINE);
    let mut buf = Vec::new();
    match lines.next_line(&mut buf)? {
        Some(0) => Ok(codex_files::parse_meta(&buf)),
        _ => Ok(None),
    }
}

/// The files a session's conversation is in, oldest first, and whether its
/// history starts in a file that isn't here any more.
pub fn pieces(row: &FoundRow, segments: &mut Segments) -> io::Result<(Vec<Piece>, bool)> {
    let gone = || io::Error::new(io::ErrorKind::NotFound, "the session's files are gone");
    if row.agent == AgentId::Claude {
        let file = row.files.first().ok_or_else(gone)?;
        return Ok((vec![Piece::of(file, None)], false));
    }
    let newest = row
        .files
        .iter()
        .filter(|f| {
            Path::new(&f.path)
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(paths::rollout_name)
                .is_some_and(|n| n.thread == row.native_id)
        })
        .max_by(|a, b| (&a.stamp, &a.path).cmp(&(&b.stamp, &b.path)))
        .ok_or_else(gone)?;
    let mut chain = vec![Piece::of(newest, None)];
    let mut seen: HashSet<String> = HashSet::from([newest.path.clone()]);
    let mut missing = false;
    while let Some(current) = chain.last() {
        let meta = first_meta(&current.path, current.packed)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a rollout without session_meta"))?;
        if chain.len() == 1 && meta.id.as_deref() != Some(row.native_id.as_str()) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a rollout of another thread"));
        }
        let Some(base) = meta.history_base else { break };
        if chain.len() > MAX_BASES {
            missing = true;
            break;
        }
        match segments.find(row, &base.segment)? {
            Some(file) if seen.insert(file.path.clone()) => chain.push(Piece::of(&file, Some(base.end_byte))),
            _ => {
                missing = true;
                break;
            }
        }
    }
    chain.reverse();
    Ok((chain, missing))
}

/// What a read keeps.
#[derive(Debug, Clone, Copy)]
pub struct Keep {
    /// The newest messages (user and assistant items).
    pub messages: usize,
    /// Items in all, tool steps included.
    pub items: usize,
    /// Keep the first prompt when it falls out.
    pub first_user: bool,
}

impl Keep {
    pub fn import() -> Self {
        Self { messages: IMPORT_KEPT_MESSAGES, items: MAX_KEPT_ITEMS, first_user: true }
    }

    pub fn preview(limit: usize) -> Self {
        Self { messages: usize::MAX, items: limit.max(1), first_user: false }
    }
}

fn is_message(item: &Item) -> bool {
    matches!(item.kind, ItemKind::User | ItemKind::Assistant)
}

/// The newest items while a session streams past.
#[derive(Debug, Default)]
struct Kept {
    items: BTreeMap<u64, Item>,
    messages: usize,
    /// Items below this `seq` fell out; a late change to one is dropped.
    floor: u64,
    left_out: usize,
    first_user: Option<Item>,
}

impl Kept {
    fn add(&mut self, item: Item, keep: Keep) {
        if item.seq < self.floor {
            return;
        }
        if keep.first_user && self.first_user.is_none() && item.kind == ItemKind::User {
            self.first_user = Some(item.clone());
        }
        let message = is_message(&item);
        if self.items.insert(item.seq, item).is_none() && message {
            self.messages += 1;
        }
        while self.messages > keep.messages || self.items.len() > keep.items {
            let Some((seq, old)) = self.items.pop_first() else { break };
            self.floor = seq + 1;
            if is_message(&old) {
                self.messages -= 1;
                if self.first_user.as_ref().is_none_or(|f| f.seq != seq) {
                    self.left_out += 1;
                }
            }
        }
    }

    /// The items oldest first; the first prompt when it fell out of them.
    fn finish(mut self) -> (Vec<Item>, Option<Item>, usize) {
        if self.floor > 0 {
            // Tool steps before the oldest message kept belong to messages left out.
            while self.items.first_key_value().is_some_and(|(_, i)| !is_message(i)) {
                self.items.pop_first();
            }
        }
        let first_user = self.first_user.filter(|f| f.seq < self.floor);
        (self.items.into_values().collect(), first_user, self.left_out)
    }
}

/// How many messages a read left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    Count(usize),
    /// Lines were skipped unread: how many messages they held isn't known.
    Uncounted,
}

/// A session read.
#[derive(Debug, Clone)]
pub struct Reading {
    /// Oldest first, with the `seq`s the read gave them.
    pub items: Vec<Item>,
    /// The first prompt, when it isn't among `items`.
    pub first_user: Option<Item>,
    pub left_out: LeftOut,
    /// Its history starts in a file that isn't here.
    pub history_gone: bool,
}

/// One mapper for the whole read.
enum Mapper {
    Claude(ClaudeTail),
    Codex(CodexTail),
}

impl Mapper {
    fn new(agent: AgentId, cwd: Option<&str>) -> Self {
        let cwd = cwd.map(PathBuf::from);
        match agent {
            AgentId::Claude => Self::Claude(ClaudeTail::new(cwd)),
            AgentId::Codex => Self::Codex(CodexTail::new(cwd)),
        }
    }

    fn feed(&mut self, v: &Value, offset: u64, mtime_ms: u64) -> Vec<Item> {
        match self {
            Self::Claude(t) => t.feed_value(v, offset, mtime_ms),
            Self::Codex(t) => t.feed_value(v, offset, mtime_ms),
        }
    }
}

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "stopped")
}

/// Reads a found session whole (within the limits) and keeps what `keep` says.
pub fn read_session(
    row: &FoundRow,
    segments: &mut Segments,
    keep: Keep,
    stop: &AtomicBool,
) -> io::Result<Reading> {
    let (pieces, history_gone) = pieces(row, segments)?;
    let starts: Vec<u64> = pieces.iter().map(Piece::start).collect();
    // First pass: count the lines (this also finds a damaged file before
    // anything is kept).
    let mut total = 0u64;
    let mut buf = Vec::new();
    for (piece, start) in pieces.iter().zip(&starts) {
        let mut lines = piece.lines(*start)?;
        while lines.next_line(&mut buf)?.is_some() {
            total += 1;
            if total.is_multiple_of(4096) && stop.load(Ordering::SeqCst) {
                return Err(stopped());
            }
        }
    }
    let skip = total.saturating_sub(MAX_LINES);
    let cut_front = skip > 0 || starts.iter().any(|s| *s > 0);
    let mut mapper = Mapper::new(row.agent, row.cwd.as_deref());
    let mut kept = Kept::default();
    let mut line_no = 0u64;
    let mut base = 0u64;
    let mut last_ordinal: Option<u64> = None;
    for (piece, start) in pieces.iter().zip(&starts) {
        let mut lines = piece.lines(*start)?;
        while let Some(offset) = lines.next_line(&mut buf)? {
            line_no += 1;
            if line_no.is_multiple_of(4096) && stop.load(Ordering::SeqCst) {
                return Err(stopped());
            }
            if line_no <= skip {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&buf) else { continue };
            if let Some(ordinal) = codex_files::ordinal_of(&v) {
                if last_ordinal.is_some_and(|last| ordinal <= last) {
                    continue;
                }
                last_ordinal = Some(ordinal);
            }
            for item in mapper.feed(&v, base + offset, piece.mtime_ms) {
                kept.add(item, keep);
            }
        }
        base += lines.pos() + 1;
    }
    let (items, mut first_user, left) = kept.finish();
    if cut_front && keep.first_user {
        first_user = first_prompt(row, &pieces)?.filter(|f| items.first().is_none_or(|i| f.seq < i.seq));
    }
    Ok(Reading {
        items,
        first_user,
        left_out: if cut_front { LeftOut::Uncounted } else { LeftOut::Count(left) },
        history_gone,
    })
}

/// The first prompt, from the start of the oldest piece.
fn first_prompt(row: &FoundRow, pieces: &[Piece]) -> io::Result<Option<Item>> {
    let Some(first) = pieces.first() else { return Ok(None) };
    let piece = Piece { end: Some(first.end.unwrap_or(u64::MAX).min(FIRST_PROMPT_SCAN)), ..first.clone() };
    let mut lines = piece.lines(0)?;
    let mut mapper = Mapper::new(row.agent, row.cwd.as_deref());
    let mut buf = Vec::new();
    while let Some(offset) = lines.next_line(&mut buf)? {
        let Ok(v) = serde_json::from_slice::<Value>(&buf) else { continue };
        if let Some(item) =
            mapper.feed(&v, offset, piece.mtime_ms).into_iter().find(|i| i.kind == ItemKind::User)
        {
            return Ok(Some(item));
        }
    }
    Ok(None)
}
