// SPDX-License-Identifier: GPL-3.0-or-later
//! A shared field's text, caret and selection: reading and placing them, and what
//! describes the field.

use std::collections::HashMap;

use g7link_core::{TextFieldKind, remote_limits};
use zbus::zvariant::OwnedObjectPath;

use super::bus::{
    ACCESSIBLE, DOCUMENT, HYPERLINK, HYPERTEXT, ROLE_DOCUMENT_WEB, ROLE_PARAGRAPH, TEXT, call, parent,
    property, reader, role,
};
use super::follow::focused_window;
use super::{MAX_ANCESTORS, Object, focus};
use crate::sys::field_identity::StableKey;
use crate::sys::rich_text::{self, Flat, Link, Node};

/// Roles that start a line of their own in a rich field: list, list item,
/// paragraph, heading, section, block quote, article.
const BLOCK_ROLES: [u32; 7] = [31, 32, ROLE_PARAGRAPH, 83, 85, 105, 109];
/// Characters read before and after the caret of a shared field, before
/// cutting to the protocol's byte limits.
const READ_BEFORE: i32 = 2048;
const READ_AFTER: i32 = 512;

pub(super) struct FieldText {
    pub(super) start: u32,
    pub(super) before: String,
    pub(super) after: String,
    pub(super) anchor: Option<u32>,
    pub(super) more_before: bool,
    pub(super) more_after: bool,
    /// For a rich field, the objects its text came from.
    pub(super) pieces: Vec<Object>,
}

pub(super) fn read_text(conn: &zbus::blocking::Connection, object: &Object) -> Option<FieldText> {
    let caret = property::<i32>(conn, object, TEXT, "CaretOffset")?.max(0);
    let count = property::<i32>(conn, object, TEXT, "CharacterCount")?.max(caret);
    let from = caret.saturating_sub(READ_BEFORE).max(0);
    let to = caret.saturating_add(READ_AFTER).min(count);
    let before: String = call(conn, object, TEXT, "GetText", &(from, caret))?;
    let after: String = call(conn, object, TEXT, "GetText", &(caret, to))?;
    if before.contains(rich_text::EMBEDDED) || after.contains(rich_text::EMBEDDED) {
        return read_rich_text(conn, object);
    }
    let selections = call::<i32>(conn, object, TEXT, "GetNSelections", &()).unwrap_or(0);
    let anchor = if selections > 0 {
        call::<(i32, i32)>(conn, object, TEXT, "GetSelection", &(0i32,))
            .filter(|(s, e)| s != e)
            .map(|(s, e)| if e == caret { s } else { e })
            .and_then(|anchor| u32::try_from(anchor).ok())
    } else {
        None
    };
    let (Ok(from), Ok(to), Ok(count)) = (u32::try_from(from), u32::try_from(to), u32::try_from(count)) else {
        return None;
    };
    Some(window_around(before, after, from, to, count, anchor, Vec::new()))
}

/// The text read around the caret, `from..to` of `count`, cut to what a
/// state carries.
fn window_around(
    before: String,
    after: String,
    from: u32,
    to: u32,
    count: u32,
    anchor: Option<u32>,
    pieces: Vec<Object>,
) -> FieldText {
    let (before, dropped) = cut_front(&before, remote_limits::MAX_STATE_BEFORE);
    let after_len = after.chars().count();
    let after = cut(&after, remote_limits::MAX_STATE_AFTER);
    let start = from.saturating_add(dropped);
    FieldText {
        start,
        more_before: start > 0,
        more_after: to < count || after.chars().count() < after_len,
        before,
        after,
        anchor,
        pieces,
    }
}

/// A rich field (a browser's contenteditable): its paragraphs read as one
/// text, the caret found in the paragraph that has it. `None` makes it a field
/// whose text isn't shared.
fn read_rich_text(conn: &zbus::blocking::Connection, object: &Object) -> Option<FieldText> {
    let (flat, objects) = flatten(conn, object)?;
    let (owner, local) = caret_in(conn, object, &objects, 0)?;
    let caret = flat.to_flat(owner, local)?;
    let chars: Vec<char> = flat.text.chars().collect();
    let count = u32::try_from(chars.len()).ok()?;
    let caret = caret.min(count);
    let from = caret.saturating_sub(READ_BEFORE as u32);
    let to = caret.saturating_add(READ_AFTER as u32).min(count);
    let before: String = chars[from as usize..caret as usize].iter().collect();
    let after: String = chars[caret as usize..to as usize].iter().collect();
    Some(window_around(before, after, from, to, count, None, objects))
}

/// Reads `field` and the objects its U+FFFCs stand for, as one text, with the
/// objects in the order [`rich_text::flatten`] numbers them.
fn flatten(conn: &zbus::blocking::Connection, field: &Object) -> Option<(Flat, Vec<Object>)> {
    let mut objects = Vec::new();
    let root = read_node(conn, field, 0, &mut objects)?;
    let flat = rich_text::flatten(&root)?;
    (flat.objects() == objects.len()).then_some((flat, objects))
}

