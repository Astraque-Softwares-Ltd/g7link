// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop entries: the folders they're in, and what one says about its app.

use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use g7link_core::remote_limits;

use super::{
    MAX_ID_LEN, Sources,
    cache::{Index, Indexed},
};

/// Folders taken from `XDG_DATA_DIRS` at most.
const MAX_DATA_DIRS: usize = 16;
/// Most bytes of a desktop entry read; a bigger one is passed over.
pub(super) const MAX_ENTRY_BYTES: u64 = 64 * 1024;
/// Most folder entries looked at when indexing `StartupWMClass`.
const MAX_SCANNED: usize = 4000;
/// Locales taken from `LANGUAGE` at most, and the longest one.
const MAX_LANGUAGES: usize = 8;
const MAX_LOCALE_LEN: usize = 32;

/// The XDG application folders, in the order an id is looked up in them.
pub(super) fn application_dirs() -> Vec<PathBuf> {
    application_dirs_in(dirs::data_dir(), std::env::var_os("XDG_DATA_DIRS"), dirs::home_dir())
}

pub(super) fn application_dirs_in(
    data_home: Option<PathBuf>,
    data_dirs: Option<OsString>,
    home: Option<PathBuf>,
) -> Vec<PathBuf> {
    let data_dirs = data_dirs.filter(|value| !value.is_empty());
    let data_dirs = data_dirs.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let system: Vec<PathBuf> =
        std::env::split_paths(&data_dirs).filter(|dir| dir.is_absolute()).take(MAX_DATA_DIRS).collect();
    let candidates = data_home
        .into_iter()
        .chain(system)
        .map(|dir| dir.join("applications"))
        .chain([PathBuf::from("/var/lib/flatpak/exports/share/applications")])
        .chain(home.map(|home| home.join(".local/share/flatpak/exports/share/applications")))
        .chain([PathBuf::from("/var/lib/snapd/desktop/applications")]);
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in candidates {
        if !found.contains(&dir) {
            found.push(dir);
        }
    }
    found
}

/// The user's locales for `Name[...]`, from the first of `LANGUAGE`,
/// `LC_ALL`, `LC_MESSAGES` and `LANG` that's set.
pub(super) fn languages() -> Vec<String> {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty())
        .map(|value| locale_candidates(&value))
        .unwrap_or_default()
}

/// `ll_CC` then `ll` for each locale in a colon-separated list, without
/// encoding or modifier; nothing for `C` and `POSIX`.
pub(super) fn locale_candidates(value: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for locale in value.split(':').take(MAX_LANGUAGES) {
        let locale = locale.split(['.', '@']).next().unwrap_or_default().trim();
        if locale.is_empty() || locale.len() > MAX_LOCALE_LEN || locale == "C" || locale == "POSIX" {
            continue;
        }
        let language = locale.split('_').next().unwrap_or(locale);
        for candidate in [locale, language] {
            if !candidate.is_empty() && !found.iter().any(|known| known == candidate) {
                found.push(candidate.to_owned());
            }
        }
    }
    found
}

/// Whether `id` can name a file in a folder without leaving it.
pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && !id.starts_with('.')
        && !id.contains("..")
        && !id.contains(['/', '\\'])
        && !id.chars().any(char::is_control)
}

/// A file's bytes, when it's a regular file of at most `max` bytes. Opened
/// without blocking, so a FIFO put in its place can't hang the read.
pub(super) fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file: File =
        OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY).open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// The entry `<id>.desktop` from the first folder with a readable one.
/// `None` when there's none, or it's hidden: deleted, as far as the user is
/// concerned.
pub(super) fn read_entry(src: &Sources<'_>, id: &str) -> Option<Entry> {
    let file = format!("{id}.desktop");
    let parsed = src.dirs.iter().find_map(|dir| {
        let bytes = read_capped(&dir.join(&file), MAX_ENTRY_BYTES)?;
        parse_entry(&String::from_utf8_lossy(&bytes), src.languages)
    })?;
    match parsed {
        Parsed::App(entry) => Some(entry),
        Parsed::Hidden => None,
    }
}

