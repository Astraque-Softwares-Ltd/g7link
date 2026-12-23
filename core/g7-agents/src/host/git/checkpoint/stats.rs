// SPDX-License-Identifier: MPL-2.0
//! Reading restore points back: what they record, and what changed between two.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::time::Instant;

use super::repo::{git_dir, literal};
use super::{DIFF_LIMIT, LIST_LIMIT, MAX_META_OUT, MESSAGE, STATS_BUDGET, TurnStats};
use crate::api::{FileStatus, MAX_TURN_FILES, TurnFile};
use crate::host::git::run::{Call, GitError};
use crate::host::git::{Place, folder_path, oid_ok, rev_ok, unhex};

// ---- Reading restore points back ----

/// What a restore point's commit records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Meta {
    pub oid: String,
    /// The whole tree.
    pub tree: String,
    pub top: Vec<u8>,
    pub prefix: Vec<u8>,
    pub head: String,
    /// Left out, from the top level.
    pub skipped: Vec<Vec<u8>>,
}

/// The restore points named by `revs` (refs of G7's or object ids), in
/// order; `None` for one that is gone.
pub(crate) async fn metas(
    place: &Place,
    revs: &[&str],
    deadline: Instant,
) -> Result<Vec<Option<Meta>>, GitError> {
    if revs.iter().any(|rev| !rev_ok(rev)) {
        return Err(GitError::Gone);
    }
    if place.repo.join("HEAD").symlink_metadata().is_err() {
        return Ok(vec![None; revs.len()]);
    }
    let input: Vec<u8> = revs.iter().flat_map(|rev| format!("{rev}\n").into_bytes()).collect();
    let call = Call::new(&place.repo, LIST_LIMIT)
        .arg(git_dir(place))
        .args(["cat-file", "--batch"])
        .input(input)
        .cap(MAX_META_OUT);
    let out = place.git.run(call, deadline).await?.check()?;
    let mut rest = &out.stdout[..];
    let mut found = Vec::with_capacity(revs.len());
    for _ in revs {
        let end =
            rest.iter().position(|&b| b == b'\n').ok_or_else(|| GitError::Failed("short batch".into()))?;
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        let fields: Vec<&str> = header.split(' ').collect();
        let [oid, kind, size] = fields.as_slice() else {
            found.push(None);
            continue;
        };
        let size: usize = size.parse().map_err(|_| GitError::Failed("odd batch size".into()))?;
        if rest.len() < size + 1 {
            return Err(GitError::Failed("short batch".into()));
        }
        let body = &rest[..size];
        rest = &rest[size + 1..];
        found.push(if *kind == "commit" && oid_ok(oid) { parse_meta(oid, body) } else { None });
    }
    Ok(found)
}

pub(super) fn parse_meta(oid: &str, body: &[u8]) -> Option<Meta> {
    let text = String::from_utf8_lossy(body);
    let (headers, message) = text.split_once("\n\n")?;
    let tree = headers.lines().find_map(|l| l.strip_prefix("tree "))?.to_owned();
    if !oid_ok(&tree) || !message.starts_with(MESSAGE) {
        return None;
    }
    let (mut top, mut prefix, mut head, mut skipped) = (None, None, None, Vec::new());
    for line in message.lines() {
        if let Some(v) = line.strip_prefix("g7-top ") {
            top = unhex(v);
        } else if let Some(v) = line.strip_prefix("g7-prefix ") {
            prefix = unhex(v);
        } else if let Some(v) = line.strip_prefix("g7-head ") {
            head = Some(v.to_owned());
        } else if let Some(v) = line.strip_prefix("g7-skip ") {
            skipped.push(unhex(v)?);
        }
    }
    Some(Meta { oid: oid.to_owned(), tree, top: top?, prefix: prefix?, head: head?, skipped })
}

/// One file pair of `diff-tree --raw -z`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawPair {
    pub old_mode: String,
    pub new_mode: String,
    pub old_oid: String,
    pub new_oid: String,
    /// `A`, `D`, `M`, `T`, `R`, `C`, …
    pub status: u8,
    /// From the top level; the new path of a rename.
    pub path: Vec<u8>,
    pub from: Option<Vec<u8>>,
}

/// One `--numstat -z` record; `None` counts: a binary file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NumPair {
    pub adds: Option<u32>,
    pub dels: Option<u32>,
    pub path: Vec<u8>,
}

/// Parses `diff-tree --raw [--numstat] -z`. Stops at anything malformed and
/// says so with `true`.
pub(crate) fn parse_pairs(bytes: &[u8]) -> (Vec<RawPair>, Vec<NumPair>, bool) {
    let mut parts = bytes.split(|&b| b == 0).peekable();
    let (mut raw, mut num) = (Vec::new(), Vec::new());
    while let Some(part) = parts.next() {
        if part.is_empty() && parts.peek().is_none() {
            break;
        }
        if let Some(head) = part.strip_prefix(b":") {
            let head = String::from_utf8_lossy(head);
            let fields: Vec<&str> = head.split(' ').collect();
            let [old_mode, new_mode, old_oid, new_oid, status] = fields.as_slice() else {
                return (raw, num, true);
            };
            let Some(&code) = status.as_bytes().first() else { return (raw, num, true) };
            let Some(first) = parts.next().filter(|p| !p.is_empty()) else { return (raw, num, true) };
            let (path, from) = if matches!(code, b'R' | b'C') {
                let Some(second) = parts.next().filter(|p| !p.is_empty()) else { return (raw, num, true) };
                (second.to_vec(), Some(first.to_vec()))
            } else {
                (first.to_vec(), None)
            };
            raw.push(RawPair {
                old_mode: (*old_mode).to_owned(),
                new_mode: (*new_mode).to_owned(),
                old_oid: (*old_oid).to_owned(),
                new_oid: (*new_oid).to_owned(),
                status: code,
                path,
                from,
            });
        } else {
            let mut fields = part.splitn(3, |&b| b == b'\t');
            let (Some(adds), Some(dels), Some(path)) = (fields.next(), fields.next(), fields.next()) else {
                return (raw, num, true);
            };
            let count = |f: &[u8]| std::str::from_utf8(f).ok().and_then(|s| s.parse::<u32>().ok());
            let path = if path.is_empty() {
                // A rename: the old path, then the new one.
                let (Some(_), Some(new)) = (parts.next(), parts.next()) else { return (raw, num, true) };
                new.to_vec()
            } else {
                path.to_vec()
            };
            num.push(NumPair { adds: count(adds), dels: count(dels), path });
        }
    }
    (raw, num, false)
}