fn read_node(
    conn: &zbus::blocking::Connection,
    object: &Object,
    depth: usize,
    objects: &mut Vec<Object>,
) -> Option<Node> {
    if depth > rich_text::MAX_DEPTH || objects.len() >= rich_text::MAX_OBJECTS {
        return None;
    }
    objects.push(object.clone());
    let Some(count) = property::<i32>(conn, object, TEXT, "CharacterCount") else {
        // An embedded object with no text (a picture): nothing on the line.
        return (depth > 0).then(|| Node { text: String::new(), links: Vec::new() });
    };
    if usize::try_from(count).ok()? > rich_text::MAX_CHARS {
        return None;
    }
    let text: String = call(conn, object, TEXT, "GetText", &(0i32, count))?;
    let mut children = Vec::new();
    if text.contains(rich_text::EMBEDDED) {
        let n = call::<i32>(conn, object, HYPERTEXT, "GetNLinks", &())?;
        if usize::try_from(n).ok()? > rich_text::MAX_OBJECTS {
            return None;
        }
        for i in 0..n {
            let link = object_at(call(conn, object, HYPERTEXT, "GetLink", &(i,))?);
            let at = u32::try_from(property::<i32>(conn, &link, HYPERLINK, "StartIndex")?).ok()?;
            let child = object_at(call(conn, &link, HYPERLINK, "GetObject", &(0i32,))?);
            let block = role(conn, &child).is_some_and(|role| BLOCK_ROLES.contains(&role));
            children.push((at, block, child));
        }
        // In the text's order, as `rich_text::flatten` numbers them.
        children.sort_by_key(|(at, ..)| *at);
    }
    let mut links = Vec::with_capacity(children.len());
    for (at, block, child) in children {
        let node = read_node(conn, &child, depth + 1, objects)?;
        links.push(Link { at, block, node });
    }
    Some(Node { text, links })
}

pub(super) fn object_at((sender, path): (String, OwnedObjectPath)) -> Object {
    Object { sender, path: path.to_string() }
}

/// Which of `objects` has the caret, and where in it: from the field down
/// through the object whose U+FFFC the caret is at (or just after).
fn caret_in(
    conn: &zbus::blocking::Connection,
    object: &Object,
    objects: &[Object],
    depth: usize,
) -> Option<(usize, u32)> {
    let owner = objects.iter().position(|o| o == object)?;
    // An object that doesn't have the caret says -1.
    let caret = u32::try_from(property::<i32>(conn, object, TEXT, "CaretOffset")?).ok()?;
    if depth >= rich_text::MAX_DEPTH {
        return Some((owner, caret));
    }
    let embedded_at = |offset: u32| -> Option<Object> {
        let offset = i32::try_from(offset).ok()?;
        let text: String = call(conn, object, TEXT, "GetText", &(offset, offset + 1))?;
        if !text.starts_with(rich_text::EMBEDDED) {
            return None;
        }
        let index = call::<i32>(conn, object, HYPERTEXT, "GetLinkIndex", &(offset,)).filter(|&i| i >= 0)?;
        let link = object_at(call(conn, object, HYPERTEXT, "GetLink", &(index,))?);
        Some(object_at(call(conn, &link, HYPERLINK, "GetObject", &(0i32,))?))
    };
    // The caret is in the object at it, or the one just before it; when
    // neither says, the start of the first or the end of the second.
    let here = embedded_at(caret);
    let before = caret.checked_sub(1).and_then(embedded_at);
    for child in here.iter().chain(&before) {
        if let Some(found) = caret_in(conn, child, objects, depth + 1) {
            return Some(found);
        }
    }
    if let Some(child) = here.and_then(|child| objects.iter().position(|o| *o == child)) {
        return Some((child, 0));
    }
    if let Some(child) = before {
        let end = u32::try_from(property::<i32>(conn, &child, TEXT, "CharacterCount")?).ok()?;
        return Some((objects.iter().position(|o| *o == child)?, end));
    }
    Some((owner, caret))
}

/// Selects `start..end` of the focused field (or puts the caret at `start`
/// when they're equal), when `focus` still has it and its text is shared. In
/// a rich field, a range across paragraphs isn't selected: the caller moves
/// there with the keys instead.
pub fn select(focus_id: u32, start: u32, end: u32) -> bool {
    let Some((field, rich)) = mirrored(focus_id) else { return false };
    let Some(conn) = reader() else { return false };
    let flat = if rich {
        match flatten(&conn, &field) {
            Some(flat) => Some(flat),
            None => return false,
        }
    } else {
        None
    };
    let locate = |at: u32| -> Option<(Object, i32)> {
        match &flat {
            Some((flat, objects)) => {
                let (owner, local) = flat.to_local(at)?;
                Some((objects.get(owner)?.clone(), i32::try_from(local).ok()?))
            }
            None => Some((field.clone(), i32::try_from(at).ok()?)),
        }
    };
    let caret_only = start == end;
    let Some((object, start)) = locate(start) else { return false };
    if caret_only {
        return call::<bool>(&conn, &object, TEXT, "SetCaretOffset", &(start,)).unwrap_or(false);
    }
    let Some((end_object, end)) = locate(end) else { return false };
    if end_object != object {
        return false;
    }
    call::<bool>(&conn, &object, TEXT, "SetSelection", &(0i32, start, end)).unwrap_or(false)
        || call::<bool>(&conn, &object, TEXT, "AddSelection", &(start, end)).unwrap_or(false)
}

