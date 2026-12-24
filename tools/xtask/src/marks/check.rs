// SPDX-License-Identifier: GPL-3.0-or-later
//! What's wrong with the manifest, and with the files it names.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    ops::RangeInclusive,
    path::Path,
};

use super::{
    DISTRO_DIR, MAKER_DIR, MANIFEST, MAX_ALIAS_LEN, MAX_TOKEN_LEN, RASTER_DIR, RASTER_PREFIX, TRADEMARKS,
    TUX,
    manifest::{Manifest, Mark, is_distro_id, is_file_name, is_maker_alias, is_token, raster_name},
};

const ASPECT: RangeInclusive<f64> = 0.2..=8.0;
const KB: u64 = 1024;
const MAX_SVG: u64 = 64 * KB;
const MAX_PNG: u64 = 48 * KB;
const MAX_DESKTOP_TOTAL: u64 = 600 * KB;
const MAX_RASTER: u64 = 24 * KB;
const MAX_RASTER_TOTAL: u64 = 500 * KB;

/// What's wrong with the manifest itself, apart from its files.
pub(super) fn validate(m: &Manifest) -> Vec<String> {
    let mut problems = Vec::new();
    for (kind, marks) in [
        ("maker", m.makers.iter().map(|x| &x.mark).collect::<Vec<_>>()),
        ("distribution", m.distros.iter().map(|x| &x.mark).collect()),
    ] {
        let mut seen = HashSet::new();
        for mark in marks {
            if !is_token(&mark.token) {
                problems
                    .push(format!("{kind} {:?}: a token is 1 to {MAX_TOKEN_LEN} of a-z and 0-9", mark.token));
            }
            if !seen.insert(mark.token.as_str()) {
                problems.push(format!("{kind} `{}` is listed twice", mark.token));
            }
        }
    }
    if m.distros.iter().any(|d| d.mark.token == TUX) {
        problems.push(format!("no distribution can be `{TUX}`: its files would be the fallback's"));
    }
    for mark in m.makers.iter().map(|x| &x.mark).chain(m.distro_marks()) {
        check_mark(mark, &mut problems);
    }

    let mut no_mark = HashSet::new();
    for brand in &m.no_mark_brands {
        if !is_maker_alias(brand) {
            problems.push(format!("no_mark_brands: {brand:?} is not normalised (a-z and 0-9)"));
        }
        if !no_mark.insert(brand.as_str()) {
            problems.push(format!("no_mark_brands: `{brand}` is listed twice"));
        }
    }
    let (mut brands, mut manufacturers) = (HashMap::new(), HashMap::new());
    for maker in &m.makers {
        let token = maker.mark.token.as_str();
        if maker.brands.is_empty() && maker.manufacturers.is_empty() {
            problems.push(format!("maker `{token}`: no brand or manufacturer leads to it"));
        }
        for (what, aliases, table) in [
            ("brand", &maker.brands, &mut brands),
            ("manufacturer", &maker.manufacturers, &mut manufacturers),
        ] {
            for alias in aliases {
                if !is_maker_alias(alias) {
                    problems.push(format!(
                        "maker `{token}`: {what} {alias:?} is not normalised (a-z and 0-9, at most {MAX_ALIAS_LEN})"
                    ));
                }
                if no_mark.contains(alias.as_str()) {
                    problems.push(format!("maker `{token}`: {what} `{alias}` is also in no_mark_brands"));
                }
                alias_owner(table, what, alias, token, &mut problems);
            }
        }
    }
    let mut ids = HashMap::new();
    for distro in &m.distros {
        let token = distro.mark.token.as_str();
        if distro.ids.is_empty() {
            problems.push(format!("distribution `{token}`: no os-release ID leads to it"));
        }
        for id in &distro.ids {
            if !is_distro_id(id) {
                problems.push(format!(
                    "distribution `{token}`: ID {id:?} is not a lowercase os-release ID (at most {MAX_ALIAS_LEN})"
                ));
            }
            alias_owner(&mut ids, "ID", id, token, &mut problems);
        }
    }
    problems
}

fn alias_owner<'a>(
    table: &mut HashMap<&'a str, &'a str>,
    what: &str,
    alias: &'a str,
    token: &'a str,
    problems: &mut Vec<String>,
) {
    match table.insert(alias, token) {
        Some(other) if other == token => problems.push(format!("`{token}` lists {what} `{alias}` twice")),
        Some(other) => problems.push(format!("{what} `{alias}` leads to both `{other}` and `{token}`")),
        None => {}
    }
}

fn check_mark(mark: &Mark, problems: &mut Vec<String>) {
    let token = &mark.token;
    if mark.name.is_empty() || mark.name.trim() != mark.name || mark.name.chars().any(char::is_control) {
        problems.push(format!("`{token}`: the name {:?} must be plain text", mark.name));
    }
    if mark.symbol.is_none() && mark.wordmark.is_none() {
        problems.push(format!("`{token}` has neither a symbol nor a wordmark"));
    }
    for (slot_name, slot) in mark.slots() {
        if slot.light.is_none() && slot.dark.is_none() {
            problems.push(format!("`{token}`'s {slot_name} names no file for either theme"));
        }
        if !ASPECT.contains(&slot.aspect) {
            problems.push(format!(
                "`{token}`'s {slot_name}: aspect {} is outside {} to {}",
                slot.aspect,
                ASPECT.start(),
                ASPECT.end()
            ));
        }
        for file in slot.files() {
            if !is_file_name(token, file) {
                problems.push(format!(
                    "`{token}`'s {slot_name}: {file:?} must be named `{token}[.wordmark][.dark].svg` or `.png`"
                ));
            }
        }
    }
}