pub(crate) fn status_of(code: u8) -> FileStatus {
    match code {
        b'A' | b'C' => FileStatus::Added,
        b'D' => FileStatus::Deleted,
        b'T' => FileStatus::Type,
        b'R' => FileStatus::Renamed,
        _ => FileStatus::Modified,
    }
}

/// What changed in the folder from `pre` to `post` (refs of G7's or object
/// ids). A turn's restore points were taken in one folder; two that weren't
/// are [`GitError::Moved`]; one that is gone is [`GitError::Gone`].
pub async fn turn_stats(place: &Place, pre: &str, post: &str) -> Result<TurnStats, GitError> {
    let deadline = Instant::now() + STATS_BUDGET;
    let (a, b) = pair(place, pre, post, deadline).await?;
    let call = Call::new(&place.repo, DIFF_LIMIT)
        .arg(git_dir(place))
        .args([
            "diff-tree",
            "-r",
            "-M",
            "--raw",
            "--numstat",
            "-z",
            "--no-textconv",
            "--no-ext-diff",
            &a.oid,
            &b.oid,
            "--",
        ])
        .args(spec_of(&a.prefix));
    let out = place.git.run(call, deadline).await?;
    if !out.ok() && !out.over {
        return Err(GitError::Failed(out.why()));
    }
    let (raw, num, cut) = parse_pairs(&out.stdout);
    let unrecorded: HashSet<&[u8]> = a.skipped.iter().chain(&b.skipped).map(Vec::as_slice).collect();
    Ok(stats(&raw, &num, &unrecorded, &a.prefix, cut || out.over))
}

/// Two restore points of one folder.
pub(crate) async fn pair(
    place: &Place,
    from: &str,
    to: &str,
    deadline: Instant,
) -> Result<(Meta, Meta), GitError> {
    let mut found = metas(place, &[from, to], deadline).await?.into_iter();
    let (Some(Some(a)), Some(Some(b))) = (found.next(), found.next()) else { return Err(GitError::Gone) };
    if a.top != b.top || a.prefix != b.prefix {
        return Err(GitError::Moved);
    }
    Ok((a, b))
}

/// One path (from the top level) as a pathspec.
pub(crate) fn path_spec(raw: &[u8]) -> OsString {
    literal(b":(literal)", raw)
}

pub(crate) fn spec_of(prefix: &[u8]) -> Vec<OsString> {
    match prefix.strip_suffix(b"/") {
        Some(folder) => vec![literal(b":(literal)", folder)],
        None => Vec::new(),
    }
}

pub(super) fn stats(
    raw: &[RawPair],
    num: &[NumPair],
    unrecorded: &HashSet<&[u8]>,
    prefix: &[u8],
    cut: bool,
) -> TurnStats {
    let counts: HashMap<&[u8], &NumPair> = num.iter().map(|n| (n.path.as_slice(), n)).collect();
    let mut stats = TurnStats { more: cut, ..TurnStats::default() };
    let mut listed = Vec::new();
    for pair in raw {
        let left_out = |p: &Option<Vec<u8>>| p.as_deref().is_some_and(|p| unrecorded.contains(p));
        if unrecorded.contains(pair.path.as_slice()) || left_out(&pair.from) {
            continue;
        }
        let n = counts.get(pair.path.as_slice());
        let (adds, dels) = n.map_or((0, 0), |n| (n.adds.unwrap_or(0), n.dels.unwrap_or(0)));
        stats.files = stats.files.saturating_add(1);
        stats.adds = stats.adds.saturating_add(adds);
        stats.dels = stats.dels.saturating_add(dels);
        let path = folder_path(&pair.path, prefix);
        let from = pair.from.as_ref().map(|f| folder_path(f, prefix));
        match (path, from) {
            (Some(path), None) | (Some(path), Some(Some(_))) => listed.push(TurnFile {
                path,
                status: status_of(pair.status),
                from: pair.from.as_ref().and_then(|f| folder_path(f, prefix)),
                adds,
                dels,
                binary: n.is_some_and(|n| n.adds.is_none()),
            }),
            _ => stats.more = true,
        }
    }
    let mut left: Vec<String> = unrecorded.iter().filter_map(|p| folder_path(p, prefix)).collect();
    left.sort();
    left.dedup();
    stats.skipped = u32::try_from(left.len()).unwrap_or(u32::MAX);
    let room = MAX_TURN_FILES.saturating_sub(left.len());
    if listed.len() > room {
        listed.truncate(room);
        stats.more = true;
    }
    stats.rows = listed;
    stats.rows.extend(left.into_iter().take(MAX_TURN_FILES).map(|path| TurnFile {
        path,
        status: FileStatus::Unrecorded,
        from: None,
        adds: 0,
        dels: 0,
        binary: false,
    }));
    stats
}
