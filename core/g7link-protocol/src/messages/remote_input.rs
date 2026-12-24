// SPDX-License-Identifier: MPL-2.0
//! Remote input (docs/protocol/remote.md).

use serde::{Deserialize, Serialize};

/// Limits and wire constants of the `input` service (`input.*`,
/// `docs/protocol/remote.md`).
pub mod input {
    /// Largest datagram body accepted after the tag [`crate::DATAGRAM_INPUT`].
    pub const MAX_DATAGRAM_BYTES: usize = 256;
    /// Largest relative pointer step (`dx` or `dy`), in logical pixels.
    pub const MAX_MOVE_DELTA: f32 = 4000.0;
    /// Largest scroll step (`dx` or `dy`), in wheel notches.
    pub const MAX_SCROLL_DELTA: f32 = 200.0;
    /// Most UTF-8 bytes in one `Text` event.
    pub const MAX_TEXT_BYTES: usize = 256;
    /// Most UTF-8 bytes typed by one `Edit`.
    pub const MAX_EDIT_TEXT_BYTES: usize = 1024;
    /// Most characters one `Edit` deletes, or moves the caret by.
    pub const MAX_EDIT_STEPS: u16 = 512;
    /// Most characters one mirrored `Edit` replaces.
    pub const MAX_EDIT_RANGE: u32 = 65_536;
    /// Most UTF-8 bytes of a mirrored field sent before and after its caret.
    pub const MAX_STATE_BEFORE: usize = 4096;
    pub const MAX_STATE_AFTER: usize = 1024;
    /// The same over the Bluetooth link, whose messages are smaller
    /// (docs/protocol/bluetooth.md §4.4); the `SMALL` ones when its ATT MTU is
    /// under [`SMALL_ATT_MTU`].
    pub const MAX_BLE_STATE_BEFORE: usize = 2048;
    pub const MAX_BLE_STATE_AFTER: usize = 512;
    pub const MAX_BLE_STATE_SMALL_BEFORE: usize = 512;
    pub const MAX_BLE_STATE_SMALL_AFTER: usize = 128;
    pub const SMALL_ATT_MTU: u16 = 185;
    /// Most UTF-8 bytes of the app name, and of the field's label, in a text state.
    pub const MAX_STATE_APP: usize = 64;
    pub const MAX_STATE_LABEL: usize = 64;
    /// An app icon's key in a text state: hex digits of a hash of its PNG.
    pub const ICON_KEY_LEN: usize = 16;
    /// Most bytes of an app icon's PNG, and its largest edge in pixels.
    pub const MAX_ICON_BYTES: usize = 16 * 1024;
    pub const MAX_ICON_EDGE: u32 = 256;
    /// What a PC answers an `Edit` or `Caret` meant for a field that no
    /// longer has the focus.
    pub const STALE_FOCUS: &str = "stale focus";
    /// What a PC answers when it couldn't type or press what it was sent.
    pub const NOT_INJECTED: &str = "input not delivered";
    /// Most modifiers on a key press.
    pub const MAX_MODS: usize = 4;
    /// The service, and the operation of the stream that carries pointer
    /// motion when datagrams can't.
    pub const SERVICE: &str = "input";
    pub const OP_MOTION: &str = "motion";
    pub const VERSION: u32 = 1;
}

/// A mouse button on the PC (`docs/protocol/remote.md` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// What to do with a [`MouseButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonAction {
    Down,
    Up,
    Click,
}

/// A modifier held during a [`RemoteInput::Key`] press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMod {
    Ctrl,
    Alt,
    Shift,
    /// The Super (logo) key; `"win"` on the wire.
    Win,
}

/// A presentation remote action (`docs/protocol/remote.md` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideAction {
    Next,
    Previous,
    Start,
    Stop,
    Black,
}

/// Keys and shortcuts accepted by [`RemoteInput::Key`].
pub mod remote_keys {
    use super::KeyMod;

