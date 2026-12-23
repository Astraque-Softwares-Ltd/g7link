// SPDX-License-Identifier: MPL-2.0
//! Markdown into a flat list of blocks with inline spans.
//!
//! The parser is pulldown-cmark with tables, strikethrough, task lists and
//! GFM alerts on, and nothing else. Nothing in the output can load or run
//! anything: HTML is shown as text, images become their alt text, and links
//! survive only with an `http`, `https` or `mailto` target.
//!
//! Reference-style links (`[text][label]`, `[text]`) are shown as written,
//! never resolved: a definition later in a message would otherwise change a
//! block that has already been shown as final while the message streams.

mod builder;

use pulldown_cmark::{Alignment, BlockQuoteKind, HeadingLevel, LinkType, Options, Parser};
use serde::{Deserialize, Serialize};

use std::collections::HashSet;

use crate::bounds::{MAX_BLOCKS, MAX_HREF_BYTES, MAX_PATH_HINTS, MAX_SRC_BYTES, clean, cut_bytes, units32};
use crate::detect::guess;
use crate::highlight::{CodeLine, highlight};
use builder::Builder;

/// A parsed Markdown text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// The text was too complex (more than `MAX_BLOCKS` blocks) and is the
    /// single paragraph in `blocks`, with no spans.
    #[serde(default, skip_serializing_if = "is_false")]
    pub plain: bool,
}

/// One paragraph, heading, list item, code block, table or rule.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Block {
    pub kind: BlockKind,
    /// List nesting, `0..=MAX_DEPTH`.
    #[serde(skip_serializing_if = "is_zero")]
    pub depth: u8,
    /// Block-quote nesting, `0..=MAX_DEPTH`.
    #[serde(skip_serializing_if = "is_zero")]
    pub quote: u8,
    /// For `ListItem`: the bullet, number or check box; `None` on an item's
    /// later paragraphs.
    #[serde(skip_serializing_if = "Marker::is_none")]
    pub marker: Marker,
    /// Paragraph, heading, list item, alert: the visible text. Code: the source.
    pub text: String,
    /// Over `text`, in UTF-16 units: sorted, non-overlapping; gaps are plain.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
    /// Code: the fence's language word, lowercased, at most 32 bytes; or,
    /// for a block that names none, the word [`crate::guess`] found.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lang: String,
    /// Code: `lang` is a guess, not the fence's word.
    #[serde(skip_serializing_if = "is_false")]
    pub lang_guessed: bool,
    /// Code: the coloured lines; empty when not highlighted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<CodeLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<Table>,
    /// Part of a text that is still arriving: it may still change.
    #[serde(skip_serializing_if = "is_false")]
    pub open: bool,
}

impl std::fmt::Debug for Block {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Block")
            .field("kind", &self.kind)
            .field("depth", &self.depth)
            .field("quote", &self.quote)
            .field("marker", &self.marker)
            .field("text_bytes", &self.text.len())
            .field("spans", &self.spans.len())
            .field("lines", &self.lines.len())
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    #[default]
    Paragraph,
    /// Level 1 to 6.
    Heading(u8),
    ListItem,
    Code,
    Table,
    Rule,
    Alert(AlertKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Marker {
    #[default]
    None,
    Bullet,
    Number(u32),
    Todo,
    Done,
}

impl Marker {
    pub fn is_none(&self) -> bool {
        matches!(self, Marker::None)
    }
}

/// A styled stretch of a block's text, in UTF-16 units.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Span {
    pub start: u32,
    pub len: u32,
    pub style: Style,
    /// The link's target; empty unless `style.link` is not `None`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub href: String,
}

impl std::fmt::Debug for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Span")
            .field("start", &self.start)
            .field("len", &self.len)
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    #[serde(skip_serializing_if = "is_false")]
    pub strong: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub em: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub strike: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub code: bool,
    #[serde(skip_serializing_if = "Link::is_none")]
    pub link: Link,
    /// The alt text of an image that is a link (never loaded).
    #[serde(skip_serializing_if = "is_false")]
    pub image: bool,
    /// Inline code that names a file the turn changed (its whole path, or
    /// the end of it after a `/`): the client draws it as a path.
    #[serde(skip_serializing_if = "is_false")]
    pub path: bool,
}

