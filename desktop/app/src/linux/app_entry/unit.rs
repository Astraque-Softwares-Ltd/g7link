// SPDX-License-Identifier: GPL-3.0-or-later
//! The app a process belongs to, from the systemd unit it runs in.

use std::path::Path;

use super::entry::{read_capped, valid_id};

/// Most bytes of `/proc/<pid>/cgroup` read.
const MAX_CGROUP_BYTES: u64 = 16 * 1024;
/// Shortest hex run taken as the random part of a unit name.
const MIN_RANDOM_HEX: usize = 16;

/// The app id in the systemd unit `pid` runs in, from its cgroup.
pub(super) fn process_app_id(proc: &Path, pid: u32) -> Option<String> {
    let bytes = read_capped(&proc.join(pid.to_string()).join("cgroup"), MAX_CGROUP_BYTES)?;
    String::from_utf8_lossy(&bytes).lines().find_map(cgroup_app_id)
}

/// The app id in a line of `/proc/<pid>/cgroup` (cgroup v2, or v1's systemd
/// hierarchy): from the innermost app unit on its path.
pub(super) fn cgroup_app_id(line: &str) -> Option<String> {
    let mut fields = line.splitn(3, ':');
    let (_hierarchy, controllers, path) = (fields.next()?, fields.next()?, fields.next()?);
    if !controllers.is_empty() && controllers != "name=systemd" {
        return None;
    }
    path.rsplit('/').find_map(unit_app_id)
}

/// The app id in the name of a unit an app runs in:
/// `app[-<launcher>]-<id>-<random>.scope`, `app[-<launcher>]-<id>[@<random>].service`,
/// or G7 Linux's `app-g7linux-<id>-<random>.service`. Ids escape "-" as `\x2d`.
fn unit_app_id(unit: &str) -> Option<String> {
    let body = unit.strip_prefix("app-")?;
    let name = if let Some(scope) = body.strip_suffix(".scope") {
        let (name, random) = scope.rsplit_once('-')?;
        if random.is_empty() {
            return None;
        }
        name
    } else {
        let service = body.strip_suffix(".service")?;
        match service.split_once('@') {
            Some((name, _)) => name,
            None => match service.rsplit_once('-') {
                Some((name, random)) if is_random_suffix(random) => name,
                _ => service,
            },
        }
    };
    let escaped = match name.split_once('-') {
        None => name,
        Some((_launcher, id)) if !id.contains('-') => id,
        Some(_) => return None,
    };
    let id = unescape_unit(escaped)?;
    let id = id.strip_suffix(".desktop").unwrap_or(&id);
    valid_id(id).then(|| id.to_owned())
}

/// A pid, or a long run of lowercase hex: the random part launchers end a
/// unit name with.
fn is_random_suffix(text: &str) -> bool {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let hex = text.len() >= MIN_RANDOM_HEX
        && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    digits || hex
}

/// A unit name part with systemd's `\xHH` escapes undone; `None` when one is
/// malformed or the result isn't UTF-8.
fn unescape_unit(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if byte != b'\\' {
            out.push(byte);
            i += 1;
            continue;
        }
        let Some(&[b'x', high, low]) = bytes.get(i + 1..i + 4) else { return None };
        let digit = |b: u8| char::from(b).to_digit(16);
        let value = digit(high)? * 16 + digit(low)?;
        out.push(u8::try_from(value).ok()?);
        i += 4;
    }
    String::from_utf8(out).ok()
}