    pub const ENTER: &str = "enter";
    pub const BACKSPACE: &str = "backspace";
    pub const TAB: &str = "tab";
    pub const ESCAPE: &str = "escape";
    pub const SPACE: &str = "space";
    pub const LEFT: &str = "left";
    pub const RIGHT: &str = "right";
    pub const UP: &str = "up";
    pub const DOWN: &str = "down";
    pub const HOME: &str = "home";
    pub const END: &str = "end";
    pub const PAGE_UP: &str = "page_up";
    pub const PAGE_DOWN: &str = "page_down";
    pub const DELETE: &str = "delete";
    pub const F1: &str = "f1";
    pub const F2: &str = "f2";
    pub const F3: &str = "f3";
    pub const F4: &str = "f4";
    pub const F5: &str = "f5";
    pub const F6: &str = "f6";
    pub const F7: &str = "f7";
    pub const F8: &str = "f8";
    pub const F9: &str = "f9";
    pub const F10: &str = "f10";
    pub const F11: &str = "f11";
    pub const F12: &str = "f12";
    pub const WIN: &str = "win";

    pub const NAMED: &[&str] = &[
        ENTER, BACKSPACE, TAB, ESCAPE, SPACE, LEFT, RIGHT, UP, DOWN, HOME, END, PAGE_UP, PAGE_DOWN, DELETE,
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, WIN,
    ];

    /// Common shortcut aliases (`mods` must be empty when using an alias).
    pub const COPY: &str = "copy";
    pub const PASTE: &str = "paste";
    pub const CUT: &str = "cut";
    pub const UNDO: &str = "undo";
    pub const SELECT_ALL: &str = "select_all";
    pub const TASK_VIEW: &str = "task_view";
    pub const LOCK: &str = "lock";

    pub const SHORTCUTS: &[&str] = &[COPY, PASTE, CUT, UNDO, SELECT_ALL, TASK_VIEW, LOCK];

    /// Whether `key` and `mods` form a valid [`super::RemoteInput::Key`].
    pub fn is_valid(key: &str, mods: &[KeyMod]) -> bool {
        if mods.len() > super::input::MAX_MODS {
            return false;
        }
        // Reject duplicate modifiers.
        for (i, m) in mods.iter().enumerate() {
            if mods[i + 1..].contains(m) {
                return false;
            }
        }
        if NAMED.contains(&key) {
            return true;
        }
        if SHORTCUTS.contains(&key) {
            return mods.is_empty();
        }
        // Single ASCII lowercase letter or digit is valid when combined with at
        // least one modifier (e.g. Ctrl+C, Super+L, Alt+1).
        if let [b] = key.as_bytes() {
            return !mods.is_empty() && (b.is_ascii_lowercase() || b.is_ascii_digit());
        }
        false
    }
}

/// Body of `input.text_focus` (PC → phone): whether what has the keyboard
/// focus on the PC takes text, so the phone can open its keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTextFocus {
    pub editable: bool,
}

/// Body of `input.text_watch` (phone → PC, one way): the phone's typing field
/// is open (`on`) or closed. A PC sends `input.text_state` only to phones
/// that watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTextWatch {
    pub on: bool,
}

/// What has the keyboard focus on a PC, for a phone's typing field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextFieldKind {
    /// A text field whose text and caret the PC can read: the phone mirrors it.
    Mirror,
    /// Takes text, but its app doesn't share it (or it's a terminal): the
    /// phone keeps only what it typed since the last change on the PC.
    Opaque,
    /// A password field: nothing is read or sent.
    Secret,
    /// Nothing that takes text has the focus.
    None,
}