impl Style {
    fn is_plain(&self) -> bool {
        *self == Style::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    #[default]
    None,
    /// `http` or `https`; the client shows the target before opening it.
    Web,
    /// `mailto`; the client shows the target before opening it.
    Mail,
    /// The visible text is the target itself.
    Shown,
}

impl Link {
    pub fn is_none(&self) -> bool {
        matches!(self, Link::None)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub columns: u8,
    pub align: Vec<Align>,
    /// Row-major; the header row first. Every row has `columns` cells.
    pub cells: Vec<Cell>,
    /// Body rows past `MAX_TABLE_ROWS`, not included in `cells`.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_rows: u32,
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
    #[serde(skip_serializing_if = "is_false")]
    pub header: bool,
}

impl std::fmt::Debug for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cell")
            .field("text_bytes", &self.text.len())
            .field("spans", &self.spans)
            .field("header", &self.header)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}

pub(crate) fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    *n == T::default()
}

/// Parses `src` (cut to `MAX_SRC_BYTES`, cleaned) into blocks, with code
/// blocks highlighted.
pub fn markdown(src: &str) -> Doc {
    markdown_with(src, Hints::default())
}

/// What a text's surroundings say about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hints<'a> {
    /// The extension of a file the same turn edited or read last: a code
    /// block that names no language and could be two is taken as this one's.
    pub ext: Option<&'a str>,
    /// The files the turn changed: inline code naming one is marked `path`.
    pub paths: &'a [&'a str],
}

/// [`markdown`] with what the text's surroundings say.
pub fn markdown_with(src: &str, hints: Hints<'_>) -> Doc {
    let src = clean(cut_bytes(src, MAX_SRC_BYTES));
    let mut parsed = parse(&src);
    finish(&mut parsed.blocks, hints);
    Doc { blocks: parsed.blocks, plain: parsed.plain }
}

/// What a parse leaves to the hints: colours code ([`fill_code`]) and
/// marks inline code that names a file ([`mark_paths`]).
pub(crate) fn finish(blocks: &mut [Block], hints: Hints<'_>) {
    fill_code(blocks, hints);
    mark_paths(blocks, hints.paths);
}

/// Marks inline code whose text is one of `paths` or ends one after a `/`.
pub(crate) fn mark_paths(blocks: &mut [Block], paths: &[&str]) {
    if paths.is_empty() {
        return;
    }
    let mut names: HashSet<&str> = HashSet::new();
    for path in paths.iter().take(MAX_PATH_HINTS) {
        names.insert(path);
        names.extend(path.match_indices('/').map(|(i, _)| &path[i + 1..]).filter(|s| !s.is_empty()));
    }
    let mark = |text: &str, spans: &mut [Span]| {
        if !spans.iter().any(|s| s.style.code) {
            return;
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        for span in spans.iter_mut().filter(|s| s.style.code) {
            let (start, end) = (span.start as usize, span.start.saturating_add(span.len) as usize);
            if let Some(piece) = units.get(start..end) {
                span.style.path = names.contains(String::from_utf16_lossy(piece).as_str());
            }
        }
    };
    for block in blocks.iter_mut() {
        mark(&block.text, &mut block.spans);
        if let Some(table) = block.table.as_mut() {
            for cell in &mut table.cells {
                mark(&cell.text, &mut cell.spans);
            }
        }
    }
}

/// Colours the code blocks that are not open and not coloured yet, first
/// guessing the language of one that names none.
pub(crate) fn fill_code(blocks: &mut [Block], hints: Hints<'_>) {
    for b in blocks.iter_mut().filter(|b| b.kind == BlockKind::Code && !b.open && b.lines.is_empty()) {
        if b.lang.is_empty()
            && let Some(word) = guess(&b.text, hints.ext)
        {
            word.clone_into(&mut b.lang);
            b.lang_guessed = true;
        }
        b.lines = highlight(&b.lang, &b.text);
    }
}

/// The blocks of `src`, which must already be cut and cleaned, with the
/// source offsets each block starts and ends at (the end of a list item's
/// marker block is the end of the whole item).
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    pub blocks: Vec<Block>,
    pub starts: Vec<usize>,
    pub ends: Vec<usize>,
    pub plain: bool,
}

