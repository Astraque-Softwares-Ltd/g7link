// SPDX-License-Identifier: GPL-3.0-or-later
//! `marks [--check]`: the device marks' tables, from `assets/marks/marks.json`
//! (plans/device-marks.md): the tokens and the names that lead to them for the
//! protocol crate, each mark's files for the desktop app, and each
//! distribution's drawables for the phone. Both check the manifest and the
//! files it names first: token and alias forms, aspects, the files' presence
//! and sizes, and their credit in `TRADEMARKS.md`. `--check` also fails when a
//! generated file is out of date (CI).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    ops::RangeInclusive,
    path::Path,
};

use anyhow::{Context, Result, bail};
use serde_json::Value;

const MANIFEST: &str = "assets/marks/marks.json";
const MAKER_DIR: &str = "assets/marks/makers";
const DISTRO_DIR: &str = "assets/marks/distros";
const RASTER_DIR: &str = "android/app/src/main/res/drawable-nodpi";
const RASTER_PREFIX: &str = "mark_distro_";
const TRADEMARKS: &str = "TRADEMARKS.md";
const RUST_OUT: &str = "core/g7link-protocol/src/marks_table.rs";
const QML_OUT: &str = "desktop/app/qml/components/DeviceMarks.qml";
const KOTLIN_OUT: &str = "android/app/src/main/kotlin/app/g7link/android/ui/marks/DistroMarks.kt";

/// The fallback distribution's token in file and resource names; never one on the wire.
const TUX: &str = "tux";
const MAX_TOKEN_LEN: usize = 24;
/// As `g7link_protocol::marks`: a longer name is never looked up.
const MAX_ALIAS_LEN: usize = 64;
const ASPECT: RangeInclusive<f64> = 0.2..=8.0;
const KB: u64 = 1024;
const MAX_SVG: u64 = 64 * KB;
const MAX_PNG: u64 = 48 * KB;
const MAX_DESKTOP_TOTAL: u64 = 600 * KB;
const MAX_RASTER: u64 = 24 * KB;
const MAX_RASTER_TOTAL: u64 = 500 * KB;

pub fn run(check: bool) -> Result<()> {
    let root = crate::repo_root();
    let source = fs::read_to_string(root.join(MANIFEST)).with_context(|| format!("reading {MANIFEST}"))?;
    let json: Value = serde_json::from_str(&source).with_context(|| format!("parsing {MANIFEST}"))?;
    let manifest = parse(&json).with_context(|| format!("in {MANIFEST}"))?;
    let mut problems = validate(&manifest);
    // Only names that passed reach the file system.
    if problems.is_empty() {
        problems = check_files(&root, &manifest);
    }
    if !problems.is_empty() {
        bail!("{MANIFEST}:\n  {}", problems.join("\n  "));
    }
    let outputs = [
        (RUST_OUT, render_rust(&manifest)),
        (QML_OUT, render_qml(&manifest)),
        (KOTLIN_OUT, render_kotlin(&manifest)),
    ];
    crate::write_generated(&root, &outputs, check, "marks")?;
    if check {
        println!(
            "the marks' generated files are up to date ({} makers, {} distributions)",
            manifest.makers.len(),
            manifest.distros.len()
        );
    }
    Ok(())
}

/// One of a mark's two slots: the file for each theme (`None` where that theme
/// has none) and the drawn file's width over height.
#[derive(Debug, Clone, PartialEq)]
struct Slot {
    light: Option<String>,
    dark: Option<String>,
    aspect: f64,
}