/// What's wrong with the files the manifest names, and with what ships beside them.
pub(super) fn check_files(root: &Path, m: &Manifest) -> Vec<String> {
    let mut problems = Vec::new();
    let trademarks = fs::read_to_string(root.join(TRADEMARKS)).unwrap_or_else(|e| {
        problems.push(format!("can't read {TRADEMARKS}: {e}"));
        String::new()
    });

    // The desktop app ships every file in both folders.
    let mut desktop_total = 0;
    for (dir, marks) in [
        (MAKER_DIR, m.makers.iter().map(|x| &x.mark).collect::<Vec<_>>()),
        (DISTRO_DIR, m.distro_marks().collect()),
    ] {
        let named: BTreeSet<&str> = marks.iter().flat_map(|mark| mark.files()).collect();
        for file in &named {
            match fs::metadata(root.join(dir).join(file)) {
                Ok(meta) if meta.is_file() => {
                    let cap = if file.ends_with(".svg") { MAX_SVG } else { MAX_PNG };
                    if meta.len() > cap {
                        problems.push(format!(
                            "{dir}/{file}: {} KB, over the {} KB cap",
                            kb(meta.len()),
                            cap / KB
                        ));
                    }
                }
                _ => problems.push(format!("{dir}/{file} is missing")),
            }
            if !names_file(&trademarks, file) {
                problems.push(format!("{TRADEMARKS} doesn't name {file}"));
            }
        }
        for (name, size) in listing(&root.join(dir), &mut problems) {
            desktop_total += size;
            if !named.contains(name.as_str()) {
                problems.push(format!("{dir}/{name} ships, but {MANIFEST} doesn't name it"));
            }
        }
    }
    if desktop_total > MAX_DESKTOP_TOTAL {
        problems.push(format!(
            "{MAKER_DIR} and {DISTRO_DIR}: {} KB in all, over the {} KB cap",
            kb(desktop_total),
            MAX_DESKTOP_TOTAL / KB
        ));
    }

    // The phone draws a raster of each distribution file.
    let mut rasters: BTreeMap<String, &str> = BTreeMap::new();
    for file in m.distro_marks().flat_map(|mark| mark.files()) {
        if let Some(other) = rasters.insert(raster_name(file), file)
            && other != file
        {
            problems.push(format!("{other} and {file} would both be drawable {}", raster_name(file)));
        }
    }
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut raster_total = 0;
    for (name, size) in listing(&root.join(RASTER_DIR), &mut problems) {
        if !name.starts_with(RASTER_PREFIX) {
            continue;
        }
        raster_total += size;
        let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
        if !matches!(ext, "webp" | "png") {
            problems.push(format!("{RASTER_DIR}/{name}: a mark's raster is .webp or .png"));
        } else if !rasters.contains_key(stem) {
            problems.push(format!("{RASTER_DIR}/{name} ships, but {MANIFEST} names no file it renders"));
        }
        if size > MAX_RASTER {
            problems.push(format!(
                "{RASTER_DIR}/{name}: {} KB, over the {} KB cap",
                kb(size),
                MAX_RASTER / KB
            ));
        }
        found.entry(stem.to_owned()).or_default().push(name);
    }
    for (raster, file) in &rasters {
        match found.get(raster).map_or(0, Vec::len) {
            0 => problems.push(format!("{RASTER_DIR}/{raster}.webp (rendered from {file}) is missing")),
            1 => {}
            _ => problems.push(format!("{RASTER_DIR}: {raster} is there more than once")),
        }
    }
    if raster_total > MAX_RASTER_TOTAL {
        problems.push(format!(
            "{RASTER_DIR}/{RASTER_PREFIX}*: {} KB in all, over the {} KB cap",
            kb(raster_total),
            MAX_RASTER_TOTAL / KB
        ));
    }
    problems
}

/// The files in `dir` and their sizes, by name.
fn listing(dir: &Path, problems: &mut Vec<String>) -> Vec<(String, u64)> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            problems.push(format!("can't list {}: {e}", dir.display()));
            return Vec::new();
        }
    };
    let mut files: Vec<(String, u64)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let size = entry.metadata().ok().filter(fs::Metadata::is_file)?.len();
            Some((entry.file_name().to_string_lossy().into_owned(), size))
        })
        .collect();
    files.sort();
    files
}

fn kb(bytes: u64) -> u64 {
    bytes.div_ceil(KB)
}

/// Whether `text` names `file` as a whole name (`google.svg`, not `xgoogle.svg`).
pub(super) fn names_file(text: &str, file: &str) -> bool {
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(file).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(|c| in_name(c) || c == '.')
            && !text[at + file.len()..].chars().next().is_some_and(in_name)
    })
}