/// `src` as one plain paragraph: the fallback past `MAX_BLOCKS`.
pub(crate) fn plain_doc(src: &str) -> Parsed {
    Parsed {
        blocks: vec![Block { text: src.to_owned(), ..Block::default() }],
        starts: vec![0],
        ends: vec![src.len()],
        plain: true,
    }
}

pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_GFM
}

/// Parses already cut and cleaned text; code is not coloured ([`fill_code`]
/// does that).
pub(crate) fn parse(src: &str) -> Parsed {
    let mut b = Builder::new(src);
    for (event, range) in Parser::new_ext(src, options()).into_offset_iter() {
        b.event(event, range.start, range.end);
        if b.blocks.len() > MAX_BLOCKS {
            return plain_doc(src);
        }
    }
    b.finish_inline();
    if b.blocks.len() > MAX_BLOCKS {
        return plain_doc(src);
    }
    Parsed { blocks: b.blocks, starts: b.starts, ends: b.ends, plain: false }
}

/// Drops spans that would reach past the text (cannot happen for spans
/// built here; kept as a guard for the bound the clients rely on).
fn clip_spans(spans: Vec<Span>, text: &str) -> Vec<Span> {
    let total = units32(text);
    spans.into_iter().filter(|s| s.len > 0 && s.start.saturating_add(s.len) <= total).collect()
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn alert_kind(kind: BlockQuoteKind) -> AlertKind {
    match kind {
        BlockQuoteKind::Note => AlertKind::Note,
        BlockQuoteKind::Tip => AlertKind::Tip,
        BlockQuoteKind::Important => AlertKind::Important,
        BlockQuoteKind::Warning => AlertKind::Warning,
        BlockQuoteKind::Caution => AlertKind::Caution,
    }
}

fn align(a: Alignment) -> Align {
    match a {
        Alignment::None => Align::None,
        Alignment::Left => Align::Left,
        Alignment::Center => Align::Center,
        Alignment::Right => Align::Right,
    }
}

/// The language word of a fence's info string: its first word, lowercased,
/// at most 32 bytes. The rest (often a file name) is dropped.
pub(crate) fn lang_word(info: &str) -> String {
    let info = clean(info);
    let word = info.split_whitespace().next().unwrap_or_default();
    cut_bytes(&word.to_lowercase(), 32).to_owned()
}

/// The link a destination is allowed to be, and its target.
pub(crate) fn link_target(link_type: LinkType, dest: &str) -> (Link, String) {
    let dest = clean(dest);
    let dest = dest.trim();
    let href = if matches!(link_type, LinkType::Email) { format!("mailto:{dest}") } else { dest.to_owned() };
    if href.len() > MAX_HREF_BYTES {
        return (Link::None, String::new());
    }
    match scheme(&href) {
        Some("http" | "https") => (Link::Web, href),
        Some("mailto") => (Link::Mail, href),
        _ => (Link::None, String::new()),
    }
}

/// The scheme of `href`, lowercased, when it is one we know.
fn scheme(href: &str) -> Option<&'static str> {
    let colon = href.find(':')?;
    let s = href.get(..colon)?;
    ["https", "http", "mailto"].into_iter().find(|k| s.eq_ignore_ascii_case(k))
}

/// Whether a link's visible text is its target, with or without the scheme.
pub(crate) fn shows_target(visible: &str, href: &str) -> bool {
    if visible.is_empty() {
        return false;
    }
    if visible == href {
        return true;
    }
    let Some(colon) = href.find(':') else { return false };
    let rest = &href[colon + 1..];
    visible == rest || visible == rest.trim_start_matches('/')
}

#[cfg(test)]
mod tests;