impl Slot {
    fn files(&self) -> impl Iterator<Item = &str> {
        let dark = self.dark.as_deref().filter(|d| self.light.as_deref() != Some(*d));
        self.light.as_deref().into_iter().chain(dark)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Mark {
    token: String,
    name: String,
    symbol: Option<Slot>,
    wordmark: Option<Slot>,
}

impl Mark {
    fn slots(&self) -> impl Iterator<Item = (&'static str, &Slot)> {
        [("symbol", &self.symbol), ("wordmark", &self.wordmark)]
            .into_iter()
            .filter_map(|(name, slot)| slot.as_ref().map(|slot| (name, slot)))
    }

    /// Every file the mark names, once each.
    fn files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = Vec::new();
        for (_, slot) in self.slots() {
            for file in slot.files() {
                if !files.contains(&file) {
                    files.push(file);
                }
            }
        }
        files
    }
}

#[derive(Debug)]
struct Maker {
    mark: Mark,
    brands: Vec<String>,
    manufacturers: Vec<String>,
}

#[derive(Debug)]
struct Distro {
    mark: Mark,
    ids: Vec<String>,
}

#[derive(Debug)]
struct Manifest {
    makers: Vec<Maker>,
    no_mark_brands: Vec<String>,
    distros: Vec<Distro>,
    tux: Mark,
}

impl Manifest {
    /// The distributions' marks and Tux's: every file the phone draws.
    fn distro_marks(&self) -> impl Iterator<Item = &Mark> {
        self.distros.iter().map(|d| &d.mark).chain([&self.tux])
    }
}

fn parse(json: &Value) -> Result<Manifest> {
    let makers = array(json, "makers")?
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let at = format!("makers[{i}]");
            Ok(Maker {
                mark: mark(v, &at, None)?,
                brands: strings(v, "brands", &at)?,
                manufacturers: strings(v, "manufacturers", &at)?,
            })
        })
        .collect::<Result<_>>()?;
    let distros = array(json, "distros")?
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let at = format!("distros[{i}]");
            Ok(Distro { mark: mark(v, &at, None)?, ids: strings(v, "ids", &at)? })
        })
        .collect::<Result<_>>()?;
    let fallback = json.get("fallback_distro").context("missing fallback_distro")?;
    Ok(Manifest {
        makers,
        no_mark_brands: strings(json, "no_mark_brands", "the manifest")?,
        distros,
        tux: mark(fallback, "fallback_distro", Some(TUX))?,
    })
}

fn array<'a>(json: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    json.get(key).and_then(Value::as_array).with_context(|| format!("{key} must be a list"))
}

fn mark(v: &Value, at: &str, token: Option<&str>) -> Result<Mark> {
    let token = match token {
        Some(token) => token.to_owned(),
        None => string(v, "token", at)?,
    };
    let at = format!("{at} ({token})");
    Ok(Mark {
        name: string(v, "name", &at)?,
        symbol: slot(v, "symbol", &at)?,
        wordmark: slot(v, "wordmark", &at)?,
        token,
    })
}

fn string(v: &Value, key: &str, at: &str) -> Result<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned).with_context(|| format!("{at}: {key} must be text"))
}

/// A list of text; a missing one is empty.
fn strings(v: &Value, key: &str, at: &str) -> Result<Vec<String>> {
    match v.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_owned).with_context(|| format!("{at}: {key} holds text only"))
            })
            .collect(),
        Some(_) => bail!("{at}: {key} must be a list of text"),
    }
}

/// A slot; a missing one is `null`.
fn slot(v: &Value, key: &str, at: &str) -> Result<Option<Slot>> {
    let slot = match v.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(slot @ Value::Object(_)) => slot,
        Some(_) => bail!("{at}: {key} must be an object or null"),
    };
    let file = |theme: &str| match slot.get(theme) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(file)) => Ok(Some(file.clone())),
        Some(_) => bail!("{at}: {key}.{theme} must be a file name or null"),
    };
    Ok(Some(Slot {
        light: file("light")?,
        dark: file("dark")?,
        aspect: slot
            .get("aspect")
            .and_then(Value::as_f64)
            .with_context(|| format!("{at}: {key}.aspect must be a number"))?,
    }))
}

