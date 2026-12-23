// SPDX-License-Identifier: MPL-2.0
//! Ids and text: what is valid, and how text is cut and cleaned.

use super::{
    IMAGE_ID_LEN, IMPORT_JOB_LEN, MAX_DRAFT_KEY, MAX_MODEL_ID, PHOTO_REQUEST_LEN, QUEUED_ID_LEN, RUN_ID_LEN,
    SCRIPT_ID_HEX, SEND_KEY_LEN, WORKTREE_ID_LEN,
};

// ---- Ids ----

/// Ids that arrive in requests and become part of a path: `^[a-f0-9]{1,40}$`.
pub fn is_valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A folder id: `^f[a-f0-9]{12}$`.
pub fn is_valid_folder_id(id: &str) -> bool {
    id.len() == 13
        && id.starts_with('f')
        && id[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A thread id or an approval token: 32 lowercase hex digits.
pub fn is_valid_thread_id(id: &str) -> bool {
    id.len() == 32 && is_valid_id(id)
}

/// A session id: `^s[cx][a-f0-9]{32}$`.
pub fn is_valid_session_id(id: &str) -> bool {
    id.len() == 34
        && (id.starts_with("sc") || id.starts_with("sx"))
        && id[2..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---- Text ----

/// `s` cut to at most `max` bytes, at a character boundary.
pub fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The last at most `max` bytes of `s`, starting at a character boundary.
pub fn tail(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

/// `s` cut to at most `max` bytes by dropping its start: `…` and its end,
/// at a character boundary (a long path keeps its file name).
pub fn cut_left(s: &str, max: usize) -> String {
    const MORE: &str = "…";
    if s.len() <= max {
        return s.to_owned();
    }
    if max < MORE.len() {
        return String::new();
    }
    format!("{MORE}{}", tail(s, max - MORE.len()))
}

/// Whether `c` is stripped from agent-produced text before it leaves the
/// host: C0 and C1 controls except `\n` and `\t`, and the bidi controls.
pub fn is_stripped_char(c: char) -> bool {
    match c {
        '\n' | '\t' => false,
        '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => true,
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => true,
        _ => false,
    }
}

/// `s` without the characters [`is_stripped_char`] names.
pub fn clean(s: &str) -> String {
    s.chars().filter(|&c| !is_stripped_char(c)).collect()
}

/// Agent-produced text made safe to send: cleaned, then cut to `max` bytes.
/// Returns the text and whether it was cut.
pub fn clean_cut(s: &str, max: usize) -> (String, bool) {
    let cleaned = clean(s);
    if cleaned.len() <= max { (cleaned, false) } else { (cut(&cleaned, max).to_owned(), true) }
}

/// The last `max` bytes of cleaned text, and whether anything was dropped.
pub fn clean_tail(s: &str, max: usize) -> (String, bool) {
    let cleaned = clean(s);
    if cleaned.len() <= max { (cleaned, false) } else { (tail(&cleaned, max).to_owned(), true) }
}

/// Whitespace collapsed to single spaces and trimmed (thread summaries).
pub fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A script's id: "s" and [`SCRIPT_ID_HEX`] lowercase hex digits.
pub fn is_valid_script_id(id: &str) -> bool {
    id.len() == SCRIPT_ID_HEX + 1 && id.strip_prefix('s').is_some_and(is_valid_id)
}

/// A run's id: [`RUN_ID_LEN`] lowercase hex digits.
pub fn is_valid_run_id(id: &str) -> bool {
    id.len() == RUN_ID_LEN && is_valid_id(id)
}

/// A queued message's id: [`QUEUED_ID_LEN`] lowercase hex digits.
pub fn is_valid_queued_id(id: &str) -> bool {
    id.len() == QUEUED_ID_LEN && is_valid_id(id)
}

/// An image id: [`IMAGE_ID_LEN`] lowercase hex digits.
pub fn is_valid_image_id(id: &str) -> bool {
    id.len() == IMAGE_ID_LEN && is_valid_id(id)
}

/// A message's key: [`SEND_KEY_LEN`] lowercase hex digits.
pub fn is_valid_send_key(key: &str) -> bool {
    key.len() == SEND_KEY_LEN && is_valid_id(key)
}

/// An import job's id: [`IMPORT_JOB_LEN`] lowercase hex digits; a
/// source-control job's ([`GIT_JOB_LEN`]) has the same form.
pub fn is_valid_job_id(id: &str) -> bool {
    id.len() == IMPORT_JOB_LEN && is_valid_id(id)
}

/// A worktree's id: [`WORKTREE_ID_LEN`] lowercase hex digits.
pub fn is_valid_worktree_id(id: &str) -> bool {
    id.len() == WORKTREE_ID_LEN && is_valid_id(id)
}

/// A `ui.photo` request: [`PHOTO_REQUEST_LEN`] lowercase hex digits.
pub fn is_valid_photo_request(request: &str) -> bool {
    request.len() == PHOTO_REQUEST_LEN && is_valid_id(request)
}

/// A draft key: a thread id, or `new:` and a folder id.
pub fn is_valid_draft_key(key: &str) -> bool {
    key.len() <= MAX_DRAFT_KEY
        && (is_valid_thread_id(key) || key.strip_prefix("new:").is_some_and(is_valid_folder_id))
}

/// A model id a user typed (§Q7): one argv element, never a flag. At most
/// [`MAX_MODEL_ID`] bytes, no whitespace or control character, not starting with `-`.
pub fn is_valid_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_MODEL_ID
        && !id.starts_with('-')
        && !id.chars().any(|c| c.is_whitespace() || c.is_control() || is_stripped_char(c))
}
