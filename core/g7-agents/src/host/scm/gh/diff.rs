// SPDX-License-Identifier: MPL-2.0
//! A pull request's diff, by file.

use std::ops::Range;

use crate::api::{MAX_DIFF_PATH, is_stripped_char};

// ---- A pull request's diff, by file ----

/// The files of a unified diff, in order, with the byte range of each one's
/// part (from its `diff --git ` line to the next). A part's path is its
/// `+++ b/` line's, else (deleted) its `--- a/` line's, else (binary, pure
/// rename or copy, mode change) its `rename to` or `copy to` line's, else
/// the header's when both halves name the same path. Quoted paths are
/// unquoted. A path that isn't relative, has an empty, `.` or `..` part, a
/// control character, or passes 512 bytes is not offered.
pub fn split_diff(diff: &[u8]) -> Vec<(String, Range<usize>)> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < diff.len() {
        let end = diff[at..].iter().position(|&b| b == b'\n').map_or(diff.len(), |n| at + n + 1);
        if diff[at..end].starts_with(b"diff --git ") {
            starts.push(at);
        }
        at = end;
    }
    starts
        .iter()
        .enumerate()
        .filter_map(|(i, &start)| {
            let end = starts.get(i + 1).copied().unwrap_or(diff.len());
            let path = part_path(&diff[start..end])?;
            Some((path, start..end))
        })
        .collect()
}

/// The path of one part of a diff (see [`split_diff`]).
fn part_path(part: &[u8]) -> Option<String> {
    let mut lines = part.split(|&b| b == b'\n');
    let header = lines.next()?.strip_prefix(b"diff --git ")?;
    let (mut minus, mut plus, mut moved) = (None, None, None);
    for line in lines {
        if line.starts_with(b"@@") {
            break;
        }
        if let Some(rest) = line.strip_prefix(b"--- ") {
            minus = side(rest, b"a/");
        } else if let Some(rest) = line.strip_prefix(b"+++ ") {
            plus = side(rest, b"b/");
        } else if let Some(rest) = line.strip_prefix(b"rename to ").or_else(|| line.strip_prefix(b"copy to "))
        {
            moved = side(rest, b"");
        }
    }
    let raw = plus.or(minus).or(moved).or_else(|| same_halves(header))?;
    String::from_utf8(raw).ok().filter(|p| offered(p.as_bytes()))
}

/// A path of a `---`, `+++`, `rename to` or `copy to` line, without
/// `prefix`: the tab git writes after a name holding a space dropped, a
/// quoted name unquoted. `/dev/null` and a name without `prefix` are `None`.
pub(super) fn side(raw: &[u8], prefix: &[u8]) -> Option<Vec<u8>> {
    let raw = raw.strip_suffix(b"\t").unwrap_or(raw);
    let name = if raw.starts_with(b"\"") {
        let (name, rest) = unquote(raw)?;
        if !rest.is_empty() {
            return None;
        }
        name
    } else {
        raw.to_vec()
    };
    let path = name.strip_prefix(prefix)?;
    (!path.is_empty()).then(|| path.to_vec())
}

/// The path of a `diff --git a/<p> b/<p>` header whose halves are equal;
/// a path may itself hold ` b/`.
pub(super) fn same_halves(header: &[u8]) -> Option<Vec<u8>> {
    if header.starts_with(b"\"") {
        let (a, rest) = unquote(header)?;
        let rest = rest.strip_prefix(b" ")?;
        let b = if rest.starts_with(b"\"") {
            let (b, tail) = unquote(rest)?;
            if !tail.is_empty() {
                return None;
            }
            b
        } else {
            rest.to_vec()
        };
        let (a, b) = (a.strip_prefix(b"a/")?, b.strip_prefix(b"b/")?);
        return (a == b).then(|| a.to_vec());
    }
    let len = header.len().checked_sub(5)?;
    if len == 0 || !len.is_multiple_of(2) {
        return None;
    }
    let half = len / 2;
    let (a, b) = (&header[2..2 + half], &header[5 + half..]);
    (header.starts_with(b"a/") && &header[2 + half..5 + half] == b" b/" && a == b).then(|| a.to_vec())
}

/// A C-quoted name at the start of `raw` (git's quoting: `\\`, `\"`,
/// `\a \b \t \n \v \f \r` and three octal digits), and what follows its
/// closing quote.
pub(super) fn unquote(raw: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let mut rest = raw.strip_prefix(b"\"")?;
    let mut out = Vec::new();
    loop {
        let (&b, tail) = rest.split_first()?;
        rest = tail;
        match b {
            b'"' => return Some((out, rest)),
            b'\\' => {
                let (&e, tail) = rest.split_first()?;
                rest = tail;
                let byte = match e {
                    b'a' => 7,
                    b'b' => 8,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'v' => 11,
                    b'f' => 12,
                    b'r' => b'\r',
                    b'"' | b'\\' => e,
                    b'0'..=b'3' => {
                        let [d1, d2] = [*rest.first()?, *rest.get(1)?];
                        if !(b'0'..=b'7').contains(&d1) || !(b'0'..=b'7').contains(&d2) {
                            return None;
                        }
                        rest = &rest[2..];
                        (e - b'0') * 64 + (d1 - b'0') * 8 + (d2 - b'0')
                    }
                    _ => return None,
                };
                out.push(byte);
            }
            _ => out.push(b),
        }
    }
}

/// A path G7 offers from a pull request: relative, without empty, `.` or
/// `..` parts, no control character, at most 512 bytes.
pub(super) fn offered(path: &[u8]) -> bool {
    path.len() <= MAX_DIFF_PATH
        && crate::host::git::path_parts_ok(path)
        && std::str::from_utf8(path).is_ok_and(|p| !p.chars().any(is_stripped_char))
}
