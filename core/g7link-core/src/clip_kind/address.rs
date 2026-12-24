// SPDX-License-Identifier: MPL-2.0
//! Street addresses, told from ordinary sentences.

/// Street/road designator words across English, French, German, Spanish, Italian, and Indian addresses.
/// Sorted: looked up with `binary_search`.
pub(super) const STREET_DESIGNATORS: &[&str] = &[
    "allee",
    "allée",
    "ave",
    "avenida",
    "avenue",
    "bagh",
    "blvd",
    "boulevard",
    "calle",
    "chemin",
    "chowk",
    "cir",
    "circle",
    "close",
    "colony",
    "corso",
    "cours",
    "court",
    "cres",
    "crescent",
    "ct",
    "damm",
    "dr",
    "drive",
    "enclave",
    "gardens",
    "gasse",
    "grove",
    "highway",
    "hwy",
    "impasse",
    "lane",
    "ln",
    "marg",
    "nagar",
    "parkway",
    "paseo",
    "piazza",
    "pkwy",
    "pl",
    "place",
    "platz",
    "puram",
    "quai",
    "rd",
    "ring",
    "road",
    "route",
    "rua",
    "rue",
    "salai",
    "sector",
    "sq",
    "square",
    "st",
    "str",
    "strasse",
    "straße",
    "street",
    "ter",
    "terrace",
    "ufer",
    "via",
    "viale",
    "vihar",
    "way",
    "weg",
];

/// Words that indicate ordinary prose / sentences rather than a street address.
const PROSE_STOPWORDS: &[&str] = &[
    "about",
    "after",
    "again",
    "always",
    "because",
    "before",
    "between",
    "could",
    "did",
    "does",
    "doing",
    "down",
    "during",
    "error",
    "every",
    "failed",
    "found",
    "going",
    "have",
    "having",
    "here",
    "however",
    "into",
    "just",
    "know",
    "like",
    "make",
    "many",
    "miles",
    "minutes",
    "more",
    "most",
    "much",
    "must",
    "need",
    "never",
    "only",
    "other",
    "over",
    "please",
    "really",
    "right",
    "said",
    "same",
    "should",
    "since",
    "some",
    "still",
    "such",
    "take",
    "than",
    "thank",
    "thanks",
    "that",
    "their",
    "them",
    "then",
    "there",
    "these",
    "they",
    "thing",
    "think",
    "this",
    "those",
    "through",
    "today",
    "tomorrow",
    "under",
    "until",
    "very",
    "wait",
    "waited",
    "want",
    "warning",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "will",
    "winner",
    "with",
    "would",
    "yesterday",
    "your",
];

pub(super) fn detect_street_address(s: &str) -> Option<String> {
    if s.len() < 8 || s.len() > 200 {
        return None;
    }
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() || lines.len() > 4 {
        return None;
    }
    // Reject code, URLs, paths, emails, and shell snippets.
    if s.contains("://")
        || s.contains('@')
        || s.contains('\\')
        || s.chars()
            .any(|c| matches!(c, '{' | '}' | '[' | ']' | '<' | '>' | ';' | '=' | '|' | '$' | '`' | '?' | '!'))
    {
        return None;
    }

    let normalized = lines.join(", ");
    let words: Vec<&str> = normalized
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '/'))
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 3 || words.len() > 24 {
        return None;
    }

    let mut has_house_number = false;
    let mut has_street_designator = false;

    for w in &words {
        let clean = w.trim_matches(|c: char| matches!(c, '.' | '#' | '(' | ')' | '-'));
        if clean.is_empty() {
            continue;
        }
        let lower = clean.to_lowercase();
        if PROSE_STOPWORDS.binary_search(&lower.as_str()).is_ok() {
            return None;
        }
        if is_house_number_token(clean) {
            has_house_number = true;
        }
        if is_street_designator(&lower) {
            has_street_designator = true;
        }
    }

    if !has_house_number || !has_street_designator {
        return None;
    }

    // Require either:
    // (a) multi-segment address (comma or multiple lines) or postal code, OR
    // (b) compact single-line street address (`<house_no> <Capitalized Street> <Designator> [Dir]`)
    //     or European `<StreetDesignator> <house_no>`.
    let has_comma_or_multiline = normalized.contains(',') || lines.len() >= 2;
    let has_postcode = has_postal_code(&normalized);
    let first_clean = words[0].trim_matches(|c: char| matches!(c, '.' | '#'));
    let starts_with_house_no = is_house_number_token(first_clean)
        && words.get(1).is_some_and(|w| w.chars().next().is_some_and(char::is_uppercase));
    let starts_with_german_street = is_street_designator(&words[0].trim_matches('.').to_lowercase())
        && words.get(1).is_some_and(|w| is_house_number_token(w.trim_matches('.')));

    if has_comma_or_multiline
        || has_postcode
        || (words.len() <= 7 && (starts_with_house_no || starts_with_german_street))
    {
        Some(normalized)
    } else {
        None
    }
}

