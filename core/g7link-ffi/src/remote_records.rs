// SPDX-License-Identifier: MPL-2.0
//! Records of remote input: text fields and the route input takes.

use g7link_core as core;

/// What has the keyboard focus on a PC, for the phone's typing box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TextFieldKind {
    /// A text field the PC reads: the typing box mirrors it.
    Mirror,
    /// Takes text, but its app doesn't share it.
    Opaque,
    /// A password field.
    Secret,
    /// Nothing that takes text.
    None,
}

impl From<core::TextFieldKind> for TextFieldKind {
    fn from(kind: core::TextFieldKind) -> Self {
        match kind {
            core::TextFieldKind::Mirror => TextFieldKind::Mirror,
            core::TextFieldKind::Opaque => TextFieldKind::Opaque,
            core::TextFieldKind::Secret => TextFieldKind::Secret,
            core::TextFieldKind::None => TextFieldKind::None,
        }
    }
}

/// The field that has the focus on a PC (`input.text_state`). Offsets count
/// Unicode code points.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextFieldState {
    /// Changes each time the focus moves; `remote_edit` and `remote_caret` carry it.
    pub focus: u32,
    /// The same each time the focus comes back to this field; 0 when unknown.
    pub field: u64,
    /// Changes when the PC doubts what the phone typed into this field.
    pub epoch: u32,
    pub rev: u32,
    /// The last edit `seq` from this phone that ran before the text was read.
    pub applied: u32,
    pub kind: TextFieldKind,
    pub app: Option<String>,
    pub label: Option<String>,
    /// The PC knows only the window, not the field.
    pub window: bool,
    pub multiline: bool,
    /// Where `before` starts in the field.
    pub start: u32,
    pub before: String,
    pub after: String,
    /// Where the selection starts, when there is one (the caret is its other end).
    pub anchor: Option<u32>,
    pub more_before: bool,
    pub more_after: bool,
    /// The focused app's icon, to fetch with `remote_app_icon` (cache by it:
    /// a changed icon has another key).
    pub icon: Option<String>,
}

/// Never prints the field's text or label.
impl std::fmt::Debug for TextFieldState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextFieldState")
            .field("focus", &self.focus)
            .field("field", &self.field)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl From<core::RemoteTextState> for TextFieldState {
    fn from(state: core::RemoteTextState) -> Self {
        TextFieldState {
            focus: state.focus,
            field: state.field,
            epoch: state.epoch,
            rev: state.rev,
            applied: state.applied,
            kind: state.kind.into(),
            app: state.app,
            label: state.label,
            window: state.window,
            multiline: state.multiline,
            start: state.start,
            before: state.before,
            after: state.after,
            anchor: state.anchor,
            more_before: state.more_before,
            more_after: state.more_after,
            icon: state.icon,
        }
    }
}

/// The route the user picked for a PC's touchpad (`set_remote_route`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemoteRoute {
    /// The faster of the two, measured.
    Auto,
    /// The session; the Bluetooth link only when there's none.
    Network,
    /// The Bluetooth link; the session only when it's down.
    Bluetooth,
}

impl From<RemoteRoute> for core::RemoteRoute {
    fn from(route: RemoteRoute) -> Self {
        match route {
            RemoteRoute::Auto => core::RemoteRoute::Auto,
            RemoteRoute::Network => core::RemoteRoute::Network,
            RemoteRoute::Bluetooth => core::RemoteRoute::Bluetooth,
        }
    }
}

impl From<core::RemoteRoute> for RemoteRoute {
    fn from(route: core::RemoteRoute) -> Self {
        match route {
            core::RemoteRoute::Auto => RemoteRoute::Auto,
            core::RemoteRoute::Network => RemoteRoute::Network,
            core::RemoteRoute::Bluetooth => RemoteRoute::Bluetooth,
        }
    }
}

/// The way touchpad input reaches a PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemotePath {
    Session,
    Ble,
}

impl From<core::RemotePath> for RemotePath {
    fn from(path: core::RemotePath) -> Self {
        match path {
            core::RemotePath::Session => RemotePath::Session,
            core::RemotePath::Ble => RemotePath::Ble,
        }
    }
}

/// Where a PC's touchpad route stands (`remote_route_state`,
/// `Event::RemoteRouteChanged`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RouteState {
    pub route: RemoteRoute,
    /// The path input takes now; None when neither is up.
    pub active: Option<RemotePath>,
    /// The chosen route's path is down and the other one is used.
    pub fallback: bool,
    pub session_rtt_ms: Option<u32>,
    pub ble_rtt_ms: Option<u32>,
    /// The PC offers `ble.remote`: the picker applies.
    pub ble_remote: bool,
    /// A Bluetooth link with that PC is up.
    pub ble_linked: bool,
}

impl From<core::RouteState> for RouteState {
    fn from(state: core::RouteState) -> Self {
        RouteState {
            route: state.route.into(),
            active: state.active.map(Into::into),
            fallback: state.fallback,
            session_rtt_ms: state.session_rtt_ms,
            ble_rtt_ms: state.ble_rtt_ms,
            ble_remote: state.ble_remote,
            ble_linked: state.ble_linked,
        }
    }
}
