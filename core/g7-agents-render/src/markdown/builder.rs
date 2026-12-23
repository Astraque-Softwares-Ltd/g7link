// SPDX-License-Identifier: MPL-2.0
//! Builds blocks from the parser's events.

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Tag, TagEnd};

use super::{
    AlertKind, Align, Block, BlockKind, Cell, Link, Marker, Span, Style, Table, alert_kind, align,
    clip_spans, heading_level, lang_word, link_target, shows_target,
};
use crate::bounds::{MAX_DEPTH, MAX_SPANS_PER_BLOCK, MAX_TABLE_COLS, MAX_TABLE_ROWS, clean, sat32, units32};

/// Text with spans, being built for a block or a table cell.
#[derive(Default)]
struct Inline {
    text: String,
    units: u32,
    spans: Vec<Span>,
}

impl Inline {
    fn push(&mut self, s: &str, style: Style, href: &str) {
        if s.is_empty() {
            return;
        }
        let len = units32(s);
        if !style.is_plain() {
            match self.spans.last_mut() {
                Some(last)
                    if last.style == style
                        && last.href == href
                        && last.start.saturating_add(last.len) == self.units =>
                {
                    last.len = last.len.saturating_add(len);
                }
                _ => self.spans.push(Span { start: self.units, len, style, href: href.to_owned() }),
            }
        }
        self.text.push_str(s);
        self.units = self.units.saturating_add(len);
    }

    fn into_parts(self) -> (String, Vec<Span>) {
        let spans = if self.spans.len() > MAX_SPANS_PER_BLOCK { Vec::new() } else { self.spans };
        (self.text, spans)
    }
}

/// A link or image being read.
struct LinkFrame {
    /// The link this frame applies; `None` when it is not a link we keep.
    kind: Link,
    href: String,
    /// Whether this frame decides the link (false: it inherits an outer one).
    own: bool,
    /// Where its visible text starts in the inline text, and its first span.
    text_start: usize,
    span_start: usize,
    /// Reference-style links are shown as written: text appended at the end.
    suffix: Option<String>,
    /// Inside an image: its alt text, marked so a client can show a glyph.
    image: bool,
}

struct ListFrame {
    next: Option<u64>,
}

struct ItemFrame {
    marker: Marker,
    /// Whether the item has produced a block yet.
    started: bool,
    start: usize,
    end: usize,
}

struct QuoteFrame {
    alert: Option<AlertKind>,
    /// Whether a block has been produced inside it yet.
    started: bool,
    start: usize,
    end: usize,
}

pub(super) enum InlineKind {
    Paragraph,
    Heading(u8),
    ListItem,
}

pub(super) struct OpenInline {
    pub(super) kind: InlineKind,
    pub(super) marker: Marker,
    pub(super) start: usize,
    inline: Inline,
}

pub(super) struct CodeBuild {
    pub(super) lang: String,
    pub(super) text: String,
    pub(super) start: usize,
}

pub(super) struct TableBuild {
    pub(super) columns: usize,
    pub(super) align: Vec<Align>,
    pub(super) cells: Vec<Cell>,
    row: Vec<Cell>,
    pub(super) header: bool,
    body_rows: usize,
    more_rows: usize,
    cell: Option<Inline>,
    pub(super) start: usize,
}

pub(super) struct Builder<'s> {
    src: &'s str,
    pub(super) blocks: Vec<Block>,
    pub(super) starts: Vec<usize>,
    pub(super) ends: Vec<usize>,
    /// Where a block finished now ends: the current event's end, or its
    /// start when it is a new element that closes the one before.
    cur_end: usize,
    quotes: Vec<QuoteFrame>,
    lists: Vec<ListFrame>,
    items: Vec<ItemFrame>,
    pub(super) strong: u32,
    em: u32,
    strike: u32,
    links: Vec<LinkFrame>,
    pub(super) open: Option<OpenInline>,
    pub(super) code: Option<CodeBuild>,
    pub(super) table: Option<TableBuild>,
    /// Inside a table too wide to keep: events are skipped until its end.
    skip_table: Option<usize>,
    html_block: bool,
}

impl<'s> Builder<'s> {
    pub(super) fn new(src: &'s str) -> Self {
        Builder {
            src,
            blocks: Vec::new(),
            starts: Vec::new(),
            ends: Vec::new(),
            cur_end: 0,
            quotes: Vec::new(),
            lists: Vec::new(),
            items: Vec::new(),
            strong: 0,
            em: 0,
            strike: 0,
            links: Vec::new(),
            open: None,
            code: None,
            table: None,
            skip_table: None,
            html_block: false,
        }
    }