fn is_token(token: &str) -> bool {
    (1..=MAX_TOKEN_LEN).contains(&token.len())
        && token.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A brand or manufacturer as the protocol crate normalises them.
fn is_maker_alias(alias: &str) -> bool {
    (1..=MAX_ALIAS_LEN).contains(&alias.len())
        && alias.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// An os-release `ID`, lowercased.
fn is_distro_id(id: &str) -> bool {
    (1..=MAX_ALIAS_LEN).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

/// `<token>[.<part>…].svg` or `.png`, parts in a-z and 0-9: a file of this
/// token's alone, whose name makes an Android resource name.
fn is_file_name(token: &str, file: &str) -> bool {
    let Some((stem, "svg" | "png")) = file.rsplit_once('.') else { return false };
    let Some(rest) = stem.strip_prefix(token) else { return false };
    rest.is_empty()
        || rest.strip_prefix('.').is_some_and(|parts| {
            parts
                .split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
        })
}

/// The phone's drawable for a distribution's file: `ubuntu.wordmark.dark.svg`
/// is `mark_distro_ubuntu_wordmark_dark`.
fn raster_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{RASTER_PREFIX}{}", stem.replace('.', "_"))
}

/// What's wrong with the manifest itself, apart from its files.
fn validate(m: &Manifest) -> Vec<String> {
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
fn check_files(root: &Path, m: &Manifest) -> Vec<String> {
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
fn names_file(text: &str, file: &str) -> bool {
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(file).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(|c| in_name(c) || c == '.')
            && !text[at + file.len()..].chars().next().is_some_and(in_name)
    })
}

const GENERATED: &str = "Generated from assets/marks/marks.json by `cargo xtask marks`. Do not edit.";

fn render_rust(m: &Manifest) -> String {
    let mut out = format!(
        "// SPDX-License-Identifier: MPL-2.0\n// {GENERATED}\n\
         //! The device marks' tokens and the names that lead to them, for [`crate::marks`].\n"
    );
    let makers = || m.makers.iter();
    rust_list(
        &mut out,
        "Phone and tablet makers with a mark.",
        "MAKERS",
        makers().map(|x| x.mark.token.as_str()),
    );
    rust_pairs(
        &mut out,
        "A phone's `Build.BRAND`, normalised, and its maker.",
        "MAKER_BRANDS",
        makers().flat_map(|x| x.brands.iter().map(move |b| (b.as_str(), x.mark.token.as_str()))),
    );
    rust_pairs(
        &mut out,
        "A phone's `Build.MANUFACTURER`, normalised, and its maker: read only when the brand has no entry.",
        "MAKER_MANUFACTURERS",
        makers().flat_map(|x| x.manufacturers.iter().map(move |b| (b.as_str(), x.mark.token.as_str()))),
    );
    rust_list(
        &mut out,
        "Brands known to have no mark: their phones have none, whoever made them.",
        "NO_MARK_BRANDS",
        m.no_mark_brands.iter().map(String::as_str),
    );
    rust_list(
        &mut out,
        "Linux distributions with a mark.",
        "DISTROS",
        m.distros.iter().map(|d| d.mark.token.as_str()),
    );
    rust_pairs(
        &mut out,
        "An os-release `ID`, lowercased, and its distribution.",
        "DISTRO_IDS",
        m.distros.iter().flat_map(|d| d.ids.iter().map(move |id| (id.as_str(), d.mark.token.as_str()))),
    );
    out
}

fn rust_list<'a>(out: &mut String, doc: &str, name: &str, items: impl Iterator<Item = &'a str>) {
    out.push_str(&format!("\n/// {doc}\n#[rustfmt::skip]\npub(crate) const {name}: &[&str] = &[\n"));
    for item in items {
        out.push_str(&format!("    {item:?},\n"));
    }
    out.push_str("];\n");
}

fn rust_pairs<'a>(out: &mut String, doc: &str, name: &str, items: impl Iterator<Item = (&'a str, &'a str)>) {
    out.push_str(&format!("\n/// {doc}\n#[rustfmt::skip]\npub(crate) const {name}: &[(&str, &str)] = &[\n"));
    for (alias, token) in items {
        out.push_str(&format!("    ({alias:?}, {token:?}),\n"));
    }
    out.push_str("];\n");
}

