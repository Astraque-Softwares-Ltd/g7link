// SPDX-License-Identifier: GPL-3.0-or-later
//! The rows' markup: escaped text with G7's own tags, in the page's colours.

use std::collections::{HashMap, HashSet};

use g7_agents_render::{
    Block, CodeLine, DiffDoc, DiffKind, DiffNote, Link, Span, Tok, TokClass, bounds::is_stripped_char,
};
use serde_json::{Value, json};

use super::{LinkRef, MAX_LINKS};

// ---- Markup ----

/// Colours for code, as the page's palette gives them (`#rrggbb`), by token
/// class, with each class's style; the colour of inline code; and the
/// grounds of a diff's changed words. Empty: plain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CodePalette {
    classes: HashMap<TokClass, String>,
    italic: HashSet<TokClass>,
    bold: HashSet<TokClass>,
    inline: String,
    add: String,
    del: String,
    add_word: String,
    del_word: String,
}

const CLASS_NAMES: [(TokClass, &str); 21] = [
    (TokClass::Plain, "plain"),
    (TokClass::Comment, "comment"),
    (TokClass::Keyword, "keyword"),
    (TokClass::String, "string"),
    (TokClass::Number, "number"),
    (TokClass::Constant, "constant"),
    (TokClass::Type, "type"),
    (TokClass::Function, "function"),
    (TokClass::Variable, "variable"),
    (TokClass::Operator, "operator"),
    (TokClass::Punctuation, "punctuation"),
    (TokClass::Tag, "tag"),
    (TokClass::Attribute, "attribute"),
    (TokClass::Inserted, "inserted"),
    (TokClass::Deleted, "deleted"),
    (TokClass::Dir, "dir"),
    (TokClass::File, "file"),
    (TokClass::Pos, "pos"),
    (TokClass::Error, "error"),
    (TokClass::Warn, "warn"),
    (TokClass::Ok, "ok"),
];

/// `#rgb`, `#rrggbb` or `#aarrggbb`, the forms QML's `color` prints.
pub(super) fn is_colour(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl CodePalette {
    /// From the page's JSON (`{ "keyword": "#…", …, "inline": "#…",
    /// "add": "#…", "del": "#…", "addWord": "#…", "delWord": "#…",
    /// "styles": { "comment": "italic", "keyword": "semibold" } }`); a value
    /// that isn't a colour, or a style it doesn't know, is left out.
    pub(crate) fn from_json(json: &str) -> Self {
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(json) else { return Self::default() };
        let colour = |name: &str| {
            map.get(name)
                .and_then(Value::as_str)
                .filter(|c| is_colour(c))
                .map(str::to_owned)
                .unwrap_or_default()
        };
        let classes = CLASS_NAMES
            .iter()
            .filter_map(|(class, name)| Some((*class, colour(name))).filter(|(_, c)| !c.is_empty()))
            .collect();
        let styled = |style: &str| -> HashSet<TokClass> {
            let Some(Value::Object(styles)) = map.get("styles") else { return HashSet::new() };
            CLASS_NAMES
                .iter()
                .filter(|(_, name)| styles.get(*name).and_then(Value::as_str) == Some(style))
                .map(|(class, _)| *class)
                .collect()
        };
        Self {
            classes,
            italic: styled("italic"),
            bold: styled("semibold"),
            inline: colour("inline"),
            add: colour("add"),
            del: colour("del"),
            add_word: colour("addWord"),
            del_word: colour("delWord"),
        }
    }

    pub(super) fn of(&self, class: TokClass) -> Option<&str> {
        self.classes.get(&class).map(String::as_str)
    }
}

/// Appends `c` escaped for `Text.StyledText`. In code, spaces and tabs keep
/// their width. Control characters are dropped.
fn push_escaped(out: &mut String, c: char, code: bool) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\n' => out.push_str("<br>"),
        ' ' if code => out.push_str("&nbsp;"),
        '\t' if code => out.push_str("&nbsp;&nbsp;&nbsp;&nbsp;"),
        '\t' => out.push(' '),
        c if is_stripped_char(c) => {}
        c => out.push(c),
    }
}

