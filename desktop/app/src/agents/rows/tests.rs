// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of the rows, their markup and their changes.

use std::sync::Arc;

use g7_agents_render::{
    Act, Acts, CheckpointWhy, CodeLine, DiffKind, Link, NoteKind, NoticeKind, PlanState, QuestionState, Row,
    RowKind, Span, Style, Tok, TokClass, Via, markdown,
};
use serde_json::{Value, json};

use super::*;

fn palette() -> CodePalette {
    CodePalette::from_json(
        r##"{ "keyword": "#ff00aa", "string": "#00aaff", "comment": "#888888", "inline": "#c0ffee",
                 "type": "not a colour\" onclick=\"x", "add": "#00ff00", "del": "#ff0000" }"##,
    )
}

/// The markup with every tag this file writes taken out: what's left
/// must have no `<` or `>` and only the entities written here.
fn without_our_tags(markup: &str) -> String {
    let mut s = markup.to_owned();
    for tag in ["<b>", "</b>", "<i>", "</i>", "<s>", "</s>", "</a>", "</font>", "</span>", "<br>"] {
        s = s.replace(tag, "");
    }
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let quoted = |prefix: &str, ok: fn(&str) -> bool| {
            let body = tail.strip_prefix(prefix)?;
            let end = body.find("\">")?;
            ok(&body[..end]).then_some(prefix.len() + end + 2)
        };
        let skip = quoted("<a href=\"", |n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .or_else(|| quoted("<font color=\"", is_colour))
            .or_else(|| quoted("<span style=\"background-color:", is_colour));
        match skip {
            Some(len) => rest = &tail[len..],
            None => {
                out.push_str(tail);
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn assert_only_our_tags(markup: &str) {
    let left = without_our_tags(markup);
    assert!(!left.contains('<') && !left.contains('>'), "a tag that isn't ours in {left:?}");
    let mut rest = left.as_str();
    while let Some(at) = rest.find('&') {
        let tail = &rest[at..];
        assert!(
            ["&amp;", "&lt;", "&gt;", "&quot;", "&nbsp;"].iter().any(|e| tail.starts_with(e)),
            "an entity that isn't ours: {:?}",
            &tail[..tail.len().min(12)]
        );
        rest = &tail[1..];
    }
}

const HOSTILE: &[&str] = &[
    "Open \u{202e}gnp.exe\u{202c} now",
    "<img src=x onerror=alert(1)> <script>alert(1)</script> <iframe src=\"https://evil.example\"></iframe>",
    "[x](javascript:alert(1)) [y](data:text/html,hi) [z](file:///etc/passwd)",
    "[https://good.example](https://evil.example) and <https://shown.example>",
    "**bold _both_** ~~gone~~ `<b>code</b>` &amp; &#60;b&#62; &lt;",
    "```html\n<a href=\"x\">\"quoted\" & 'single'</a>\n```",
    "| a | <b>b</b> |\n|---|---|\n| [l](https://x.example) | `c<` |",
    "> [!WARNING]\n> <font color=red>careful</font>",
    "nul\u{0}c1\u{85}bell\u{7} tab\there",
    "![alt <b>](https://img.example/x.png) ![plain](javascript:x)",
    "- [ ] todo <u>\n- [x] done\n  1. nested \"q\"",
    "line one  \nline two\\\nthree",
];

fn rows_of(text: &str) -> Vec<ModelRow> {
    markdown(text)
        .blocks
        .into_iter()
        .enumerate()
        .map(|(index, block)| {
            let row = Row {
                key: format!("b:m:{index}"),
                kind: RowKind::Block { block, index: index as u16, last: false, phase: None },
                turn: 1,
                depth: 0,
                item_id: "m".into(),
                seq: 1,
                acts: Default::default(),
            };
            model_row(&row, Extra::default(), "", &palette())
        })
        .collect()
}

#[test]
fn hostile_text_is_markup_with_our_tags_only() {
    let mut checked = 0;
    for text in HOSTILE {
        for row in rows_of(text) {
            assert_only_our_tags(row.text(Role::Styled));
            if !row.text(Role::Table).is_empty() {
                let table: Value = serde_json::from_str(row.text(Role::Table)).unwrap();
                for cell in table["cells"].as_array().unwrap() {
                    assert_only_our_tags(cell["styled"].as_str().unwrap());
                }
            }
            for link in &row.links {
                let scheme = link.href.split(':').next().unwrap_or_default().to_ascii_lowercase();
                assert!(["http", "https", "mailto"].contains(&scheme.as_str()), "{scheme}");
            }
            checked += 1;
        }
    }
    assert!(checked > HOSTILE.len());
    // Escaping alone, whatever the text.
    let all: String = (0u32..0x3000).filter_map(char::from_u32).collect();
    assert_only_our_tags(&escaped(&all, false));
    assert_only_our_tags(&escaped(&all, true));
    let marks = [(3, 40), (10, 5), (200, 9_000)];
    assert_only_our_tags(&marked(&all, &marks, DiffKind::Del, &palette()).0);
    let grounds = CodePalette::from_json(r##"{ "addWord": "#55693c", "delWord": "#663e40" }"##);
    assert_only_our_tags(&marked(&all, &marks, DiffKind::Del, &grounds).0);
    assert_only_our_tags(&marked(&all, &marks, DiffKind::Add, &grounds).0);
}

/// A fixture's input: a string, or `{ repeat, times, before, after }`
/// (the render crate's form for very long inputs).
fn fixture_input(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(o) => {
            let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
            let times = o.get("times").and_then(Value::as_u64).unwrap_or(1) as usize;
            format!("{}{}{}", s("before"), s("repeat").repeat(times), s("after"))
        }
        _ => String::new(),
    }
}

#[test]
fn every_markdown_fixture_is_markup_with_our_tags_only() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../core/g7-agents-render/tests/fixtures/markdown");
    let mut files = 0;
    for entry in std::fs::read_dir(&dir).expect("the render crate's fixtures") {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let text = fixture_input(&fixture["in"]);
        for row in rows_of(&text) {
            let name = path.display();
            let left = without_our_tags(row.text(Role::Styled));
            assert!(!left.contains('<') && !left.contains('>'), "{name}: a tag that isn't ours");
            assert_only_our_tags(row.text(Role::Styled));
            if !row.text(Role::Table).is_empty() {
                let table: Value = serde_json::from_str(row.text(Role::Table)).unwrap();
                for cell in table["cells"].as_array().unwrap() {
                    assert_only_our_tags(cell["styled"].as_str().unwrap());
                }
            }
            for link in &row.links {
                let scheme = link.href.split(':').next().unwrap_or_default().to_ascii_lowercase();
                assert!(["http", "https", "mailto"].contains(&scheme.as_str()), "{name}: {scheme}");
            }
        }
        files += 1;
    }
    assert!(files >= 20, "only {files} fixtures read");
}

#[test]
fn spans_become_tags_and_links_numbers() {
    let text = "a bold link and <code>";
    let span = |start, len, style: Style, href: &str| Span { start, len, style, href: href.into() };
    let strong = Style { strong: true, ..Style::default() };
    let web = Style { link: Link::Web, em: true, ..Style::default() };
    let code = Style { code: true, ..Style::default() };
    let spans =
        [span(2, 4, strong, ""), span(7, 4, web, "https://e.example/?a=\"b\""), span(16, 6, code, "")];
    let mut links = Vec::new();
    let out = styled(text, &spans, &mut links, &palette());
    assert_eq!(
        out,
        "a <b>bold</b> <a href=\"0\"><i>link</i></a> and <font color=\"#c0ffee\">&lt;code&gt;</font>"
    );
    assert_eq!(links.len(), 1);
    assert_eq!(
        (links[0].href.as_str(), links[0].text.as_str(), links[0].shown),
        ("https://e.example/?a=\"b\"", "link", false)
    );
    // Out of range and out of order spans stay plain; nothing panics.
    let bad = [span(5, 100, strong, ""), span(1, 2, strong, ""), span(40, 2, strong, "")];
    let out = styled("tiny", &bad, &mut Vec::new(), &palette());
    assert_eq!(out, "tiny");
    // UTF-16: an astral character counts two units.
    let out = styled("😀ab", &[span(2, 1, strong, "")], &mut Vec::new(), &CodePalette::default());
    assert_eq!(out, "😀<b>a</b>b");
}

#[test]
fn plans_questions_and_steered_messages_have_their_roles() {
    let row = |kind| Row {
        key: "k".into(),
        kind,
        turn: 2,
        depth: 0,
        item_id: "p1".into(),
        seq: 1,
        acts: Default::default(),
    };
    let plan = model_row(
        &row(RowKind::Plan { state: PlanState::Replaced, shown: 0, more: 4, open: false }),
        Extra::default(),
        "",
        &palette(),
    );
    assert_eq!(
        (plan.text(Role::View), plan.text(Role::Status), plan.text(Role::PlanPart)),
        ("plan", "replaced", "head")
    );
    assert_eq!(plan.get(Role::More), &RoleValue::Int(4));
    let question = model_row(
        &row(RowKind::Question {
            state: QuestionState::Answered,
            count: 3,
            by: "Pixel".into(),
            has_text: true,
            open: true,
        }),
        Extra::default(),
        "",
        &palette(),
    );
    assert_eq!((question.text(Role::Status), question.text(Role::By)), ("answered", "Pixel"));
    assert_eq!(question.get(Role::Count), &RoleValue::Int(3));
    let user = model_row(
        &row(RowKind::User { text: "Leave it".into(), from: String::new(), deny_of: false, via: Via::Steer }),
        Extra { images: 2, ..Extra::default() },
        "",
        &palette(),
    );
    assert_eq!((user.text(Role::Via), user.get(Role::Images)), ("steer", &RoleValue::Int(2)));
    let foot = plan_foot("p1", PlanState::Proposed, 3, false, 2, 0);
    assert_eq!(
        (foot.key(), foot.text(Role::View), foot.text(Role::PlanPart)),
        ("pf:p1", "plan_foot", "foot")
    );
    // A block inside the card says so; the plan's text is its own markup.
    let mut block = rows_of("Add `DropReason` <b>now</b>").remove(0);
    assert_eq!(block.text(Role::PlanPart), "");
    let source = Row {
        key: "b:p1:0".into(),
        kind: RowKind::Block {
            block: markdown("Add it").blocks.remove(0),
            index: 0,
            last: true,
            phase: None,
        },
        turn: 1,
        depth: 0,
        item_id: "p1".into(),
        seq: 1,
        acts: Default::default(),
    };
    block = model_row(&source, Extra { in_plan: true, ..Extra::default() }, "", &palette());
    assert_eq!(block.text(Role::PlanPart), "body");
    let inline = inline_markup("Use `cargo test` <b>here</b> `", &palette());
    assert!(inline.contains("&lt;b&gt;here") && !inline.contains("<b>here"), "{inline}");
    assert_only_our_tags(&inline);
    assert_eq!(inline.matches("<font").count(), 1, "a lone backtick is text: {inline}");
    assert!(inline.ends_with('`'), "{inline}");
}

#[test]
fn changes_notices_and_actions_have_their_roles() {
    let row =
        |kind, acts| Row { key: "k".into(), kind, turn: 3, depth: 0, item_id: "u1".into(), seq: 1, acts };
    let acts = Acts { fork: Act::LatestOnly, rewind: Act::On, edit: Act::On, restore: Act::NotGit };
    let user = model_row(
        &row(
            RowKind::User { text: "Fix it".into(), from: String::new(), deny_of: false, via: Via::Turn },
            acts,
        ),
        Extra::default(),
        "",
        &palette(),
    );
    assert_eq!(
        [Role::ActFork, Role::ActRewind, Role::ActEdit, Role::ActRestore].map(|r| user.text(r).to_owned()),
        ["latest_only", "on", "on", "not_git"]
    );
    let hidden = model_row(
        &row(RowKind::Notice { text: "Stopped".into(), notice: None }, Acts::default()),
        Extra { undo: true, ..Extra::default() },
        "",
        &palette(),
    );
    assert_eq!(hidden.text(Role::ActFork), "", "a hidden action is empty");
    assert_eq!(hidden.get(Role::Undo), &RoleValue::Flag(false), "only a rewind's notice carries Undo");
    let rewound = model_row(
        &row(
            RowKind::Notice { text: "Rewound to here".into(), notice: Some(NoticeKind::EditFromHere) },
            Acts::default(),
        ),
        Extra { undo: true, ..Extra::default() },
        "",
        &palette(),
    );
    assert_eq!(
        (rewound.text(Role::Notice), rewound.get(Role::Undo)),
        ("edit_from_here", &RoleValue::Flag(true))
    );
    let forked = model_row(
        &row(RowKind::Notice { text: "Forked".into(), notice: Some(NoticeKind::Forked) }, Acts::default()),
        Extra { undo: true, ..Extra::default() },
        "",
        &palette(),
    );
    assert_eq!(forked.get(Role::Undo), &RoleValue::Flag(false), "a fork has nothing to undo");
    let note = model_row(
        &row(
            RowKind::ChangesNote { note: NoteKind::Missing, why: Some(CheckpointWhy::Busy), count: 0 },
            Acts::default(),
        ),
        Extra::default(),
        "",
        &palette(),
    );
    assert_eq!(
        (note.text(Role::View), note.text(Role::Note), note.text(Role::Why)),
        ("changes_note", "missing", "busy")
    );
    let changes = model_row(
        &row(
            RowKind::Changes {
                files: Vec::new(),
                adds: 3,
                dels: 1,
                more: 0,
                recorded: true,
                left: Vec::new(),
            },
            Acts::default(),
        ),
        Extra::default(),
        "",
        &palette(),
    );
    assert_eq!(changes.get(Role::Recorded), &RoleValue::Flag(true));
    let left = left_row("n1", 3, 0, &[("a.rs".into(), "not a file".into())]);
    assert_eq!(
        (left.key(), left.text(Role::View), left.get(Role::Count)),
        ("left:n1", "left", &RoleValue::Int(1))
    );
    let files: Value = serde_json::from_str(left.text(Role::Files)).unwrap();
    assert_eq!(files, json!([{ "path": "a.rs", "why": "not a file" }]));
}

#[test]
fn a_colour_from_the_page_must_be_a_colour() {
    let p = palette();
    assert_eq!(p.of(TokClass::Keyword), Some("#ff00aa"));
    assert_eq!(p.of(TokClass::Type), None, "a value that isn't a colour is left out");
    assert!(is_colour("#abc") && is_colour("#80aabbcc") && !is_colour("red") && !is_colour("#12345g"));
    assert_eq!(CodePalette::from_json("not json"), CodePalette::default());
}

#[test]
fn code_keeps_its_spaces_and_colours_its_tokens() {
    let rows = rows_of("```rust\nfn main() {\n    let s = \"<x>\";\n}\n```");
    assert_eq!(rows.len(), 1);
    let code = &rows[0];
    assert_eq!(code.text(Role::View), "code");
    assert_eq!(code.text(Role::Lang), "rust");
    assert_eq!(code.text(Role::Text), "fn main() {\n    let s = \"<x>\";\n}");
    assert_eq!(code.copy_text(), code.text(Role::Text), "Copy takes the source");
    let styled = code.text(Role::Styled);
    assert_only_our_tags(styled);
    assert_eq!(styled.matches("<br>").count(), 2);
    assert!(styled.contains("&nbsp;&nbsp;&nbsp;&nbsp;"), "{styled}");
    assert!(styled.contains("<font color=\"#ff00aa\">"), "keywords are coloured: {styled}");
    assert_eq!(code.get(Role::Lines), &RoleValue::Int(3));
    // A language there are no colours for (two-face has Nix now): its source, escaped.
    let plain = &rows_of("```g7-unknown\n{ a = <b>; }\n```")[0];
    assert_eq!(plain.text(Role::Styled), "{&nbsp;a&nbsp;=&nbsp;&lt;b&gt;;&nbsp;}");
}

#[test]
fn the_palette_colours_and_styles_code_tools_paths_and_diff_words() {
    let palette = CodePalette::from_json(
        r##"{ "keyword": "#ed93b1", "comment": "#a1a1a8", "function": "#7cb7ee", "dir": "#a1a1a8",
                 "file": "#f2f2f3", "error": "#f0a39c", "inline": "#f0997b", "addWord": "#55693c",
                 "delWord": "#663e40", "styles": { "comment": "italic", "keyword": "semibold", "tag": "bold?" } }"##,
    );
    // Classes keep their styles: a comment italic, a keyword semibold.
    let mut out = String::new();
    let toks = [
        Tok { len: 2, class: TokClass::Keyword },
        Tok { len: 1, class: TokClass::Plain },
        Tok { len: 4, class: TokClass::Comment },
    ];
    code_text("fn // x", &toks, &palette, &mut out);
    assert_eq!(
        out,
        "<font color=\"#ed93b1\"><b>fn</b></font>&nbsp;<font color=\"#a1a1a8\"><i>//&nbsp;x</i></font>"
    );
    assert_only_our_tags(&out);
    // A tool's target as its tokens say; an output with no line marked stays plain.
    let line = CodeLine { text: "cargo test".into(), toks: vec![Tok { len: 5, class: TokClass::Function }] };
    assert!(lines_markup(std::slice::from_ref(&line), &palette).starts_with("<font color=\"#7cb7ee\">cargo"));
    assert_eq!(lines_markup(&[CodeLine { text: "ok".into(), toks: Vec::new() }], &palette), "");
    // A path in inline code: the folder muted, the name in ink.
    let doc = g7_agents_render::markdown("See `src/sync/queue.rs`.");
    let mut spans = doc.blocks[0].spans.clone();
    spans.iter_mut().for_each(|s| s.style.path = true);
    let path = styled(&doc.blocks[0].text, &spans, &mut Vec::new(), &palette);
    assert!(
        path.contains("<font color=\"#a1a1a8\">src/sync/</font><font color=\"#f2f2f3\">queue.rs</font>"),
        "{path}"
    );
    assert_only_our_tags(&path);
    // A changed word is a ground; a removed one is struck through too.
    let diff = g7_agents_render::diff("-let a = 1;\n+let a = 2;\n");
    let json = diff_json(&diff, 10, &palette);
    let removed = json["files"][0]["rows"][0]["s"].as_str().unwrap();
    assert!(removed.contains("<span style=\"background-color:#663e40\"><s>1;</s></span>"), "{removed}");
    assert_eq!(json["files"][0]["rows"][0]["r"], true, "it needs rich text");
    assert_only_our_tags(removed);
    let plain = diff_json(&diff, 10, &CodePalette::default());
    assert_eq!(plain["files"][0]["rows"][1]["r"], false);
}

#[test]
fn diffs_mark_changed_words_and_stop_at_the_limit() {
    let doc = g7_agents_render::diff("-let a = 1;\n+let a = 2;\n context <x>\n");
    let json = diff_json(&doc, 2, &CodePalette::default());
    assert_eq!(json["more"], true);
    let file = &json["files"][0];
    assert_eq!(file["numbered"], false, "no hunk headers: no line numbers");
    assert_eq!(file["rows"].as_array().unwrap().len(), 2);
    assert_eq!(file["rows"][0]["k"], "del");
    let added = file["rows"][1]["s"].as_str().unwrap();
    assert!(added.contains("<b>2"), "the changed word is bold: {added}");
    assert_only_our_tags(added);
    let numbered =
        diff_json(&g7_agents_render::diff("@@ -3,1 +3,1 @@\n-a\n+b\n"), 400, &CodePalette::default());
    assert_eq!(numbered["files"][0]["numbered"], true);
}

fn row(key: &str, text: &str) -> Arc<ModelRow> {
    let mut m = ModelRow::new();
    m.set_text(Role::Key, key);
    m.set_text(Role::Text, text);
    Arc::new(m)
}

fn keys(rows: &[Arc<ModelRow>]) -> Vec<String> {
    rows.iter().map(|r| format!("{}={}", r.key(), r.text(Role::Text))).collect()
}

/// Replays `steps`, checking the model stays equal to each list.
fn replay(steps: &[Vec<Arc<ModelRow>>]) -> Vec<Vec<RowOp>> {
    let mut model: Vec<Arc<ModelRow>> = Vec::new();
    let mut all = Vec::new();
    for step in steps {
        let ops = row_ops(&model, step);
        apply_ops(&mut model, ops.clone());
        assert_eq!(keys(&model), keys(step));
        all.push(ops);
    }
    all
}

#[test]
fn the_model_follows_every_list_by_key() {
    let steps = vec![
        vec![row("i:u", "hi"), row("live", "")],
        vec![row("i:u", "hi"), row("b:m:0", "Hel")],
        vec![row("i:u", "hi"), row("b:m:0", "Hello"), row("b:m:1", "wor")],
        // A fold closes over the work and the answer stays.
        vec![row("i:u", "hi"), row("f:1", ""), row("b:m:1", "world")],
        // It opens.
        vec![
            row("i:u", "hi"),
            row("f:1", ""),
            row("b:m:0", "Hello"),
            row("i:t", "ls"),
            row("b:m:1", "world"),
        ],
        // Order changes: a mark moves after its tool.
        vec![row("m:t", ""), row("i:u", "hi"), row("i:t", "ls")],
        vec![row("i:u", "hi"), row("i:t", "ls"), row("m:t", "")],
        vec![row("i:t", "ls"), row("i:u", "hi")],
        vec![],
        vec![row("a", "1"), row("b", "2"), row("c", "3")],
        vec![row("c", "3"), row("b", "2"), row("a", "1")],
        // A duplicated key never panics.
        vec![row("a", "1"), row("a", "2")],
        vec![row("a", "3")],
    ];
    replay(&steps);
}

#[test]
fn a_streaming_text_changes_only_its_last_block() {
    let base = vec![row("i:u", "hi"), row("b:m:0", "First."), row("b:m:1", "Sec")];
    let grown = vec![row("i:u", "hi"), base[1].clone(), row("b:m:1", "Second."), row("b:m:2", "Th")];
    let ops = row_ops(&base, &grown);
    assert_eq!(ops.len(), 2, "{ops:?}");
    assert!(matches!(&ops[0], RowOp::Change { at: 2, roles, .. } if roles == &[Role::Text]));
    assert!(matches!(&ops[1], RowOp::Insert { at: 3, rows } if rows.len() == 1));
    // The same rows again: nothing.
    assert!(row_ops(&grown, &grown).is_empty());
    let copy: Vec<_> = grown.iter().map(|r| Arc::new((**r).clone())).collect();
    assert!(row_ops(&grown, &copy).is_empty(), "equal rows change nothing");
}

#[test]
fn a_seeded_shuffle_of_lists_keeps_the_model_equal() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut steps = Vec::new();
    for _ in 0..300 {
        let len = (next() % 12) as usize;
        let mut keys: Vec<u64> = (0..16).collect();
        for i in (1..keys.len()).rev() {
            keys.swap(i, (next() % (i as u64 + 1)) as usize);
        }
        steps.push(keys[..len].iter().map(|k| row(&format!("k{k}"), &format!("{}", next() % 3))).collect());
    }
    replay(&steps);
}