/// Every entry with a `StartupWMClass`, by that class in lowercase. An id
/// in an earlier folder hides the same id in later ones.
pub(super) fn scan(src: &Sources<'_>) -> Index {
    let mut index = Index::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut budget = MAX_SCANNED;
    for dir in src.dirs {
        if budget == 0 {
            break;
        }
        let Ok(listing) = fs::read_dir(dir) else { continue };
        let listed: Vec<_> = listing.take(budget).collect();
        budget = budget.saturating_sub(listed.len());
        let mut ids: Vec<String> = listed
            .into_iter()
            .flatten()
            .filter_map(|item| item.file_name().into_string().ok())
            .filter_map(|name| name.strip_suffix(".desktop").map(str::to_owned))
            .filter(|id| valid_id(id) && !seen.contains(id))
            .collect();
        ids.sort_unstable();
        for id in ids {
            let Some(bytes) = read_capped(&dir.join(format!("{id}.desktop")), MAX_ENTRY_BYTES) else {
                continue;
            };
            let Some(parsed) = parse_entry(&String::from_utf8_lossy(&bytes), src.languages) else { continue };
            seen.insert(id.clone());
            if let Parsed::App(entry) = parsed
                && let Some(class) = entry.wm_class.as_deref().map(str::to_lowercase)
            {
                index.entry(class).or_insert(Indexed { id, entry });
            }
        }
    }
    index
}

/// What a desktop entry says about its app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) icon: Option<String>,
    wm_class: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Parsed {
    App(Entry),
    /// `Hidden=true`.
    Hidden,
}

/// The `[Desktop Entry]` group of a desktop file, its name in the first of
/// `languages` it has. `None` without that group or a name.
pub(super) fn parse_entry(text: &str, languages: &[String]) -> Option<Parsed> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut in_group, mut found_group) = (false, false);
    let (mut name, mut icon, mut wm_class, mut hidden) = (None, None, None, None);
    let mut localized: Option<(usize, &str)> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if in_group {
                break;
            }
            in_group = line == "[Desktop Entry]";
            found_group |= in_group;
            continue;
        }
        if !in_group || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "Name" => name = name.or(Some(value)),
            "Icon" => icon = icon.or(Some(value)),
            "StartupWMClass" => wm_class = wm_class.or(Some(value)),
            "Hidden" => hidden = hidden.or(Some(value == "true")),
            _ => {
                let locale = key.strip_prefix("Name[").and_then(|rest| rest.strip_suffix(']'));
                if let Some(rank) =
                    locale.and_then(|locale| languages.iter().position(|known| known == locale))
                    && !value.is_empty()
                    && localized.is_none_or(|(best, _)| rank < best)
                {
                    localized = Some((rank, value));
                }
            }
        }
    }
    if !found_group {
        return None;
    }
    if hidden == Some(true) {
        return Some(Parsed::Hidden);
    }
    let name =
        localized.and_then(|(_, value)| display_name(value)).or_else(|| name.and_then(display_name))?;
    let icon = icon.map(unescape_value).filter(|icon| !icon.is_empty());
    let wm_class =
        wm_class.map(|class| unescape_value(class).trim().to_owned()).filter(|class| !class.is_empty());
    Some(Parsed::App(Entry { name, icon, wm_class }))
}

/// A desktop entry string value with its escapes (`\s`, `\n`, `\t`, `\r`,
/// `\\`) undone.
fn unescape_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') | None => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// A name for display: one line, at most `MAX_STATE_APP` bytes.
fn display_name(raw: &str) -> Option<String> {
    let text: String = unescape_value(raw).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let max = remote_limits::MAX_STATE_APP;
    if text.len() <= max {
        return Some(text.to_owned());
    }
    let cut = (0..=max).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    Some(text[..cut].trim_end().to_owned())
}