fn render_qml(m: &Manifest) -> String {
    let makers = qml_marks(m.makers.iter().map(|x| &x.mark), "makers");
    let distros = qml_marks(m.distros.iter().map(|x| &x.mark), "distros");
    let tux = qml_mark(&m.tux, "distros", "    ");
    format!(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\
         // {GENERATED}\n\
         pragma Singleton\n\
         import QtQuick\n\
         \n\
         // The phone makers' and Linux distributions' marks (plans/device-marks.md),\n\
         // drawn by DeviceMark. For each token: its owner's name for it, never\n\
         // translated, and its two slots. A slot is null, or the file for each theme\n\
         // (null where that theme has none: the other theme's file is then drawn on\n\
         // a plate) and the drawn file's width over height.\n\
         QtObject {{\n    \
         readonly property var makers: ({makers})\n    \
         readonly property var distros: ({distros})\n    \
         // Linux's own mark, for a Linux PC whose distribution has none here.\n    \
         readonly property var tux: ({tux})\n\
         \n    \
         // A maker's entry, or null for \"\" or an unlisted token.\n    \
         function maker(token) {{\n        \
         return Object.prototype.hasOwnProperty.call(makers, token) ? makers[token] : null\n    \
         }}\n\
         \n    \
         // A distribution's entry, or null for \"\" or an unlisted token.\n    \
         function distro(token) {{\n        \
         return Object.prototype.hasOwnProperty.call(distros, token) ? distros[token] : null\n    \
         }}\n\
         }}\n"
    )
}

fn qml_marks<'a>(marks: impl Iterator<Item = &'a Mark>, dir: &str) -> String {
    let entries: Vec<String> = marks
        .map(|mark| format!("        {}: {}", json_text(&mark.token), qml_mark(mark, dir, "        ")))
        .collect();
    format!("{{\n{}\n    }}", entries.join(",\n"))
}

fn qml_mark(mark: &Mark, dir: &str, indent: &str) -> String {
    format!(
        "{{\n{indent}    name: {},\n{indent}    symbol: {},\n{indent}    wordmark: {}\n{indent}}}",
        json_text(&mark.name),
        qml_slot(mark.symbol.as_ref(), dir),
        qml_slot(mark.wordmark.as_ref(), dir),
    )
}

fn qml_slot(slot: Option<&Slot>, dir: &str) -> String {
    let file =
        |file: Option<&str>| file.map_or("null".to_owned(), |f| json_text(&format!("qrc:/marks/{dir}/{f}")));
    slot.map_or("null".to_owned(), |s| {
        format!(
            "{{ light: {}, dark: {}, aspect: {} }}",
            file(s.light.as_deref()),
            file(s.dark.as_deref()),
            s.aspect
        )
    })
}

fn json_text(text: &str) -> String {
    Value::from(text).to_string()
}

fn render_kotlin(m: &Manifest) -> String {
    let distros: Vec<String> = m
        .distros
        .iter()
        .map(|d| format!("            {},\n", kotlin_mark(&d.mark, "            ")))
        .collect();
    format!(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\
         // {GENERATED}\n\
         package app.g7link.android.ui.marks\n\
         \n\
         import androidx.annotation.DrawableRes\n\
         import app.g7link.android.R\n\
         \n\
         /**\n \
         * One of a mark's two slots, its symbol or its wordmark: the drawable for each theme, null where\n \
         * that theme has no file (the other theme's is then drawn on a plate), and the drawn file's width\n \
         * over height.\n \
         */\n\
         internal class MarkSlot(\n    \
         val aspect: Float,\n    \
         @DrawableRes private val light: Int?,\n    \
         @DrawableRes private val dark: Int?,\n\
         ) {{\n    \
         /** The drawable for a dark or a light theme, or null when that theme has no file. */\n    \
         @DrawableRes\n    \
         fun drawable(dark: Boolean): Int? = if (dark) this.dark else light\n\
         }}\n\
         \n\
         /**\n \
         * A Linux distribution's official mark (plans/device-marks.md), rendered from assets/marks/distros.\n \
         * [token] is a PC's `distro` on the wire; [TUX], for a Linux PC without one, never is. [name] is the\n \
         * owner's, never translated.\n \
         */\n\
         internal class DistroMark private constructor(\n    \
         val token: String,\n    \
         val name: String,\n    \
         val symbol: MarkSlot?,\n    \
         val wordmark: MarkSlot?,\n\
         ) {{\n    \
         companion object {{\n        \
         /** Linux's own mark, for a Linux PC whose distribution has none here. */\n        \
         val TUX = {}\n\
         \n        \
         /** Every distribution with a mark. */\n        \
         val ALL: List<DistroMark> = listOf(\n\
         {}        )\n\
         \n        \
         private val byToken: Map<String, DistroMark> = ALL.associateBy {{ it.token }}\n\
         \n        \
         /** The mark for a PC's `distro` token, or null for none or an unlisted one. */\n        \
         fun of(token: String?): DistroMark? = token?.let {{ byToken[it] }}\n    \
         }}\n\
         }}\n",
        kotlin_mark(&m.tux, "        "),
        distros.concat(),
    )
}

