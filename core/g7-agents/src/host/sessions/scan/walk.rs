// SPDX-License-Identifier: MPL-2.0
//! The walk through both agents' folders, and the heads of the files found.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{HEAD_BYTES, MAX_DATE_ENTRIES, MAX_DAY_ENTRIES, MAX_PROJECT_ENTRIES, MAX_PROJECT_FOLDERS};
use crate::api::*;
use crate::host::db::FoundFile;
use crate::host::sessions::MAX_META_LINE;
use crate::host::sessions::codex_files;
use crate::host::sessions::import::{self, LineReader};
use crate::host::sessions::paths::{self, RolloutName, Roots};
use crate::host::sessions::tail::{self, Stamp};

/// A file a scan may take.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    pub(super) agent: AgentId,
    /// The session's (thread's) UUID.
    pub(super) uuid: String,
    /// The `<ts>` of a rollout's name; empty for a transcript.
    pub(super) stamp: String,
    pub(super) path: PathBuf,
    pub(super) meta: Stamp,
    pub(super) packed: bool,
}

impl Candidate {
    pub(super) fn file(&self) -> FoundFile {
        FoundFile {
            path: self.path.to_string_lossy().into_owned(),
            dev: self.meta.dev,
            ino: self.meta.ino,
            bytes: self.meta.size,
            mtime_ms: self.meta.mtime_ms(),
            stamp: self.stamp.clone(),
            packed: self.packed,
        }
    }
}

pub(super) fn same(file: &FoundFile, c: &Candidate) -> bool {
    let f = c.file();
    file.path == f.path
        && file.dev == f.dev
        && file.ino == f.ino
        && file.bytes == f.bytes
        && file.mtime_ms == f.mtime_ms
}

/// Lists a folder; also whether it held more than `max` entries.
fn list(dir: &Path, max: usize) -> (Vec<(String, PathBuf)>, bool) {
    let entries = tail::list_dir(dir, max + 1);
    let more = entries.len() > max;
    (entries.into_iter().take(max).collect(), more)
}

fn is_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Everything the walk found, by agent.
#[derive(Debug, Default)]
pub(super) struct Walk {
    pub(super) files: Vec<Candidate>,
    pub(super) partial: bool,
    pub(super) ignored: u32,
}

impl Walk {
    fn rollout(&mut self, name: &str, path: PathBuf) -> bool {
        let Some(RolloutName { stamp, thread, packed, .. }) = paths::rollout_name(name) else { return false };
        // A link or anything but a regular file is never opened.
        let Some(meta) = tail::stamp(&path) else { return true };
        self.files.push(Candidate {
            agent: AgentId::Codex,
            uuid: thread.to_owned(),
            stamp: stamp.to_owned(),
            path,
            meta,
            packed,
        });
        true
    }

    pub(super) fn claude(&mut self, roots: &Roots) {
        let (folders, more) = list(&roots.claude_projects(), MAX_PROJECT_FOLDERS);
        self.partial |= more;
        for (_, folder) in folders {
            if !is_dir(&folder) {
                continue;
            }
            let (entries, more) = list(&folder, MAX_PROJECT_ENTRIES);
            self.partial |= more;
            for (name, path) in entries {
                let Some(uuid) = paths::transcript_uuid(&name) else { continue };
                let Some(meta) = tail::stamp(&path) else { continue };
                self.files.push(Candidate {
                    agent: AgentId::Claude,
                    uuid: uuid.to_owned(),
                    stamp: String::new(),
                    path,
                    meta,
                    packed: false,
                });
            }
        }
    }

    /// `YYYY/MM/DD/rollout-…` under `root`; names that are not dates or
    /// rollouts are counted in `ignored` when `count` is set.
    pub(super) fn days(&mut self, root: &Path, count: bool) {
        let (years, more) = list(root, MAX_DATE_ENTRIES);
        self.partial |= more;
        for (year, year_path) in years {
            if !paths::is_date_folder(&year, 0) || !is_dir(&year_path) {
                self.ignored += u32::from(count);
                continue;
            }
            self.months(&year_path, count);
        }
    }

    fn months(&mut self, year: &Path, count: bool) {
        let (months, more) = list(year, MAX_DATE_ENTRIES);
        self.partial |= more;
        for (month, month_path) in months {
            if !paths::is_date_folder(&month, 1) || !is_dir(&month_path) {
                self.ignored += u32::from(count);
                continue;
            }
            let (days, more) = list(&month_path, MAX_DATE_ENTRIES);
            self.partial |= more;
            for (day, day_path) in days {
                if !paths::is_date_folder(&day, 2) || !is_dir(&day_path) {
                    self.ignored += u32::from(count);
                    continue;
                }
                let (entries, more) = list(&day_path, MAX_DAY_ENTRIES);
                self.partial |= more;
                for (name, path) in entries {
                    if !self.rollout(&name, path) {
                        self.ignored += u32::from(count);
                    }
                }
            }
        }
    }

    /// `archived_sessions`: rollouts directly in it, or under `YYYY/MM/DD`
    /// (its layout couldn't be seen; reconcile §7).
    pub(super) fn archived(&mut self, root: &Path) {
        let (entries, more) = list(root, MAX_DAY_ENTRIES);
        self.partial |= more;
        for (name, path) in entries {
            if self.rollout(&name, path.clone()) {
                continue;
            }
            if paths::is_date_folder(&name, 0) && is_dir(&path) {
                self.months(&path, true);
            } else {
                self.ignored += 1;
            }
        }
    }
}

/// Codex's thread names, as live following reads them.
pub(super) fn codex_titles(roots: &Roots) -> HashMap<String, String> {
    tail::read_window(&roots.codex_index(), None, 0)
        .map(|w| {
            let mut joined = Vec::new();
            for line in w.lines {
                joined.extend_from_slice(&line.bytes);
                joined.push(b'\n');
            }
            codex_files::index_titles(&joined)
        })
        .unwrap_or_default()
}

/// The first line of a file and the lines after it up to [`HEAD_BYTES`],
/// decompressed; also how many bytes that took.
pub(crate) fn head_lines(path: &Path, packed: bool) -> io::Result<(Vec<(u64, Value)>, u64)> {
    let mut lines = LineReader::new(import::open(path, packed)?, None, MAX_META_LINE);
    let mut out = Vec::new();
    let mut buf = Vec::new();
    while let Some(offset) = lines.next_line(&mut buf)? {
        if let Ok(v) = serde_json::from_slice::<Value>(&buf) {
            out.push((offset, v));
        } else if offset == 0 {
            out.push((0, Value::Null));
        }
        if lines.pos() >= HEAD_BYTES {
            break;
        }
    }
    Ok((out, lines.pos()))
}