/// Agent text for one line of the page (a question, an option): every
/// character escaped, `inline code` coloured as an answer's is, and nothing
/// else read as Markdown. Cheap enough for the GUI thread: no grammar is
/// ever loaded for it.
pub(crate) fn inline_markup(text: &str, palette: &CodePalette) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    // Backticks pair up; one left over is text.
    let pairs = text.matches('`').count() / 2 * 2;
    let mut seen = 0;
    for c in text.chars() {
        if c == '`' && seen < pairs {
            seen += 1;
            if !palette.inline.is_empty() {
                if seen % 2 == 1 {
                    out.push_str(&format!("<font color=\"{}\">", palette.inline));
                } else {
                    out.push_str("</font>");
                }
            }
            continue;
        }
        push_escaped(&mut out, c, false);
    }
    out
}

/// `text` escaped, every character.
pub(crate) fn escaped(text: &str, code: bool) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        push_escaped(&mut out, c, code);
    }
    out
}

/// The tags a span opens, outermost first; and the matching closing tags.
fn span_tags(span: &Span, link: Option<usize>, palette: &CodePalette) -> (String, String) {
    let mut open = String::new();
    let mut close = Vec::new();
    if let Some(n) = link {
        open.push_str(&format!("<a href=\"{n}\">"));
        close.push("</a>");
    }
    if span.style.strong {
        open.push_str("<b>");
        close.push("</b>");
    }
    if span.style.em {
        open.push_str("<i>");
        close.push("</i>");
    }
    if span.style.strike {
        open.push_str("<s>");
        close.push("</s>");
    }
    // A path is coloured part by part (`styled` writes it); other code is inline code.
    if span.style.code && !is_path(span, link, palette) && !palette.inline.is_empty() {
        open.push_str(&format!("<font color=\"{}\">", palette.inline));
        close.push("</font>");
    }
    close.reverse();
    (open, close.concat())
}

/// Inline code that names a file the thread touched, drawn as a path: the
/// folder part muted and the name in ink (not in a link, and only with a palette).
fn is_path(span: &Span, link: Option<usize>, palette: &CodePalette) -> bool {
    span.style.code && span.style.path && link.is_none() && palette.of(TokClass::File).is_some()
}

/// `text` with its spans (UTF-16 ranges, sorted, not overlapping) as
/// markup. Links are added to `links`, numbered in the markup by position.
/// A span that is out of order or out of range is left plain.
pub(crate) fn styled(text: &str, spans: &[Span], links: &mut Vec<LinkRef>, palette: &CodePalette) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut spans = spans.iter().peekable();
    // The open span: its end and closing tags.
    let mut current: Option<(u32, String)> = None;
    let mut link_text: Option<String> = None;
    // The text of an open path span, written whole when it closes.
    let mut path: Option<String> = None;
    let mut pos: u32 = 0;
    for c in text.chars() {
        if let Some((end, close)) = &current
            && pos >= *end
        {
            if let Some(p) = path.take() {
                path_markup(&p, palette, &mut out);
            }
            out.push_str(close);
            if let (Some(text), Some(link)) = (link_text.take(), links.last_mut()) {
                link.text = text;
            }
            current = None;
        }
        if current.is_none() {
            // Skip spans that start before here (out of order) or are empty.
            while let Some(span) = spans.peek() {
                if span.start < pos || span.len == 0 {
                    spans.next();
                } else {
                    break;
                }
            }
            if let Some(span) = spans.peek()
                && span.start <= pos
            {
                let span = spans.next().expect("peeked");
                let link = (!span.style.link.is_none() && !span.href.is_empty() && links.len() < MAX_LINKS)
                    .then(|| {
                        links.push(LinkRef {
                            href: span.href.clone(),
                            text: String::new(),
                            shown: span.style.link == Link::Shown,
                        });
                        links.len() - 1
                    });
                if link.is_some() {
                    link_text = Some(String::new());
                }
                let (open, close) = span_tags(span, link, palette);
                out.push_str(&open);
                if is_path(span, link, palette) {
                    path = Some(String::new());
                }
                current = Some((span.start.saturating_add(span.len), close));
            }
        }
        if let Some(t) = link_text.as_mut() {
            t.push(c);
        }
        match path.as_mut() {
            Some(p) => p.push(c),
            None => push_escaped(&mut out, c, false),
        }
        pos = pos.saturating_add(c.len_utf16() as u32);
    }
    if let Some(p) = path.take() {
        path_markup(&p, palette, &mut out);
    }
    if let Some((_, close)) = current {
        out.push_str(&close);
        if let (Some(text), Some(link)) = (link_text.take(), links.last_mut()) {
            link.text = text;
        }
    }
    out
}

