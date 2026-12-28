// SPDX-License-Identifier: GPL-3.0-or-later
//! What's new in a version, as the few short lines the update's dialog lists.
//! A feed brings those of the version it offers (`write-feed.py`, which picks
//! them by the same rule); this version's own come from the changelog it was
//! built with, so they're there without a network and however it was installed.

use serde::{Deserialize, Serialize};

/// The most lines there are.
const MOST: usize = 5;
/// A line longer than this ends in "…".
const LONGEST: usize = 90;

const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Changed,
    Fixed,
    /// Also what a later version's feed may call something else.
    #[serde(other)]
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
}

/// This version's own lines.
pub(super) fn own() -> Vec<Line> {
    of_version(CHANGELOG, env!("CARGO_PKG_VERSION"))
}

fn of_version(changelog: &str, version: &str) -> Vec<Line> {
    // A nightly is ahead of the last release: what it adds has no version yet.
    let heading = if crate::version::nightly_build(version).is_some() { "Unreleased" } else { version };
    from_notes(section(changelog, heading).unwrap_or_default())
}

/// The part of the changelog under `## <heading>`.
fn section<'a>(changelog: &'a str, heading: &str) -> Option<&'a str> {
    let after = changelog.split("\n## ").find(|part| part.split_whitespace().next() == Some(heading))?;
    Some(after.split_once('\n').map_or("", |(_, body)| body))
}

/// The lines for a version's notes, in Markdown: what each point says first
/// (its words in bold, or its first sentence). The first of what's new, what
/// changed and what's fixed are always among them.
pub(super) fn from_notes(notes: &str) -> Vec<Line> {
    let mut kind = Kind::Added;
    let mut points: Vec<(Kind, String)> = Vec::new();
    let mut open = false;
    for line in notes.lines() {
        if let Some(heading) = line.strip_prefix('#') {
            kind = match heading.trim_start_matches('#').trim().to_lowercase().as_str() {
                "changed" | "removed" => Kind::Changed,
                "fixed" => Kind::Fixed,
                _ => Kind::Added,
            };
            open = false;
        } else if let Some(point) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            points.push((kind, point.trim().to_owned()));
            open = true;
        } else if open && line.starts_with(' ') && !line.trim_start().starts_with("- ") {
            if let Some((_, point)) = points.last_mut() {
                point.push(' ');
                point.push_str(line.trim());
            }
        } else {
            open = false;
        }
    }
    let lines: Vec<Line> = points
        .iter()
        .map(|(kind, point)| Line { kind: *kind, text: headline(point) })
        .filter(|line| !line.text.is_empty())
        .collect();
    let mut picked: Vec<usize> = [Kind::Added, Kind::Changed, Kind::Fixed]
        .iter()
        .filter_map(|kind| lines.iter().position(|line| line.kind == *kind))
        .collect();
    for index in 0..lines.len() {
        if picked.len() >= MOST {
            break;
        }
        if !picked.contains(&index) {
            picked.push(index);
        }
    }
    picked.sort_unstable();
    picked.into_iter().map(|index| lines[index].clone()).collect()
}

/// What a point says first, without Markdown.
fn headline(point: &str) -> String {
    let first = match point.strip_prefix("**").and_then(|rest| rest.split_once("**")) {
        Some((bold, _)) => bold,
        None => point.split_once(". ").map_or(point, |(sentence, _)| sentence),
    };
    let plain = without_links(first).replace(['`', '*'], "");
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    short(plain.trim_end_matches(['.', ',', ':', ';']))
}

/// `[text](address)` as `text`.
fn without_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, link)) = rest.split_once('[') {
        let Some((name, after)) = link.split_once("](") else { break };
        let Some((_, after)) = after.split_once(')') else { break };
        out.push_str(before);
        out.push_str(name);
        rest = after;
    }
    out + rest
}

/// `text`, cut at a word when it's too long.
fn short(text: &str) -> String {
    let Some((end, _)) = text.char_indices().nth(LONGEST) else { return text.to_owned() };
    let cut = &text[..end];
    let cut = cut.rsplit_once(' ').map_or(cut, |(words, _)| words);
    format!("{}…", cut.trim_end_matches(['.', ',', ':', ';']))
}

/// A feed's lines, as few and as short as these are; ones that aren't plain
/// text are dropped.
pub(crate) fn checked(lines: Vec<Line>) -> Vec<Line> {
    lines
        .into_iter()
        .filter(|line| !line.text.trim().is_empty() && !line.text.chars().any(char::is_control))
        .take(MOST)
        .map(|line| Line { kind: line.kind, text: short(line.text.trim()) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[Line]) -> Vec<(Kind, &str)> {
        lines.iter().map(|line| (line.kind, line.text.as_str())).collect()
    }

    /// The same as `test_write_feed.py` expects of the feed's lines.
    #[test]
    fn a_release_is_told_in_five_lines() {
        assert_eq!(
            texts(&of_version(CHANGELOG, "0.1.44")),
            [
                (Kind::Added, "Auto-zoom for screen recordings"),
                (Kind::Added, "Recordings made before this one can be zoomed by hand"),
                (Kind::Added, "Rings around clicks on more Wayland desktops"),
                (Kind::Changed, "Home starts with the phone"),
                (Kind::Fixed, "The recorder's window stays still"),
            ]
        );
    }

    #[test]
    fn the_first_of_each_kind_is_there_however_much_is_new() {
        let notes = "### Added\n\n- A.\n- B.\n- C.\n- D.\n- E.\n- F.\n\n### Fixed\n\n- G.\n- H.\n";
        let lines = from_notes(notes);
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<String>(), "ABCDG");
    }

    #[test]
    fn a_point_is_its_bold_words_or_its_first_sentence_without_markdown() {
        assert_eq!(headline("**Say `hi`,** then more."), "Say hi");
        assert_eq!(headline("See [the guide](https://example.com/a). And more."), "See the guide");
        assert_eq!(headline("Only [half a link"), "Only [half a link");
        let long = headline(&"word ".repeat(40));
        assert!(long.ends_with("word…") && long.chars().count() <= LONGEST + 1, "{long}");
    }

    #[test]
    fn a_nightly_tells_what_no_release_has_yet() {
        let changelog =
            "# Changelog\n\n## Unreleased\n\n### Fixed\n\n- **New here.** Yes.\n\n## 0.1.5 (day)\n\n- Old.\n";
        assert_eq!(texts(&of_version(changelog, "0.1.6-nightly.2")), [(Kind::Fixed, "New here")]);
        assert_eq!(texts(&of_version(changelog, "0.1.5")), [(Kind::Added, "Old")]);
        assert!(of_version(changelog, "0.1.4").is_empty());
    }

    #[test]
    fn a_feeds_lines_are_few_short_and_plain() {
        let line = |text: &str| Line { kind: Kind::Added, text: text.into() };
        let many = checked((0..20).map(|n| line(&format!("Line {n}"))).collect());
        assert_eq!(many.len(), MOST);
        assert_eq!(checked(vec![line("a\nb"), line("  "), line("fine")]), [line("fine")]);
        assert!(checked(vec![line(&"é".repeat(5000))])[0].text.chars().count() <= LONGEST + 1);
        let later: Line = serde_json::from_str(r#"{"kind":"security","text":"x","more":1}"#).unwrap();
        assert_eq!(later.kind, Kind::Added);
    }
}