/// Body of `input.text_state` (PC → phone, one way): the field that has the
/// focus on the PC, sent to phones that watch (`input.text_watch`) when it
/// changes. Character offsets count Unicode scalar values.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTextState {
    /// Changes each time the focus moves to another object.
    pub focus: u32,
    /// Which field this is: the same each time the focus comes back to it,
    /// 0 when the PC can't tell. Means nothing off the PC.
    #[serde(default)]
    pub field: u64,
    /// Changes when the PC has reason to think a phone's own record of what
    /// it typed into this field is wrong (someone typed or clicked on the PC).
    #[serde(default)]
    pub epoch: u32,
    /// Counts states sent for one focus.
    pub rev: u32,
    /// The last `Edit` or `Caret` `seq` from this phone that ran before the
    /// text was read (0 for none).
    pub applied: u32,
    pub kind: TextFieldKind,
    /// The focused app's name, for the phone's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The field's own name ("Search"), or the window's title when `window`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The PC knows only the window that has the focus, not the field in it.
    #[serde(default)]
    pub window: bool,
    /// The field takes more than one line.
    #[serde(default)]
    pub multiline: bool,
    /// Only for [`TextFieldKind::Mirror`]: the offset of `before`'s first
    /// character in the field, the text before and after the caret (cut to
    /// [`input::MAX_STATE_BEFORE`] and [`input::MAX_STATE_AFTER`] bytes),
    /// and where the selection starts when there is one (the caret is its
    /// other end).
    #[serde(default)]
    pub start: u32,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<u32>,
    /// The field has more text before `before` or after `after`.
    #[serde(default)]
    pub more_before: bool,
    #[serde(default)]
    pub more_after: bool,
    /// The focused app's icon, to fetch with `input.app_icon` (PCs that
    /// offer `input.app_icon`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Never prints the field's text (protocol v1 §11).
impl std::fmt::Debug for RemoteTextState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteTextState")
            .field("focus", &self.focus)
            .field("field", &self.field)
            .field("epoch", &self.epoch)
            .field("rev", &self.rev)
            .field("applied", &self.applied)
            .field("kind", &self.kind)
            .field("before_bytes", &self.before.len())
            .field("after_bytes", &self.after.len())
            .finish_non_exhaustive()
    }
}

impl RemoteTextState {
    /// The caret's offset in the field.
    pub fn caret(&self) -> u32 {
        let before = u32::try_from(self.before.chars().count()).unwrap_or(u32::MAX);
        self.start.saturating_add(before)
    }

    pub fn is_valid(&self) -> bool {
        let mirrored = self.kind == TextFieldKind::Mirror;
        self.before.len() <= input::MAX_STATE_BEFORE
            && self.after.len() <= input::MAX_STATE_AFTER
            && self.app.as_ref().is_none_or(|app| app.len() <= input::MAX_STATE_APP)
            && self.label.as_ref().is_none_or(|label| label.len() <= input::MAX_STATE_LABEL)
            && (!self.window || matches!(self.kind, TextFieldKind::Opaque | TextFieldKind::None))
            && (mirrored || (self.before.is_empty() && self.after.is_empty() && self.anchor.is_none()))
            && !self.before.contains('\0')
            && !self.after.contains('\0')
            && self.icon.as_deref().is_none_or(is_icon_key)
    }

    /// This state with at most `max_before` bytes of `before` (its end) and
    /// `max_after` of `after` (its start), cut on character boundaries:
    /// `start` moves by the characters dropped, and `more_before` and
    /// `more_after` say what was. The caret and `anchor` stay where they are.
    pub fn trimmed(&self, max_before: usize, max_after: usize) -> Self {
        let mut state = self.clone();
        if state.before.len() > max_before {
            let (before, dropped) = cut_text_front(&state.before, max_before);
            state.before = before.to_owned();
            state.start = state.start.saturating_add(dropped);
            state.more_before = true;
        }
        if state.after.len() > max_after {
            state.after = cut_text(&state.after, max_after).to_owned();
            state.more_after = true;
        }
        state
    }
}