/// The tags a token class opens (its colour, then its style), and the ones that close them.
fn tok_tags(class: TokClass, palette: &CodePalette) -> (String, &'static str) {
    let mut open = String::new();
    let mut close = "";
    if let Some(c) = palette.of(class) {
        open.push_str(&format!("<font color=\"{c}\">"));
        close = "</font>";
    }
    if palette.italic.contains(&class) {
        open.push_str("<i>");
        close = if close.is_empty() { "</i>" } else { "</i></font>" };
    } else if palette.bold.contains(&class) {
        open.push_str("<b>");
        close = if close.is_empty() { "</b>" } else { "</b></font>" };
    }
    (open, close)
}

/// One line of code as markup: its tokens coloured by class.
fn code_line(line: &CodeLine, palette: &CodePalette, out: &mut String) {
    code_text(&line.text, &line.toks, palette, out);
}

/// `text` with its tokens (UTF-16 lengths, in order) coloured by class;
/// what they don't cover is plain.
pub(super) fn code_text(text: &str, toks: &[Tok], palette: &CodePalette, out: &mut String) {
    let mut chars = text.chars();
    for tok in toks {
        let (open, close) = tok_tags(tok.class, palette);
        out.push_str(&open);
        let mut units = 0u32;
        while units < tok.len {
            let Some(c) = chars.next() else { break };
            units = units.saturating_add(c.len_utf16() as u32);
            push_escaped(out, c, true);
        }
        out.push_str(close);
    }
    for c in chars {
        push_escaped(out, c, true);
    }
}

/// Lines of a command or an output as markup, one `<br>` between them;
/// "" when none is coloured (the page shows the text as it is).
pub(crate) fn lines_markup(lines: &[CodeLine], palette: &CodePalette) -> String {
    if lines.iter().all(|l| l.toks.is_empty()) {
        return String::new();
    }
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push_str("<br>");
        }
        code_line(line, palette, &mut out);
    }
    out
}

/// A path as markup: the folder part in the `dir` colour, the name in `file`'s.
fn path_markup(text: &str, palette: &CodePalette, out: &mut String) {
    let cut = text.rfind('/').map_or(0, |at| at + 1);
    let (dir, file) = text.split_at(cut);
    for (part, class) in [(dir, TokClass::Dir), (file, TokClass::File)] {
        if part.is_empty() {
            continue;
        }
        let (open, close) = tok_tags(class, palette);
        out.push_str(&open);
        for c in part.chars() {
            push_escaped(out, c, false);
        }
        out.push_str(close);
    }
}

/// A code block as markup, one `<br>` between lines: coloured when it was
/// highlighted, else its source.
pub(crate) fn code_markup(block: &Block, palette: &CodePalette) -> String {
    let mut out = String::with_capacity(block.text.len() * 2);
    if block.lines.is_empty() {
        let text = block.text.strip_suffix('\n').unwrap_or(&block.text);
        for c in text.chars() {
            push_escaped(&mut out, c, true);
        }
        return out;
    }
    for (i, line) in block.lines.iter().enumerate() {
        if i > 0 {
            out.push_str("<br>");
        }
        code_line(line, palette, &mut out);
    }
    out
}