    pub(super) fn depth(&self) -> u8 {
        u8::try_from(self.lists.len().saturating_sub(1)).unwrap_or(u8::MAX).min(MAX_DEPTH)
    }

    pub(super) fn quote(&self) -> u8 {
        u8::try_from(self.quotes.len()).unwrap_or(u8::MAX).min(MAX_DEPTH)
    }

    pub(super) fn style(&self, code: bool) -> (Style, String) {
        let (link, href, image) = match self.links.last() {
            Some(f) => (f.kind, f.href.clone(), f.image),
            None => (Link::None, String::new(), false),
        };
        let image = image && !link.is_none();
        let style = Style {
            strong: self.strong > 0,
            em: self.em > 0,
            strike: self.strike > 0,
            code,
            link,
            image,
            path: false,
        };
        (style, href)
    }

    /// Adds a finished block, applying a pending alert and list marker.
    fn push_block(&mut self, mut block: Block, start: usize) {
        block.depth = if matches!(block.kind, BlockKind::ListItem) || !self.items.is_empty() {
            self.depth()
        } else {
            0
        };
        block.quote = self.quote();
        let pending: Vec<(Option<AlertKind>, (usize, usize), u8)> = self
            .quotes
            .iter_mut()
            .enumerate()
            .filter(|(_, q)| !q.started)
            .map(|(i, q)| {
                q.started = true;
                (q.alert, (q.start, q.end), u8::try_from(i + 1).unwrap_or(u8::MAX).min(MAX_DEPTH))
            })
            .collect();
        let alerts: Vec<_> = pending.into_iter().filter(|(a, _, _)| a.is_some()).collect();
        for (n, (alert, (qstart, qend), quote)) in alerts.iter().enumerate() {
            let Some(kind) = alert else { continue };
            let last = n + 1 == alerts.len();
            if last && matches!(block.kind, BlockKind::Paragraph) && block.marker.is_none() {
                block.kind = BlockKind::Alert(*kind);
            } else {
                self.blocks.push(Block {
                    kind: BlockKind::Alert(*kind),
                    depth: block.depth,
                    quote: *quote,
                    ..Block::default()
                });
                self.starts.push(*qstart);
                self.ends.push((*qend).max(self.cur_end));
            }
        }
        if let Some(item) = self.items.last_mut()
            && !item.started
        {
            item.started = true;
            if matches!(block.kind, BlockKind::ListItem) {
                block.marker = item.marker;
            } else {
                let marker = item.marker;
                let (start, end) = (item.start, item.end.max(self.cur_end));
                self.blocks.push(Block {
                    kind: BlockKind::ListItem,
                    depth: block.depth,
                    quote: block.quote,
                    marker,
                    ..Block::default()
                });
                self.starts.push(start);
                self.ends.push(end);
            }
        }
        self.blocks.push(block);
        self.starts.push(start);
        self.ends.push(self.cur_end.max(start));
    }

    fn open_inline(&mut self, kind: InlineKind, start: usize) {
        self.finish_inline();
        self.open = Some(OpenInline { kind, marker: Marker::None, start, inline: Inline::default() });
    }

    /// Where inline content goes: the open table cell, else the open block,
    /// opened on demand (tight list items have no paragraph events).
    fn inline_target(&mut self, at: usize) -> &mut Inline {
        let Builder { table, open, items, .. } = self;
        if let Some(TableBuild { cell: Some(cell), .. }) = table {
            return cell;
        }
        let open = open.get_or_insert_with(|| {
            let kind = if items.is_empty() { InlineKind::Paragraph } else { InlineKind::ListItem };
            let start = match items.last() {
                Some(item) if !item.started => item.start,
                _ => at,
            };
            OpenInline { kind, marker: Marker::None, start, inline: Inline::default() }
        });
        &mut open.inline
    }

    /// Character references (`&#x202e;`) decode after the input was
    /// cleaned, so what the parser hands back is cleaned again.
    fn push_text(&mut self, s: &str, code: bool, at: usize) {
        let (style, href) = self.style(code);
        let s = clean(s);
        self.inline_target(at).push(&s, style, &href);
    }

    pub(super) fn finish_inline(&mut self) {
        let Some(open) = self.open.take() else { return };
        // A link left open (cannot happen with a well-formed event stream).
        self.links.clear();
        let (mut text, spans) = open.inline.into_parts();
        let kind = match open.kind {
            InlineKind::Paragraph => BlockKind::Paragraph,
            InlineKind::Heading(level) => BlockKind::Heading(level),
            InlineKind::ListItem => BlockKind::ListItem,
        };
        if self.html_block {
            while text.ends_with('\n') {
                text.pop();
            }
        }
        let spans = clip_spans(spans, &text);
        self.push_block(Block { kind, marker: open.marker, text, spans, ..Block::default() }, open.start);
    }

