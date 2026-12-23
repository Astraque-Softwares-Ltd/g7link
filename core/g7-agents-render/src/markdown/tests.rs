// SPDX-License-Identifier: MPL-2.0

use super::*;

fn kinds(doc: &Doc) -> Vec<BlockKind> {
    doc.blocks.iter().map(|b| b.kind).collect()
}

#[test]
fn paragraphs_headings_and_breaks() {
    let doc = markdown("# Title\n\nOne\ntwo  \nthree");
    assert_eq!(kinds(&doc), [BlockKind::Heading(1), BlockKind::Paragraph]);
    assert_eq!(doc.blocks[0].text, "Title");
    assert_eq!(doc.blocks[1].text, "One two\nthree");
}

#[test]
fn inline_styles_become_spans_in_utf16_units() {
    let doc = markdown("😀 **bold** and `code`");
    let b = &doc.blocks[0];
    assert_eq!(b.text, "😀 bold and code");
    assert_eq!(b.spans.len(), 2);
    assert_eq!((b.spans[0].start, b.spans[0].len), (3, 4));
    assert!(b.spans[0].style.strong);
    assert_eq!((b.spans[1].start, b.spans[1].len), (12, 4));
    assert!(b.spans[1].style.code);
}

#[test]
fn lists_nest_and_carry_markers() {
    let doc = markdown("1. one\n2. two\n   - [x] done\n   - [ ] todo\n\n   more");
    let got: Vec<_> = doc.blocks.iter().map(|b| (b.kind, b.depth, b.marker, b.text.as_str())).collect();
    assert_eq!(
        got,
        [
            (BlockKind::ListItem, 0, Marker::Number(1), "one"),
            (BlockKind::ListItem, 0, Marker::Number(2), "two"),
            (BlockKind::ListItem, 1, Marker::Done, "done"),
            (BlockKind::ListItem, 1, Marker::Todo, "todo"),
            (BlockKind::ListItem, 0, Marker::None, "more"),
        ]
    );
}

#[test]
fn quotes_and_alerts() {
    let doc = markdown("> [!WARNING]\n> Careful\n>\n> Second\n\n> plain");
    let got: Vec<_> = doc.blocks.iter().map(|b| (b.kind, b.quote, b.text.as_str())).collect();
    assert_eq!(
        got,
        [
            (BlockKind::Alert(AlertKind::Warning), 1, "Careful"),
            (BlockKind::Paragraph, 1, "Second"),
            (BlockKind::Paragraph, 1, "plain"),
        ]
    );
}

#[test]
fn code_blocks_keep_source_and_language() {
    let doc = markdown("```Rust ignore\nfn main() {}\n```\n\n    indented");
    assert_eq!(doc.blocks[0].kind, BlockKind::Code);
    assert_eq!(doc.blocks[0].lang, "rust");
    assert_eq!(doc.blocks[0].text, "fn main() {}");
    assert!(!doc.blocks[0].lines.is_empty());
    assert_eq!(doc.blocks[1].text, "indented");
    assert_eq!(doc.blocks[1].lang, "");
}

#[test]
fn tables_pad_rows_and_count_extra_ones() {
    let doc = markdown("| a | b |\n|:-|-:|\n| 1 |\n| 2 | 3 | 4 |");
    let t = doc.blocks[0].table.as_ref().expect("a table");
    assert_eq!(t.columns, 2);
    assert_eq!(t.align, [Align::Left, Align::Right]);
    let texts: Vec<_> = t.cells.iter().map(|c| (c.text.as_str(), c.header)).collect();
    assert_eq!(texts, [("a", true), ("b", true), ("1", false), ("", false), ("2", false), ("3", false)]);
}

#[test]
fn links_keep_only_safe_schemes() {
    let doc = markdown(
        "[a](https://x.example) [b](javascript:alert(1)) [c](mailto:me@x.example) <https://y.example> [d](/rel)",
    );
    let b = &doc.blocks[0];
    let links: Vec<_> = b.spans.iter().map(|s| (s.style.link, s.href.as_str())).collect();
    assert_eq!(
        links,
        [
            (Link::Web, "https://x.example"),
            (Link::Mail, "mailto:me@x.example"),
            (Link::Shown, "https://y.example"),
        ]
    );
    assert_eq!(b.text, "a b c https://y.example d");
}

#[test]
fn a_link_whose_text_is_another_address_is_not_shown() {
    let doc = markdown("[https://good.example](https://evil.example) [x.example/a](https://x.example/a)");
    let links: Vec<_> = doc.blocks[0].spans.iter().map(|s| s.style.link).collect();
    assert_eq!(links, [Link::Web, Link::Shown]);
}

#[test]
fn images_become_their_alt_text() {
    let doc = markdown("![a cat](https://x.example/cat.png) ![b](file:///etc/passwd)");
    let b = &doc.blocks[0];
    assert_eq!(b.text, "a cat b");
    assert_eq!(b.spans.len(), 1);
    assert_eq!(b.spans[0].style.link, Link::Web);
    assert!(b.spans[0].style.image);
}

#[test]
fn html_is_text() {
    let doc = markdown("<script>alert(1)</script>\n\nhi <b>there</b>");
    assert_eq!(doc.blocks[0].text, "<script>alert(1)</script>");
    assert_eq!(doc.blocks[1].text, "hi <b>there</b>");
    assert!(doc.blocks.iter().all(|b| b.spans.is_empty()));
}

#[test]
fn reference_links_are_shown_as_written() {
    let doc = markdown("see [docs][1] and [here]\n\n[1]: https://x.example\n[here]: https://y.example");
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(doc.blocks[0].text, "see [docs][1] and [here]");
    assert!(doc.blocks[0].spans.is_empty());
}

#[test]
fn empty_items_and_alerts_still_make_blocks() {
    let doc = markdown("- \n- ```\n  x\n  ```\n\n> [!NOTE]");
    let got: Vec<_> = doc.blocks.iter().map(|b| (b.kind, b.marker)).collect();
    assert_eq!(
        got,
        [
            (BlockKind::ListItem, Marker::Bullet),
            (BlockKind::ListItem, Marker::Bullet),
            (BlockKind::Code, Marker::None),
            (BlockKind::Alert(AlertKind::Note), Marker::None),
        ]
    );
}