/// A diff as the page's diff view reads it: files with rows, each row's
/// text as markup with its changed words marked, at most `limit` rows. With
/// the palette's word grounds a mark is a ground (struck through when
/// removed) and the row says so (`r`: it needs rich text); else it's bold.
pub(crate) fn diff_json(doc: &DiffDoc, limit: usize, palette: &CodePalette) -> Value {
    let mut left = limit;
    let mut more = doc.more;
    let files: Vec<Value> = doc
        .files
        .iter()
        .map(|file| {
            let take = file.rows.len().min(left);
            left -= take;
            more |= take < file.rows.len();
            let rows: Vec<Value> = file.rows[..take]
                .iter()
                .map(|row| {
                    let kind = match row.kind {
                        DiffKind::Hunk => "hunk",
                        DiffKind::Context => "ctx",
                        DiffKind::Add => "add",
                        DiffKind::Del => "del",
                    };
                    let (s, rich) = marked(&row.text, &row.marks, row.kind, palette);
                    json!({ "k": kind, "o": row.old_no, "n": row.new_no, "s": s, "r": rich })
                })
                .collect();
            json!({
                "path": file.path,
                "adds": file.adds,
                "dels": file.dels,
                "numbered": file.rows.iter().any(|r| r.old_no > 0 || r.new_no > 0),
                // The longest line, in UTF-16 units: a scrolling view's width.
                "widest": file.rows[..take].iter().map(|r| r.text.encode_utf16().count()).max().unwrap_or(0),
                "rows": rows,
                "note": match file.note {
                    Some(DiffNote::Binary) => "binary",
                    Some(DiffNote::Truncated) => "truncated",
                    None => "",
                },
            })
        })
        .collect();
    json!({ "files": files, "adds": doc.adds, "dels": doc.dels, "more": more })
}

/// A diff line as markup, the `(start, len)` UTF-16 ranges marked: on the
/// word ground of an added or removed line (a removed word also struck
/// through), else bold. True when it wrote a ground (rich text).
pub(super) fn marked(
    text: &str,
    marks: &[(u32, u32)],
    kind: DiffKind,
    palette: &CodePalette,
) -> (String, bool) {
    let ground = match kind {
        DiffKind::Add => palette.add_word.as_str(),
        DiffKind::Del => palette.del_word.as_str(),
        DiffKind::Hunk | DiffKind::Context => "",
    };
    let (open, close) = match (ground.is_empty(), kind) {
        (true, _) => ("<b>".to_owned(), "</b>"),
        (false, DiffKind::Del) => (format!("<span style=\"background-color:{ground}\"><s>"), "</s></span>"),
        (false, _) => (format!("<span style=\"background-color:{ground}\">"), "</span>"),
    };
    let mut rich = false;
    let mut out = String::with_capacity(text.len() + 16);
    let mut marks = marks.iter().peekable();
    let mut end: Option<u32> = None;
    let mut pos = 0u32;
    for c in text.chars() {
        if end.is_some_and(|e| pos >= e) {
            out.push_str(close);
            end = None;
        }
        if end.is_none() {
            while marks.peek().is_some_and(|(s, l)| *s < pos || *l == 0) {
                marks.next();
            }
            if let Some((start, len)) = marks.peek().copied()
                && *start <= pos
            {
                marks.next();
                out.push_str(&open);
                rich |= !ground.is_empty();
                end = Some(start.saturating_add(*len));
            }
        }
        push_escaped(&mut out, c, true);
        pos = pos.saturating_add(c.len_utf16() as u32);
    }
    if end.is_some() {
        out.push_str(close);
    }
    (out, rich)
}