    pub(super) fn event(&mut self, event: Event<'_>, start: usize, end: usize) {
        self.cur_end = if matches!(event, Event::Start(_)) { start } else { end };
        if let Some(table_start) = self.skip_table {
            if matches!(event, Event::End(TagEnd::Table)) {
                self.skip_table = None;
                let mut text = self.src.get(table_start..end).unwrap_or_default().to_owned();
                while text.ends_with('\n') {
                    text.pop();
                }
                self.push_block(Block { kind: BlockKind::Code, text, ..Block::default() }, table_start);
            }
            return;
        }
        if let Some(code) = self.code.as_mut() {
            match event {
                Event::Text(t) => code.text.push_str(&clean(&t)),
                Event::End(TagEnd::CodeBlock) => self.finish_code(),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag, start, end),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.push_text(&t, false, start),
            Event::Code(t) => self.push_text(&t, true, start),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.push_text(&t, false, start),
            Event::Html(t) | Event::InlineHtml(t) => self.push_text(&t, false, start),
            Event::FootnoteReference(t) => {
                let s = format!("[^{t}]");
                self.push_text(&s, false, start)
            }
            Event::SoftBreak => self.push_text(" ", false, start),
            Event::HardBreak => self.push_text("\n", false, start),
            Event::Rule => {
                self.finish_inline();
                self.push_block(Block { kind: BlockKind::Rule, ..Block::default() }, start);
            }
            Event::TaskListMarker(done) => {
                let marker = if done { Marker::Done } else { Marker::Todo };
                if let Some(item) = self.items.last_mut() {
                    item.marker = marker;
                }
            }
        }
    }