fn is_house_number_token(token: &str) -> bool {
    if token.is_empty() || token.len() > 8 {
        return false;
    }
    let bytes = token.as_bytes();
    if !bytes[0].is_ascii_digit() || bytes[0] == b'0' {
        return false;
    }
    let digit_prefix_len = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if !(1..=5).contains(&digit_prefix_len) {
        return false;
    }
    let rest = &token[digit_prefix_len..];
    if rest.is_empty() {
        return true;
    }
    // Reject ordinals like `1st`, `2nd`, `3rd`, `4th` (e.g. `"3rd place"`), unless followed by more words.
    if matches!(rest.to_ascii_lowercase().as_str(), "st" | "nd" | "rd" | "th") {
        return false;
    }
    // Allow single letter suffix (`221B`, `10A`) or hyphenated range (`12-14`).
    if rest.len() == 1 && rest.as_bytes()[0].is_ascii_alphabetic() {
        return true;
    }
    if let Some(after_dash) = rest.strip_prefix('-') {
        return !after_dash.is_empty()
            && after_dash.len() <= 4
            && after_dash.bytes().all(|b| b.is_ascii_alphanumeric());
    }
    false
}

fn is_street_designator(lower: &str) -> bool {
    if STREET_DESIGNATORS.binary_search(&lower).is_ok() {
        return true;
    }
    // German compound street names like `friedrichstraße`, `kurfürstendamm`, `marienplatz`, `königsallee`, `holzweg`.
    for suffix in ["straße", "strasse", "platz", "allee", "gasse", "damm", "weg"] {
        if lower.len() >= suffix.len() + 3 && lower.ends_with(suffix) {
            return true;
        }
    }
    false
}

fn has_postal_code(s: &str) -> bool {
    let tokens: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| t.trim_matches('.'))
        .filter(|t| !t.is_empty())
        .collect();
    for (i, &t) in tokens.iter().enumerate() {
        // US 5-digit or ZIP+4 (`94043`, `94043-1351`), DE/FR 5-digit (`10117`, `75004`), IN 6-digit (`560001`).
        if (t.len() == 5 || t.len() == 6) && t.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
        if t.len() == 10
            && t.as_bytes()[5] == b'-'
            && t[..5].bytes().all(|b| b.is_ascii_digit())
            && t[6..].bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
        // UK outward + inward (`SW1A 2AA`, `NW1 6XE`, `EC1A 1BB`) or Canadian (`M5V 2T6`, `M5H 2N2`).
        if let Some(&next) = tokens.get(i + 1)
            && next.len() == 3
            && next.as_bytes()[0].is_ascii_digit()
            && next.as_bytes()[1].is_ascii_alphabetic()
            && next.as_bytes()[2].is_ascii_alphabetic()
            && (2..=4).contains(&t.len())
            && t.as_bytes()[0].is_ascii_alphabetic()
            && t.bytes().any(|b| b.is_ascii_digit())
        {
            return true;
        }
        if let Some(&next) = tokens.get(i + 1)
            && t.len() == 3
            && next.len() == 3
            && t.as_bytes()[0].is_ascii_alphabetic()
            && t.as_bytes()[1].is_ascii_digit()
            && t.as_bytes()[2].is_ascii_alphabetic()
            && next.as_bytes()[0].is_ascii_digit()
            && next.as_bytes()[1].is_ascii_alphabetic()
            && next.as_bytes()[2].is_ascii_digit()
        {
            return true;
        }
    }
    false
}