/// `text` cut to at most `max` bytes, on a character boundary.
pub fn cut_text(text: &str, max: usize) -> &str {
    let end = (0..=max.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    &text[..end]
}

/// `text` cut to its last `max` bytes, on a character boundary, and how many
/// characters were dropped from the front.
pub fn cut_text_front(text: &str, max: usize) -> (&str, u32) {
    if text.len() <= max {
        return (text, 0);
    }
    let start = (text.len() - max..=text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(text.len());
    let dropped = u32::try_from(text[..start].chars().count()).unwrap_or(u32::MAX);
    (&text[start..], dropped)
}

/// Whether `key` looks like an app icon's key in a text state.
pub fn is_icon_key(key: &str) -> bool {
    key.len() == input::ICON_KEY_LEN && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Body of `input.app_icon` (phone → PC): the icon a text state named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAppIcon {
    pub key: String,
}

/// Reply to `input.app_icon`: the icon as a PNG.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAppIconData {
    #[serde(with = "serde_bytes")]
    pub png: Vec<u8>,
}

impl std::fmt::Debug for RemoteAppIconData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteAppIconData").field("png_bytes", &self.png.len()).finish()
    }
}

impl RemoteAppIconData {
    pub fn is_valid(&self) -> bool {
        self.png.len() <= input::MAX_ICON_BYTES && self.png.starts_with(b"\x89PNG\r\n\x1a\n")
    }
}

/// An input event sent from a phone to a PC (`docs/protocol/remote.md`).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum RemoteInput {
    /// Relative pointer motion in logical pixels (`dx` right, `dy` down).
    /// Travels in QUIC datagrams (or the `input/motion` stream), never in an
    /// `input.event` request.
    Move { dx: f32, dy: f32 },
    /// Mouse button press, release or click.
    Button { button: MouseButton, action: ButtonAction },
    /// Smooth or stepped scroll in wheel notches (`dx` right, `dy` vertical).
    Scroll { dx: f32, dy: f32 },
    /// Typed Unicode text.
    Text { text: String },
    /// A named key, modified key, or shortcut.
    Key {
        key: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mods: Vec<KeyMod>,
    },
    /// A presentation remote action.
    Slide { action: SlideAction },
    /// Laser pointer position on the PC's primary screen (`0.0..=1.0`).
    Laser {
        on: bool,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    /// One change to the PC's focused text, to a PC that offers
    /// `input.text_mirror`. Either `range` replaces those characters of a
    /// mirrored field with `text`, or the caret moves `moves` characters
    /// (negative: left), `backspaces` characters before it are deleted, and
    /// `text` is typed. A new line in `text` is Shift+Enter, as in a chat box.
    /// Turned away with [`input::STALE_FOCUS`] when `focus` isn't the PC's
    /// focus any more (0 matches any).
    Edit {
        focus: u32,
        seq: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<(u32, u32)>,
        #[serde(default, skip_serializing_if = "is_zero_i32")]
        moves: i32,
        #[serde(default, skip_serializing_if = "is_zero_u16")]
        backspaces: u16,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    /// Places the caret of a mirrored field at `caret`, selecting from
    /// `anchor` (equal to `caret` for no selection).
    Caret { focus: u32, seq: u32, caret: u32, anchor: u32 },
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

fn is_zero_u16(value: &u16) -> bool {
    *value == 0
}

/// Never prints typed text (protocol v1 §11).
impl std::fmt::Debug for RemoteInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoteInput::Move { dx, dy } => write!(f, "Move({dx}, {dy})"),
            RemoteInput::Button { button, action } => write!(f, "Button({button:?}, {action:?})"),
            RemoteInput::Scroll { dx, dy } => write!(f, "Scroll({dx}, {dy})"),
            RemoteInput::Text { text } => write!(f, "Text({} bytes)", text.len()),
            RemoteInput::Key { key, mods } if mods.is_empty() => write!(f, "Key({key})"),
            RemoteInput::Key { key, mods } => write!(f, "Key({mods:?}+{key})"),
            RemoteInput::Slide { action } => write!(f, "Slide({action:?})"),
            RemoteInput::Laser { on: false, .. } => f.write_str("Laser(off)"),
            RemoteInput::Laser { on: true, x, y } => write!(f, "Laser({x}, {y})"),
            RemoteInput::Edit { focus, seq, range, moves, backspaces, text } => write!(
                f,
                "Edit(focus {focus}, seq {seq}, range {range:?}, moves {moves}, backspaces {backspaces}, {} bytes)",
                text.len()
            ),
            RemoteInput::Caret { focus, seq, caret, anchor } => {
                write!(f, "Caret(focus {focus}, seq {seq}, {anchor}..{caret})")
            }
        }
    }
}