    /// `start..end` is the whole element's source.
    pub(super) fn start(&mut self, tag: Tag<'_>, start: usize, end: usize) {
        match tag {
            Tag::Paragraph => {
                let kind = if self.items.is_empty() { InlineKind::Paragraph } else { InlineKind::ListItem };
                let start = match self.items.last() {
                    Some(item) if !item.started => item.start,
                    _ => start,
                };
                self.open_inline(kind, start);
            }
            Tag::Heading { level, .. } => self.open_inline(InlineKind::Heading(heading_level(level)), start),
            Tag::BlockQuote(kind) => {
                self.finish_inline();
                self.quotes.push(QuoteFrame { alert: kind.map(alert_kind), started: false, start, end });
            }
            Tag::CodeBlock(kind) => {
                self.finish_inline();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => lang_word(&info),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some(CodeBuild { lang, text: String::new(), start });
            }
            Tag::HtmlBlock => {
                self.open_inline(InlineKind::Paragraph, start);
                self.html_block = true;
            }
            Tag::List(first) => {
                self.finish_inline();
                self.lists.push(ListFrame { next: first });
            }
            Tag::Item => {
                self.finish_inline();
                let marker = match self.lists.last_mut() {
                    Some(ListFrame { next: Some(n) }) => {
                        let m = Marker::Number(u32::try_from(*n).unwrap_or(u32::MAX));
                        *n = n.saturating_add(1);
                        m
                    }
                    _ => Marker::Bullet,
                };
                self.items.push(ItemFrame { marker, started: false, start, end });
            }
            Tag::Table(aligns) => {
                self.finish_inline();
                if aligns.len() > MAX_TABLE_COLS {
                    self.skip_table = Some(start);
                    return;
                }
                self.table = Some(TableBuild {
                    columns: aligns.len(),
                    align: aligns.iter().map(|a| align(*a)).collect(),
                    cells: Vec::new(),
                    row: Vec::new(),
                    header: false,
                    body_rows: 0,
                    more_rows: 0,
                    cell: None,
                    start,
                });
            }
            Tag::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.header = true;
                    t.row.clear();
                }
            }
            Tag::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    t.header = false;
                    t.row.clear();
                }
            }
            Tag::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    t.cell = Some(Inline::default());
                }
            }
            Tag::Emphasis => self.em += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { link_type, dest_url, id, .. } => {
                self.start_link(link_type, &dest_url, &id, false, start)
            }
            Tag::Image { link_type, dest_url, id, .. } => {
                self.start_link(link_type, &dest_url, &id, true, start)
            }
            Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::MetadataBlock(_) => self.finish_inline(),
            Tag::Superscript | Tag::Subscript => {}
        }
    }

    pub(super) fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.finish_inline(),
            TagEnd::HtmlBlock => {
                self.finish_inline();
                self.html_block = false;
            }
            TagEnd::BlockQuote(_) => {
                self.finish_inline();
                if let Some(q) = self.quotes.last()
                    && !q.started
                    && q.alert.is_some()
                {
                    let start = q.start;
                    self.push_block(Block::default(), start);
                }
                self.quotes.pop();
            }
            TagEnd::CodeBlock => self.finish_code(),
            TagEnd::List(_) => {
                self.finish_inline();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.finish_inline();
                if let Some(item) = self.items.last()
                    && !item.started
                {
                    let start = item.start;
                    self.push_block(Block { kind: BlockKind::ListItem, ..Block::default() }, start);
                }
                self.items.pop();
            }
            TagEnd::Table => self.finish_table(),
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    let mut row = std::mem::take(&mut t.row);
                    row.resize_with(t.columns, Cell::default);
                    for cell in &mut row {
                        cell.header = t.header;
                    }
                    if t.header {
                        t.cells.extend(row);
                    } else if t.body_rows < MAX_TABLE_ROWS {
                        t.body_rows += 1;
                        t.cells.extend(row);
                    } else {
                        t.more_rows += 1;
                    }
                    t.header = false;
                }
            }
            TagEnd::TableCell => {
                if let Some(t) = self.table.as_mut()
                    && let Some(inline) = t.cell.take()
                {
                    let (text, spans) = inline.into_parts();
                    let spans = clip_spans(spans, &text);
                    t.row.push(Cell { text, spans, header: false });
                }
            }
            TagEnd::Emphasis => self.em = self.em.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => self.end_link(),
            TagEnd::FootnoteDefinition
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::MetadataBlock(_) => self.finish_inline(),
            TagEnd::Superscript | TagEnd::Subscript => {}
        }
    }

    fn start_link(&mut self, link_type: LinkType, dest: &str, id: &str, image: bool, at: usize) {
        let (text_start, span_start) = {
            let target = self.inline_target(at);
            (target.text.len(), target.spans.len())
        };
        let reference = matches!(
            link_type,
            LinkType::Reference
                | LinkType::ReferenceUnknown
                | LinkType::Collapsed
                | LinkType::CollapsedUnknown
                | LinkType::Shortcut
                | LinkType::ShortcutUnknown
        );
        if reference {
            let suffix = match link_type {
                LinkType::Reference | LinkType::ReferenceUnknown => format!("][{id}]"),
                LinkType::Collapsed | LinkType::CollapsedUnknown => "][]".to_owned(),
                _ => "]".to_owned(),
            };
            let prefix = if image { "![" } else { "[" };
            self.push_text(prefix, false, at);
            let (kind, href) = match self.links.last() {
                Some(f) => (f.kind, f.href.clone()),
                None => (Link::None, String::new()),
            };
            self.links.push(LinkFrame {
                kind,
                href,
                own: false,
                text_start,
                span_start,
                suffix: Some(suffix),
                image: false,
            });
            return;
        }
        let outer =
            self.links.last().filter(|f| !f.kind.is_none()).map(|f| (f.kind, f.href.clone(), f.image));
        let frame = match outer {
            // An image inside a link keeps the outer link.
            Some((kind, href, outer_image)) => LinkFrame {
                kind,
                href,
                own: false,
                text_start,
                span_start,
                suffix: None,
                image: image || outer_image,
            },
            None => {
                let (kind, href) = link_target(link_type, dest);
                LinkFrame { kind, href, own: true, text_start, span_start, suffix: None, image }
            }
        };
        self.links.push(frame);
    }

    fn end_link(&mut self) {
        let Some(frame) = self.links.pop() else { return };
        if let Some(suffix) = frame.suffix {
            self.push_text(&suffix, false, 0);
            return;
        }
        if !frame.own || frame.kind.is_none() {
            return;
        }
        let target = self.inline_target(0);
        let visible = target.text.get(frame.text_start..).unwrap_or_default().trim();
        if shows_target(visible, &frame.href) {
            for span in target.spans.iter_mut().skip(frame.span_start) {
                if span.href == frame.href {
                    span.style.link = Link::Shown;
                }
            }
        }
    }

    fn finish_code(&mut self) {
        let Some(code) = self.code.take() else { return };
        let mut text = code.text;
        if text.ends_with('\n') {
            text.pop();
        }
        self.push_block(
            Block { kind: BlockKind::Code, text, lang: code.lang, ..Block::default() },
            code.start,
        );
    }

    fn finish_table(&mut self) {
        let Some(t) = self.table.take() else { return };
        let table = Table {
            columns: u8::try_from(t.columns).unwrap_or(u8::MAX),
            align: t.align,
            cells: t.cells,
            more_rows: sat32(t.more_rows),
        };
        self.push_block(Block { kind: BlockKind::Table, table: Some(table), ..Block::default() }, t.start);
    }
}
