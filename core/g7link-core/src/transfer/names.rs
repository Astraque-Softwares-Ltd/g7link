// SPDX-License-Identifier: MPL-2.0
//! Names a received file can have, and taking a free one in a folder.

use std::path::{Path, PathBuf};

use g7link_protocol::messages::{files, is_valid_file_name};

use super::new_id;

/// A name every common filesystem can store, FAT, exFAT and NTFS drives and
/// Android's shared storage included: no reserved device names (`CON`,
/// `COM1`…), characters they reject (including `:`), or trailing dots and
/// spaces.
pub fn storable_name(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    while clean.ends_with(['.', ' ']) {
        clean.pop();
    }
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        clean.insert(0, '_');
    }
    if clean.is_empty() { "file".into() } else { clean }
}

/// Characters that reorder or hide how a name reads, as in `invoice\u{202E}fdp.exe`
/// shown as `invoiceexe.pdf`.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// A file name the spec allows, from whatever the sender has.
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut clean: String = base
        .chars()
        .filter(|&c| !is_bidi_control(c))
        .map(|c| if c.is_control() { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_owned();
    while clean.len() > files::MAX_NAME_BYTES {
        clean.pop();
    }
    if is_valid_file_name(&clean) { clean } else { "file".into() }
}

/// How far `name (2).ext`, `name (3).ext`… go before a random number.
const MAX_NUMBERED: u32 = 10_000;

/// Takes the first free one of `dir/name`, `dir/name (2).ext` and so on with
/// `claim`, which fails with `AlreadyExists` when the name is taken.
fn claim_free_name<T>(
    dir: &Path,
    name: &str,
    mut claim: impl FnMut(&Path) -> std::io::Result<T>,
) -> std::io::Result<(PathBuf, T)> {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    let numbered = (2..MAX_NUMBERED).map(|n| dir.join(format!("{stem} ({n}){ext}")));
    let random = std::iter::repeat_with(|| dir.join(format!("{stem} ({}){ext}", new_id()))).take(4);
    for path in std::iter::once(dir.join(name)).chain(numbered).chain(random) {
        match claim(&path) {
            Ok(claimed) => return Ok((path, claimed)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free name"))
}

/// A free name for a received file, `dir/name` or `dir/name (2).ext` and so
/// on, created empty here: another save can't take it meanwhile, and a file
/// or symlink already there is never written through.
pub(crate) fn claim_unique_file(dir: &Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    claim_free_name(dir, name, |path| std::fs::OpenOptions::new().write(true).create_new(true).open(path))
}

/// The same for a received folder.
pub(crate) fn claim_unique_dir(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    claim_free_name(dir, name, |path| std::fs::DirBuilder::new().create(path)).map(|(path, ())| path)
}

/// Moves `from` onto `to`, the empty file `claimed` for it: renamed when
/// they're on the same volume, which replaces only that file, or copied into
/// it otherwise. `to` is removed again if neither works.
pub(crate) fn move_into_claimed(from: &Path, to: &Path, mut claimed: std::fs::File) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let copied = std::fs::File::open(from).and_then(|mut source| std::io::copy(&mut source, &mut claimed));
    drop(claimed);
    if let Err(e) = copied {
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    std::fs::remove_file(from)
}