impl RemoteInput {
    pub fn is_valid(&self) -> bool {
        match self {
            RemoteInput::Move { dx, dy } => {
                dx.is_finite()
                    && dy.is_finite()
                    && dx.abs() <= input::MAX_MOVE_DELTA
                    && dy.abs() <= input::MAX_MOVE_DELTA
            }
            RemoteInput::Button { .. } => true,
            RemoteInput::Scroll { dx, dy } => {
                dx.is_finite()
                    && dy.is_finite()
                    && dx.abs() <= input::MAX_SCROLL_DELTA
                    && dy.abs() <= input::MAX_SCROLL_DELTA
            }
            RemoteInput::Text { text } => {
                !text.is_empty() && text.len() <= input::MAX_TEXT_BYTES && !text.chars().any(char::is_control)
            }
            RemoteInput::Key { key, mods } => remote_keys::is_valid(key, mods),
            RemoteInput::Slide { .. } => true,
            RemoteInput::Laser { on, x, y } => {
                x.is_finite()
                    && y.is_finite()
                    && (!*on || ((0.0..=1.0).contains(x) && (0.0..=1.0).contains(y)))
            }
            RemoteInput::Edit { range, moves, backspaces, text, .. } => {
                let steps = i32::from(input::MAX_EDIT_STEPS);
                let text_ok = text.len() <= input::MAX_EDIT_TEXT_BYTES
                    && !text.chars().any(|c| c.is_control() && c != '\n' && c != '\t');
                let change_ok = match range {
                    Some((start, end)) => {
                        start <= end
                            && end - start <= input::MAX_EDIT_RANGE
                            && *moves == 0
                            && *backspaces == 0
                    }
                    None => {
                        (-steps..=steps).contains(moves)
                            && *backspaces <= input::MAX_EDIT_STEPS
                            && (*moves != 0 || *backspaces != 0 || !text.is_empty())
                    }
                };
                text_ok && change_ok
            }
            RemoteInput::Caret { .. } => true,
        }
    }

    /// Whether this event may travel in a lossy QUIC datagram.
    pub fn is_datagram_allowed(&self) -> bool {
        matches!(self, RemoteInput::Move { .. } | RemoteInput::Scroll { .. } | RemoteInput::Laser { .. })
    }

    /// Whether this event may travel in an `input.event` request on the
    /// input lane. Pointer motion (`Move`) never does.
    pub fn is_lane_allowed(&self) -> bool {
        !matches!(self, RemoteInput::Move { .. })
    }

    /// Encodes a datagram prefixed with [`crate::DATAGRAM_INPUT`].
    pub fn to_datagram(&self) -> Vec<u8> {
        let mut out = vec![crate::DATAGRAM_INPUT];
        let _ = ciborium::into_writer(self, &mut out);
        out
    }

    /// Decodes and validates a datagram prefixed with [`crate::DATAGRAM_INPUT`].
    pub fn from_datagram(bytes: &[u8]) -> Result<Self, crate::ProtocolError> {
        if bytes.first().copied() != Some(crate::DATAGRAM_INPUT) {
            return Err(crate::ProtocolError::BadMessage("unknown datagram channel tag".into()));
        }
        let body = &bytes[1..];
        if body.is_empty() || body.len() > input::MAX_DATAGRAM_BYTES {
            return Err(crate::ProtocolError::FrameTooLarge(body.len()));
        }
        let input: Self =
            ciborium::from_reader(body).map_err(|e| crate::ProtocolError::BadMessage(e.to_string()))?;
        if !input.is_valid() || !input.is_datagram_allowed() {
            return Err(crate::ProtocolError::BadMessage("invalid remote input datagram".into()));
        }
        Ok(input)
    }
}
