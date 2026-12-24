// SPDX-License-Identifier: MPL-2.0
//! Markdown and code as blocks, spans and coloured tokens for the app to draw.

use g7_agents_render as render;

// ---- Markdown ----

/// One Markdown block of an answer, a thought or a table cell's row: a
/// paragraph, heading, list item, code block, table, rule or alert.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentBlock {
    pub kind: AgentBlockKind,
    /// List nesting, 0 to 16.
    pub depth: u8,
    /// Block-quote nesting.
    pub quote: u8,
    pub marker: AgentMarker,
    /// The visible text; for a code block, its source (what Copy copies).
    pub text: String,
    /// Styled runs over `text`, in UTF-16 units: sorted, never overlapping;
    /// gaps are plain text.
    pub spans: Vec<AgentSpan>,
    /// A code block's language word, lowercased; empty otherwise.
    pub lang: String,
    /// A code block's `lang` is a guess, not the fence's word.
    #[uniffi(default = false)]
    pub lang_guessed: bool,
    /// A code block's coloured lines; empty when it isn't coloured (show
    /// `text` plain).
    pub lines: Vec<AgentCodeLine>,
    pub table: Option<AgentTable>,
    /// The last block of a text that is still arriving.
    pub open: bool,
}

quiet_debug!(AgentBlock { kind, depth, quote, marker, lang_guessed, open });

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentBlockKind {
    Paragraph,
    Heading { level: u8 },
    ListItem,
    Code,
    Table,
    Rule,
    Alert { alert: AgentAlertKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentAlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

/// A list item's marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentMarker {
    None,
    Bullet,
    Number { number: u32 },
    Todo,
    Done,
}

/// A styled run of a block's text, in UTF-16 units.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentSpan {
    pub start: u32,
    pub len: u32,
    pub style: AgentStyle,
    /// A link's target (`http`, `https` or `mailto` only); empty otherwise.
    pub href: String,
}

quiet_debug!(AgentSpan { start, len, style });

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentStyle {
    pub strong: bool,
    pub em: bool,
    pub strike: bool,
    pub code: bool,
    pub link: AgentLink,
    /// The alt text of an image, kept as a link to it: put the image glyph
    /// before it. The image is never loaded.
    pub image: bool,
    /// Inline code that names a file the turn changed: draw it as a path.
    #[uniffi(default = false)]
    pub path: bool,
}

/// A link: `Web` and `Mail` show their target before opening; `Shown`'s
/// text is its target, so it opens at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentLink {
    None,
    Web,
    Mail,
    Shown,
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentTable {
    pub columns: u8,
    pub align: Vec<AgentAlign>,
    /// Row by row; the first row's cells are headers.
    pub cells: Vec<AgentCell>,
    /// Rows left out ("%n more rows").
    pub more_rows: u32,
}

quiet_debug!(AgentTable { columns, more_rows });

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentCell {
    pub text: String,
    pub spans: Vec<AgentSpan>,
    pub header: bool,
}

quiet_debug!(AgentCell { header });

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentAlign {
    None,
    Left,
    Center,
    Right,
}

// ---- Code ----

/// A line of code, its tokens covering it in order.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentCodeLine {
    pub text: String,
    pub toks: Vec<AgentTok>,
}

quiet_debug!(AgentCodeLine { toks });

/// A run of a code line, `len` UTF-16 units long, coloured by its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentTok {
    pub len: u32,
    pub tok_class: AgentTokClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentTokClass {
    Plain,
    Comment,
    Keyword,
    String,
    Number,
    Constant,
    Type,
    Function,
    Variable,
    Operator,
    Punctuation,
    Tag,
    Attribute,
    Inserted,
    Deleted,
    /// The folder part of a path, through its last separator.
    Dir,
    /// A path's file name.
    File,
    /// `:line:col` after a path.
    Pos,
    /// A line of output that reports an error.
    Error,
    /// A line of output that warns.
    Warn,
    /// A line of output that reports a pass.
    Ok,
}

// ---- From the render crate ----

impl From<render::Block> for AgentBlock {
    fn from(b: render::Block) -> Self {
        AgentBlock {
            kind: b.kind.into(),
            depth: b.depth,
            quote: b.quote,
            marker: b.marker.into(),
            text: b.text,
            spans: b.spans.into_iter().map(Into::into).collect(),
            lang: b.lang,
            lang_guessed: b.lang_guessed,
            lines: b.lines.into_iter().map(Into::into).collect(),
            table: b.table.map(Into::into),
            open: b.open,
        }
    }
}

