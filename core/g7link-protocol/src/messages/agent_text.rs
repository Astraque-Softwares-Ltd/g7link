// SPDX-License-Identifier: MPL-2.0
//! What agent ids and text may hold, and how text is cleaned.

use super::agent;
use super::agent_sessions::folder_name;
use super::remote_input::{cut_text, cut_text_front};

/// Whether `id` is an agent, folder, thread or token id: 1 to 40 of `[a-z0-9]`.
pub fn is_valid_agent_id(id: &str) -> bool {
    (1..=agent::MAX_ID_BYTES).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

pub(super) fn is_agent_word(word: &str) -> bool {
    (1..=agent::MAX_WORD_BYTES).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(super) fn is_agent_code(code: &str) -> bool {
    (1..=agent::MAX_ERROR_CODE_BYTES).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(super) fn is_agent_item_id(id: &str) -> bool {
    (1..=agent::MAX_ITEM_ID_BYTES).contains(&id.len()) && !id.chars().any(char::is_control)
}

pub(super) fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `id` is an image's id: 32 lowercase hex digits.
pub fn is_agent_image_id(id: &str) -> bool {
    is_lower_hex(id, agent::IMAGE_ID_BYTES)
}

/// Whether `id` is a queued message's id: 16 lowercase hex digits.
pub fn is_agent_queued_id(id: &str) -> bool {
    is_lower_hex(id, agent::QUEUED_ID_BYTES)
}

/// Whether `id` can be a model id passed to an agent's CLI: 1 to 64 bytes,
/// no control characters or white space, not starting with `-` (contract
/// §Q7: it's one argument, never a flag).
pub fn is_model_id(id: &str) -> bool {
    (1..=agent::MAX_MODEL_ID_BYTES).contains(&id.len())
        && !id.starts_with('-')
        && !id.chars().any(|c| c.is_control() || c.is_whitespace() || is_bidi_control(c))
}

/// Whether `effort` is an effort level: 1 to 16 bytes of `[a-z0-9_]`.
pub fn is_effort(effort: &str) -> bool {
    effort.len() <= agent::MAX_EFFORT_BYTES && is_agent_word(effort)
}

/// Image ids a message carries: at most [`agent::MAX_IMAGES`], each an id, none twice.
pub(super) fn is_valid_image_ids(ids: &[String]) -> bool {
    ids.len() <= agent::MAX_IMAGES
        && ids.iter().all(|id| is_agent_image_id(id))
        && ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id))
}

pub(super) fn fits_opt(text: &Option<String>, max: usize) -> bool {
    text.as_ref().is_none_or(|t| t.len() <= max)
}

/// The bidirectional formatting controls agent text may not carry.
pub(super) fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `text` without control characters (keeping `\n` and `\t` when
/// `multiline`) and bidi controls, cut to `max` bytes; and whether it was cut.
pub(super) fn clean_agent_text(text: &str, multiline: bool, max: usize) -> (String, bool) {
    let mut out: String = text
        .chars()
        .filter(|&c| !is_bidi_control(c) && (!c.is_control() || (multiline && matches!(c, '\n' | '\t'))))
        .collect();
    let cut = out.len() > max;
    if cut {
        let end = cut_text(&out, max).len();
        out.truncate(end);
    }
    (out, cut)
}

pub(super) fn clean_line(text: &mut String, max: usize) {
    *text = clean_agent_text(text, false, max).0;
}

pub(super) fn clean_opt(text: &mut Option<String>, multiline: bool, max: usize) -> bool {
    match text.as_deref() {
        Some(t) => {
            let (clean, cut) = clean_agent_text(t, multiline, max);
            *text = Some(clean);
            cut
        }
        None => false,
    }
}

/// An item id that names another item (`group`, `deny_of`, an ask's
/// `item`): cleaned, and kept only while it's still a whole item id. A cut
/// id would name nothing.
pub(super) fn clean_item_ref(id: &mut Option<String>) {
    if let Some(raw) = id.as_deref() {
        let clean = clean_agent_text(raw, false, raw.len()).0;
        *id = is_agent_item_id(&clean).then_some(clean);
    }
}

/// A word (`phase`, `class`) kept only when it's one of `known`: a later
/// word reads as absent rather than failing the message.
pub(super) fn known_word(word: &mut Option<String>, known: &[&str]) {
    if !word.as_deref().is_some_and(|w| known.contains(&w)) {
        *word = None;
    }
}

/// Whether a wire word this build may not know is still a word: absent, or
/// at most [`agent::MAX_WORD_BYTES`].
pub(super) fn fits_word(word: &Option<String>) -> bool {
    fits_opt(word, agent::MAX_WORD_BYTES)
}

/// A tool step's `path` as a phone may see it: one line, relative to the
/// thread's folder, or only the file's name when it looks absolute, was cut
/// from the left (`…/me/x.rs`, the agent host's form of a long absolute
/// path) or climbs out with `..`; at most [`agent::MAX_TOOL_PATH_BYTES`],
/// keeping its end. Whether it was cut.
pub(super) fn clean_tool_path(path: &mut Option<String>) -> bool {
    let Some(raw) = path.as_deref() else { return false };
    let clean = clean_agent_text(raw, false, raw.len()).0;
    let bytes = clean.as_bytes();
    let outside = clean.starts_with(['/', '\\', '~', '…'])
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || clean.split(['/', '\\']).any(|part| part == "..");
    let mut clean = if outside { folder_name(&clean).to_owned() } else { clean };
    let cut = clean.len() > agent::MAX_TOOL_PATH_BYTES;
    if cut {
        let (tail, _) = cut_text_front(&clean, agent::MAX_TOOL_PATH_BYTES - '…'.len_utf8());
        clean = format!("…{tail}");
    }
    *path = (!clean.is_empty()).then_some(clean);
    cut
}