fn kotlin_mark(mark: &Mark, indent: &str) -> String {
    format!(
        "DistroMark(\n{indent}    {},\n{indent}    {},\n{indent}    symbol = {},\n{indent}    wordmark = {},\n{indent})",
        kotlin_text(&mark.token),
        kotlin_text(&mark.name),
        kotlin_slot(mark.symbol.as_ref()),
        kotlin_slot(mark.wordmark.as_ref()),
    )
}

fn kotlin_slot(slot: Option<&Slot>) -> String {
    let drawable =
        |file: Option<&str>| file.map_or("null".to_owned(), |f| format!("R.drawable.{}", raster_name(f)));
    slot.map_or("null".to_owned(), |s| {
        format!("MarkSlot({}f, {}, {})", s.aspect, drawable(s.light.as_deref()), drawable(s.dark.as_deref()))
    })
}

fn kotlin_text(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' | '$' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        serde_json::json!({
            "makers": [
                { "token": "google", "name": "Google", "brands": ["google"], "manufacturers": ["google"],
                  "symbol": { "light": "google.svg", "dark": "google.svg", "aspect": 1.0 },
                  "wordmark": null, "source": "…", "notes": "" },
                { "token": "redmi", "name": "Redmi", "brands": ["redmi"], "manufacturers": [],
                  "symbol": null,
                  "wordmark": { "light": "redmi.wordmark.svg", "dark": null, "aspect": 3.5 },
                  "source": "…", "notes": "unverified" }
            ],
            "no_mark_brands": ["oneplus", "iqoo"],
            "distros": [
                { "token": "debian", "name": "Debian", "ids": ["debian"],
                  "symbol": { "light": "debian.svg", "dark": null, "aspect": 0.8 },
                  "wordmark": null, "source": "…", "notes": "" },
                { "token": "popos", "name": "Pop!_OS", "ids": ["pop"],
                  "symbol": null,
                  "wordmark": { "light": "popos.wordmark.svg", "dark": "popos.wordmark.dark.png", "aspect": 4.25 },
                  "source": "…", "notes": "" }
            ],
            "fallback_distro": { "name": "Tux", "symbol": { "light": "tux.svg", "dark": "tux.svg", "aspect": 0.84 },
                                 "source": "…" }
        })
    }

    /// The problems found in `json`.
    fn problems(json: &Value) -> Vec<String> {
        validate(&parse(json).unwrap())
    }

    /// The sample with one value replaced, and the problems it has.
    fn with(pointer: &str, value: Value) -> String {
        let mut json = sample();
        *json.pointer_mut(pointer).unwrap_or_else(|| panic!("{pointer}")) = value;
        problems(&json).join("\n")
    }

    #[test]
    fn the_checked_in_marks_are_valid_and_generated() {
        let root = crate::repo_root();
        let json: Value = serde_json::from_str(&fs::read_to_string(root.join(MANIFEST)).unwrap()).unwrap();
        let manifest = parse(&json).unwrap();
        assert_eq!(validate(&manifest), Vec::<String>::new());
        assert_eq!(check_files(&root, &manifest), Vec::<String>::new());
        for (path, content) in [
            (RUST_OUT, render_rust(&manifest)),
            (QML_OUT, render_qml(&manifest)),
            (KOTLIN_OUT, render_kotlin(&manifest)),
        ] {
            let on_disk = fs::read_to_string(root.join(path)).unwrap_or_default();
            assert!(on_disk == content, "{path} is out of date: run `cargo xtask marks`");
        }
    }

    #[test]
    fn a_manifest_in_the_contracts_shape_renders_all_three_tables() {
        let manifest = parse(&sample()).unwrap();
        assert_eq!(validate(&manifest), Vec::<String>::new());
        assert_eq!(manifest.tux.token, "tux");
        assert_eq!(manifest.makers[1].mark.symbol, None);

        let rust = render_rust(&manifest);
        assert!(rust.starts_with("// SPDX-License-Identifier: MPL-2.0\n"));
        for line in [
            "pub(crate) const MAKERS: &[&str] = &[\n    \"google\",\n    \"redmi\",\n];",
            "    (\"redmi\", \"redmi\"),",
            "pub(crate) const MAKER_MANUFACTURERS: &[(&str, &str)] = &[\n    (\"google\", \"google\"),\n];",
            "    \"iqoo\",",
            "    (\"pop\", \"popos\"),",
        ] {
            assert!(rust.contains(line), "{line}\n{rust}");
        }
        assert_eq!(rust.matches("#[rustfmt::skip]").count(), 6);

        let qml = render_qml(&manifest);
        assert!(qml.starts_with("// SPDX-License-Identifier: GPL-3.0-or-later\n"));
        for line in [
            "symbol: { light: \"qrc:/marks/makers/google.svg\", dark: \"qrc:/marks/makers/google.svg\", aspect: 1 }",
            "wordmark: { light: \"qrc:/marks/makers/redmi.wordmark.svg\", dark: null, aspect: 3.5 }",
            "        \"popos\": {\n            name: \"Pop!_OS\",",
            "symbol: { light: \"qrc:/marks/distros/tux.svg\", dark: \"qrc:/marks/distros/tux.svg\", aspect: 0.84 }",
        ] {
            assert!(qml.contains(line), "{line}\n{qml}");
        }

        let kotlin = render_kotlin(&manifest);
        for line in [
            "symbol = MarkSlot(0.8f, R.drawable.mark_distro_debian, null),",
            "wordmark = MarkSlot(4.25f, R.drawable.mark_distro_popos_wordmark, R.drawable.mark_distro_popos_wordmark_dark),",
            "symbol = MarkSlot(0.84f, R.drawable.mark_distro_tux, R.drawable.mark_distro_tux),",
            "        \"popos\",\n                \"Pop!_OS\",",
        ] {
            assert!(kotlin.contains(line), "{line}\n{kotlin}");
        }
        assert!(!kotlin.contains("google"), "the phone carries no maker");
        assert_eq!(kotlin_text("A \"b\" $c\\"), "\"A \\\"b\\\" \\$c\\\\\"");
    }

    #[test]
    fn tokens_are_short_lowercase_names_listed_once() {
        assert!(with("/makers/0/token", "Google".into()).contains("a token is 1 to 24"));
        assert!(with("/makers/0/token", "x".repeat(25).into()).contains("a token is 1 to 24"));
        assert!(with("/distros/1/token", "pop-os".into()).contains("a token is 1 to 24"));
        assert!(with("/makers/1/token", "google".into()).contains("maker `google` is listed twice"));
        assert!(with("/distros/0/token", "tux".into()).contains("no distribution can be `tux`"));
    }

    #[test]
    fn an_alias_leads_to_one_token_only() {
        assert!(
            with("/makers/1/brands", serde_json::json!(["redmi", "google"]))
                .contains("brand `google` leads to both")
        );
        assert!(
            with("/distros/1/ids", serde_json::json!(["pop", "debian"]))
                .contains("ID `debian` leads to both")
        );
        assert!(
            with("/no_mark_brands/0", "redmi".into()).contains("brand `redmi` is also in no_mark_brands")
        );
        assert!(with("/makers/1/brands/0", "Redmi".into()).contains("\"Redmi\" is not normalised"));
        assert!(with("/makers/1/brands/0", "red mi".into()).contains("is not normalised"));
        assert!(with("/distros/1/ids/0", "Pop".into()).contains("not a lowercase os-release ID"));
        assert!(with("/distros/1/ids", serde_json::json!([])).contains("no os-release ID leads to it"));
        assert!(
            with("/makers/1/brands", serde_json::json!([])).contains("no brand or manufacturer leads to it")
        );
        assert!(with("/no_mark_brands/1", "oneplus".into()).contains("`oneplus` is listed twice"));
    }

    #[test]
    fn every_slot_names_a_file_of_its_own_token_and_a_sane_aspect() {
        assert!(with("/makers/1/wordmark/light", Value::Null).contains("names no file for either theme"));
        assert!(with("/makers/1/wordmark", Value::Null).contains("neither a symbol nor a wordmark"));
        assert!(with("/makers/1/wordmark/aspect", 8.5.into()).contains("aspect 8.5 is outside 0.2 to 8"));
        assert!(with("/distros/0/symbol/aspect", 0.1.into()).contains("aspect 0.1 is outside"));
        assert!(with("/fallback_distro/symbol/aspect", 0.0.into()).contains("`tux`'s symbol: aspect 0"));
        for file in [
            "google.svg",
            "../redmi.svg",
            "redmi.svg.gz",
            "Redmi.svg",
            "redmi..svg",
            "redmi_dark.svg",
            "redmi",
        ] {
            assert!(with("/makers/1/wordmark/light", file.into()).contains("must be named `redmi"), "{file}");
        }
        assert!(with("/makers/1/name", " Redmi".into()).contains("must be plain text"));
        assert!(with("/makers/1/name", "".into()).contains("must be plain text"));
        // A malformed manifest is an error, not a guess.
        let mut json = sample();
        json["makers"][0]["symbol"]["aspect"] = "wide".into();
        assert!(parse(&json).is_err());
        json = sample();
        json["distros"][0]["symbol"]["dark"] = 1.into();
        assert!(parse(&json).is_err());
        json = sample();
        json.as_object_mut().unwrap().remove("fallback_distro");
        assert!(parse(&json).is_err());
    }

    #[test]
    fn a_file_is_named_as_a_whole_word() {
        let text = "| Google | `assets/marks/makers/google.svg` |\nTux: tux.svg.\n";
        assert!(names_file(text, "google.svg"));
        assert!(names_file(text, "tux.svg"));
        assert!(!names_file("xgoogle.svg", "google.svg"));
        assert!(!names_file("google.svgz", "google.svg"));
        assert!(!names_file("redmi.google.svg", "google.svg"));
        assert!(!names_file("", "google.svg"));
        assert_eq!(raster_name("ubuntu.wordmark.dark.svg"), "mark_distro_ubuntu_wordmark_dark");
        assert_eq!(raster_name("tux.svg"), "mark_distro_tux");
    }

    /// A scratch repository holding the sample's files, removed when dropped.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let root = std::env::temp_dir().join(format!("xtask-marks-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for dir in [MAKER_DIR, DISTRO_DIR, RASTER_DIR] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let manifest = parse(&sample()).unwrap();
        let mut credits = String::from("# Trademarks\n");
        for (dir, mark) in manifest
            .makers
            .iter()
            .map(|x| (MAKER_DIR, &x.mark))
            .chain(manifest.distro_marks().map(|mark| (DISTRO_DIR, mark)))
        {
            for file in mark.files() {
                fs::write(root.join(dir).join(file), "<svg/>").unwrap();
                credits.push_str(&format!("| {} | `{dir}/{file}` |\n", mark.name));
                if dir == DISTRO_DIR {
                    fs::write(root.join(RASTER_DIR).join(format!("{}.webp", raster_name(file))), "RIFF")
                        .unwrap();
                }
            }
        }
        fs::write(root.join(RASTER_DIR).join("ic_launcher.webp"), "RIFF").unwrap();
        fs::write(root.join(TRADEMARKS), credits).unwrap();
        Scratch(root)
    }

    #[test]
    fn every_named_file_ships_credited_and_within_its_cap() {
        let manifest = parse(&sample()).unwrap();
        let repo = scratch("files");
        let root = repo.0.as_path();
        assert_eq!(check_files(root, &manifest), Vec::<String>::new());

        fs::remove_file(root.join(MAKER_DIR).join("redmi.wordmark.svg")).unwrap();
        fs::write(root.join(DISTRO_DIR).join("debian.svg"), vec![b' '; 65 * 1024]).unwrap();
        fs::write(root.join(DISTRO_DIR).join("popos.wordmark.dark.png"), vec![b' '; 49 * 1024]).unwrap();
        fs::write(root.join(MAKER_DIR).join("samsung.svg"), "<svg/>").unwrap();
        fs::remove_file(root.join(RASTER_DIR).join("mark_distro_tux.webp")).unwrap();
        fs::write(root.join(RASTER_DIR).join("mark_distro_debian.png"), "PNG").unwrap();
        fs::write(root.join(RASTER_DIR).join("mark_distro_popos_wordmark.webp"), vec![b' '; 25 * 1024])
            .unwrap();
        fs::write(root.join(RASTER_DIR).join("mark_distro_zorin.webp"), "RIFF").unwrap();
        let credits =
            fs::read_to_string(root.join(TRADEMARKS)).unwrap().replace("google.svg", "google-g.svg");
        fs::write(root.join(TRADEMARKS), credits).unwrap();

        let found = check_files(root, &manifest).join("\n");
        for problem in [
            "assets/marks/makers/redmi.wordmark.svg is missing",
            "assets/marks/distros/debian.svg: 65 KB, over the 64 KB cap",
            "assets/marks/distros/popos.wordmark.dark.png: 49 KB, over the 48 KB cap",
            "assets/marks/makers/samsung.svg ships, but",
            "mark_distro_tux.webp (rendered from tux.svg) is missing",
            "mark_distro_debian is there more than once",
            "mark_distro_popos_wordmark.webp: 25 KB, over the 24 KB cap",
            "mark_distro_zorin.webp ships, but",
            "TRADEMARKS.md doesn't name google.svg",
        ] {
            assert!(found.contains(problem), "{problem}\n{found}");
        }
        assert!(!found.contains("ic_launcher"), "{found}");
    }

    #[test]
    fn the_totals_have_caps() {
        let manifest = parse(&sample()).unwrap();
        let repo = scratch("totals");
        let root = repo.0.as_path();
        // Files each within its own cap, past the total's.
        let mut json = sample();
        let distros = json["distros"].as_array_mut().unwrap();
        for i in 0..22 {
            let token = format!("d{i}");
            distros.push(serde_json::json!({ "token": token, "name": token, "ids": [token],
                "symbol": { "light": format!("{token}.svg"), "dark": null, "aspect": 1.0 } }));
            fs::write(root.join(DISTRO_DIR).join(format!("{token}.svg")), vec![b' '; 40 * 1024]).unwrap();
            fs::write(root.join(RASTER_DIR).join(format!("mark_distro_{token}.webp")), vec![b' '; 24 * 1024])
                .unwrap();
        }
        let bigger = parse(&json).unwrap();
        assert_eq!(validate(&bigger), Vec::<String>::new());
        let found = check_files(root, &bigger).join("\n");
        assert!(found.contains("KB in all, over the 600 KB cap"), "{found}");
        assert!(found.contains("KB in all, over the 500 KB cap"), "{found}");
        assert!(!check_files(root, &manifest).is_empty(), "the extra files ship unnamed");
    }
}