impl From<render::BlockKind> for AgentBlockKind {
    fn from(kind: render::BlockKind) -> Self {
        match kind {
            render::BlockKind::Paragraph => Self::Paragraph,
            render::BlockKind::Heading(level) => Self::Heading { level },
            render::BlockKind::ListItem => Self::ListItem,
            render::BlockKind::Code => Self::Code,
            render::BlockKind::Table => Self::Table,
            render::BlockKind::Rule => Self::Rule,
            render::BlockKind::Alert(alert) => Self::Alert { alert: alert.into() },
        }
    }
}

impl From<render::AlertKind> for AgentAlertKind {
    fn from(kind: render::AlertKind) -> Self {
        match kind {
            render::AlertKind::Note => Self::Note,
            render::AlertKind::Tip => Self::Tip,
            render::AlertKind::Important => Self::Important,
            render::AlertKind::Warning => Self::Warning,
            render::AlertKind::Caution => Self::Caution,
        }
    }
}

impl From<render::Marker> for AgentMarker {
    fn from(marker: render::Marker) -> Self {
        match marker {
            render::Marker::None => Self::None,
            render::Marker::Bullet => Self::Bullet,
            render::Marker::Number(number) => Self::Number { number },
            render::Marker::Todo => Self::Todo,
            render::Marker::Done => Self::Done,
        }
    }
}

impl From<render::Span> for AgentSpan {
    fn from(span: render::Span) -> Self {
        AgentSpan { start: span.start, len: span.len, style: span.style.into(), href: span.href }
    }
}

impl From<render::Style> for AgentStyle {
    fn from(style: render::Style) -> Self {
        AgentStyle {
            strong: style.strong,
            em: style.em,
            strike: style.strike,
            code: style.code,
            link: match style.link {
                render::Link::None => AgentLink::None,
                render::Link::Web => AgentLink::Web,
                render::Link::Mail => AgentLink::Mail,
                render::Link::Shown => AgentLink::Shown,
            },
            image: style.image,
            path: style.path,
        }
    }
}

impl From<render::Table> for AgentTable {
    fn from(table: render::Table) -> Self {
        AgentTable {
            columns: table.columns,
            align: table
                .align
                .into_iter()
                .map(|align| match align {
                    render::Align::None => AgentAlign::None,
                    render::Align::Left => AgentAlign::Left,
                    render::Align::Center => AgentAlign::Center,
                    render::Align::Right => AgentAlign::Right,
                })
                .collect(),
            cells: table
                .cells
                .into_iter()
                .map(|cell| AgentCell {
                    text: cell.text,
                    spans: cell.spans.into_iter().map(Into::into).collect(),
                    header: cell.header,
                })
                .collect(),
            more_rows: table.more_rows,
        }
    }
}

impl From<render::CodeLine> for AgentCodeLine {
    fn from(line: render::CodeLine) -> Self {
        AgentCodeLine { text: line.text, toks: line.toks.into_iter().map(Into::into).collect() }
    }
}

impl From<render::Tok> for AgentTok {
    fn from(tok: render::Tok) -> Self {
        AgentTok { len: tok.len, tok_class: tok.class.into() }
    }
}

impl From<render::TokClass> for AgentTokClass {
    fn from(class: render::TokClass) -> Self {
        use render::TokClass as T;
        match class {
            T::Plain => Self::Plain,
            T::Comment => Self::Comment,
            T::Keyword => Self::Keyword,
            T::String => Self::String,
            T::Number => Self::Number,
            T::Constant => Self::Constant,
            T::Type => Self::Type,
            T::Function => Self::Function,
            T::Variable => Self::Variable,
            T::Operator => Self::Operator,
            T::Punctuation => Self::Punctuation,
            T::Tag => Self::Tag,
            T::Attribute => Self::Attribute,
            T::Inserted => Self::Inserted,
            T::Deleted => Self::Deleted,
            T::Dir => Self::Dir,
            T::File => Self::File,
            T::Pos => Self::Pos,
            T::Error => Self::Error,
            T::Warn => Self::Warn,
            T::Ok => Self::Ok,
        }
    }
}

/// An answer's Markdown as words to read aloud: at most `max_chars`
/// UTF-16 units (Kotlin `Char`s; at most 4,000), cut after the last
/// sentence that fits, or else after the last word that fits, with "…".
/// Code blocks, tables and struck-out text say nothing; a link says its
/// text. Empty when nothing in it is words.
#[uniffi::export]
pub fn agent_speakable(text: String, max_chars: u32) -> String {
    render::speakable(&text, max_chars)
}