/// Places the caret of the focused field at `caret`, selecting from
/// `anchor`, when `focus` still has it and its text is shared.
pub fn set_caret(focus_id: u32, caret: u32, anchor: u32) -> bool {
    if caret == anchor {
        return select(focus_id, caret, caret);
    }
    select(focus_id, caret.min(anchor), caret.max(anchor))
}

/// Where the caret of the focused field is, when `focus` still has it and
/// its text is shared.
pub fn caret_offset(focus_id: u32) -> Option<u32> {
    let (field, rich) = mirrored(focus_id)?;
    let conn = reader()?;
    if rich {
        let (flat, objects) = flatten(&conn, &field)?;
        let (owner, local) = caret_in(&conn, &field, &objects, 0)?;
        return flat.to_flat(owner, local);
    }
    property::<i32>(&conn, &field, TEXT, "CaretOffset").and_then(|caret| u32::try_from(caret).ok())
}

/// The focused field, when `focus` still has it and its text is shared, and
/// whether it's a rich one.
fn mirrored(focus_id: u32) -> Option<(Object, bool)> {
    let focus = focus();
    (focus.id == focus_id && focus.kind == TextFieldKind::Mirror)
        .then(|| focus.object.clone().map(|object| (object, !focus.pieces.is_empty())))
        .flatten()
}

/// What describes the field at `object`, for finding it again. A paragraph
/// of a document is the document.
pub(super) fn stable_key(conn: &zbus::blocking::Connection, object: &Object, role: u32) -> StableKey {
    let mut target = object.clone();
    let mut role = role;
    for _ in 0..4 {
        if role != ROLE_PARAGRAPH {
            break;
        }
        let Some(parent) = parent(conn, &target) else { break };
        role = self::role(conn, &parent).unwrap_or(0);
        target = parent;
    }
    let name = property::<String>(conn, &target, ACCESSIBLE, "Name").unwrap_or_default();
    let description = property::<String>(conn, &target, ACCESSIBLE, "Description").unwrap_or_default();
    let id = call::<HashMap<String, String>>(conn, &target, ACCESSIBLE, "GetAttributes", &())
        .and_then(|mut attributes| attributes.remove("id"))
        .unwrap_or_default();
    let app = call::<(String, OwnedObjectPath)>(conn, &target, ACCESSIBLE, "GetApplication", &())
        .and_then(|(sender, path)| {
            property::<String>(conn, &Object { sender, path: path.to_string() }, ACCESSIBLE, "Name")
        })
        .unwrap_or_default();
    let window = focused_window().map(|window| window.id);
    let doc = document_url(conn, &target);
    let mut path = Vec::new();
    if name.is_empty() && id.is_empty() {
        let mut at = target.clone();
        for _ in 0..4 {
            let Some(index) = call::<i32>(conn, &at, ACCESSIBLE, "GetIndexInParent", &()) else { break };
            path.push(index);
            let Some(parent) = parent(conn, &at) else { break };
            at = parent;
        }
    }
    StableKey { app, window, doc, role, name, description, id, path }
}

/// The address of the web page `object` is in, so the same field on two
/// pages or tabs is two fields; empty outside a browser.
fn document_url(conn: &zbus::blocking::Connection, object: &Object) -> String {
    let mut at = object.clone();
    for _ in 0..MAX_ANCESTORS {
        if role(conn, &at) == Some(ROLE_DOCUMENT_WEB) {
            return call::<String>(conn, &at, DOCUMENT, "GetAttributeValue", &("DocURL",))
                .unwrap_or_default();
        }
        let Some(up) = parent(conn, &at) else { break };
        at = up;
    }
    String::new()
}

/// `text` cut to at most `max` bytes, on a character boundary.
pub(super) fn cut(text: &str, max: usize) -> String {
    let end = (0..=max.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    text[..end].to_owned()
}

/// `text` cut to its last `max` bytes, on a character boundary, and how many
/// characters were dropped from the front.
pub(super) fn cut_front(text: &str, max: usize) -> (String, u32) {
    if text.len() <= max {
        return (text.to_owned(), 0);
    }
    let start = (text.len() - max..=text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(text.len());
    let dropped = u32::try_from(text[..start].chars().count()).unwrap_or(u32::MAX);
    (text[start..].to_owned(), dropped)
}
