// SPDX-License-Identifier: GPL-3.0-or-later
//! The manifest as it's read: the makers' and distributions' marks, their slots and
//! their names.

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{MAX_ALIAS_LEN, MAX_TOKEN_LEN, RASTER_PREFIX, TUX};

/// One of a mark's two slots: the file for each theme (`None` where that theme
/// has none) and the drawn file's width over height.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Slot {
    pub(super) light: Option<String>,
    pub(super) dark: Option<String>,
    pub(super) aspect: f64,
}

impl Slot {
    pub(super) fn files(&self) -> impl Iterator<Item = &str> {
        let dark = self.dark.as_deref().filter(|d| self.light.as_deref() != Some(*d));
        self.light.as_deref().into_iter().chain(dark)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Mark {
    pub(super) token: String,
    pub(super) name: String,
    pub(super) symbol: Option<Slot>,
    pub(super) wordmark: Option<Slot>,
}

impl Mark {
    pub(super) fn slots(&self) -> impl Iterator<Item = (&'static str, &Slot)> {
        [("symbol", &self.symbol), ("wordmark", &self.wordmark)]
            .into_iter()
            .filter_map(|(name, slot)| slot.as_ref().map(|slot| (name, slot)))
    }

    /// Every file the mark names, once each.
    pub(super) fn files(&self) -> Vec<&str> {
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
pub(super) struct Maker {
    pub(super) mark: Mark,
    pub(super) brands: Vec<String>,
    pub(super) manufacturers: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Distro {
    pub(super) mark: Mark,
    pub(super) ids: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Manifest {
    pub(super) makers: Vec<Maker>,
    pub(super) no_mark_brands: Vec<String>,
    pub(super) distros: Vec<Distro>,
    pub(super) tux: Mark,
}

impl Manifest {
    /// The distributions' marks and Tux's: every file the phone draws.
    pub(super) fn distro_marks(&self) -> impl Iterator<Item = &Mark> {
        self.distros.iter().map(|d| &d.mark).chain([&self.tux])
    }
}

pub(super) fn parse(json: &Value) -> Result<Manifest> {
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

pub(super) fn is_token(token: &str) -> bool {
    (1..=MAX_TOKEN_LEN).contains(&token.len())
        && token.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A brand or manufacturer as the protocol crate normalises them.
pub(super) fn is_maker_alias(alias: &str) -> bool {
    (1..=MAX_ALIAS_LEN).contains(&alias.len())
        && alias.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// An os-release `ID`, lowercased.
pub(super) fn is_distro_id(id: &str) -> bool {
    (1..=MAX_ALIAS_LEN).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

/// `<token>[.<part>…].svg` or `.png`, parts in a-z and 0-9: a file of this
/// token's alone, whose name makes an Android resource name.
pub(super) fn is_file_name(token: &str, file: &str) -> bool {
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
pub(super) fn raster_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{RASTER_PREFIX}{}", stem.replace('.', "_"))
}
