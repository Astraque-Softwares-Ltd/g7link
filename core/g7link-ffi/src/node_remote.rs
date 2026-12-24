// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: remote input and the deck.

use g7link_core as core;

use crate::ble_records::{BleUseReply, BleUseState};
use crate::control_records::{DeckLayout, DeckState};
use crate::remote_records::{RemoteRoute, RouteState};
use crate::{G7LinkError, G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- Remote input (touchpad, keyboard, presentation) ----

    /// Checks whether a paired PC allows remote mouse/keyboard input from this
    /// phone (`G7LinkError::Denied` when `remote_input` is off on the PC,
    /// which also triggers a one-time confirmation prompt there).
    pub async fn remote_check(&self, id: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_check(id).await?) }).await
    }

    /// Moves a paired PC's mouse cursor by `(dx, dy)` logical pixels over
    /// QUIC datagrams (or the `input/motion` stream fallback).
    pub async fn remote_move(&self, id: String, dx: f32, dy: f32) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_move(id, dx, dy).await?) }).await
    }

    /// Scrolls on a paired PC (`dy` > 0 scrolls down, `dx` > 0 scrolls right,
    /// in wheel notches). When `fast` is true, sends over QUIC datagrams.
    pub async fn remote_scroll(&self, id: String, dx: f32, dy: f32, fast: bool) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move {
            if fast {
                Ok(node.remote_scroll_fast(id, dx, dy).await?)
            } else {
                Ok(node.remote_input(id, core::RemoteInput::Scroll { dx, dy }).await?)
            }
        })
        .await
    }

    /// Presses, releases or clicks a mouse button (`"left"`, `"right"` or
    /// `"middle"`; `action`: `"down"`, `"up"` or `"click"`) on a paired PC.
    pub async fn remote_button(&self, id: String, button: String, action: String) -> Result<()> {
        let id = parse_id(&id)?;
        let button = match button.as_str() {
            "left" => core::MouseButton::Left,
            "right" => core::MouseButton::Right,
            "middle" => core::MouseButton::Middle,
            _ => return Err(G7LinkError::Internal { reason: format!("invalid mouse button: {button}") }),
        };
        let action = match action.as_str() {
            "down" => core::ButtonAction::Down,
            "up" => core::ButtonAction::Up,
            "click" => core::ButtonAction::Click,
            _ => {
                return Err(G7LinkError::Internal { reason: format!("invalid button action: {action}") });
            }
        };
        let node = self.node.clone();
        self.run(
            async move { Ok(node.remote_input(id, core::RemoteInput::Button { button, action }).await?) },
        )
        .await
    }

    /// Types Unicode text on a paired PC.
    pub async fn remote_text(&self, id: String, text: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_input(id, core::RemoteInput::Text { text }).await?) }).await
    }

    /// Whether PC `id` mirrors its focused text field and takes `remote_edit`.
    pub fn remote_mirrors_text(&self, id: String) -> bool {
        parse_id(&id).is_ok_and(|id| self.node.remote_mirrors_text(&id))
    }

    /// The route the user picked for PC `id`'s touchpad. Kept by the app
    /// (per PC): set it at start and on change. The path changes once
    /// nothing is mid-gesture; `Event::RemoteRouteChanged` says when.
    pub fn set_remote_route(&self, id: String, route: RemoteRoute) {
        if let Ok(id) = parse_id(&id)
            && let Err(error) = self.node.set_remote_route(id, route.into())
        {
            tracing::debug!(%error, "couldn't set a touchpad route");
        }
    }

    /// Where PC `id`'s touchpad route stands; a default state for an ID
    /// that isn't a paired device's.
    pub fn remote_route_state(&self, id: String) -> RouteState {
        let state = parse_id(&id).map(|id| self.node.remote_route_state(id)).unwrap_or_default();
        state.into()
    }

    /// A touchpad (touchpad, air mouse or presentation tab) for PC `id`
    /// shows (`active`) or no longer does: while it shows, both paths are
    /// measured every 2 s and Auto picks between them.
    pub fn set_remote_active(&self, id: String, active: bool) {
        if let Ok(id) = parse_id(&id)
            && let Err(error) = self.node.set_remote_active(id, active)
        {
            tracing::debug!(%error, "couldn't follow a touchpad");
        }
    }

    /// Asks PC `id` to keep a Bluetooth link with this phone (`on`) or to
    /// stop, over the session or else the link. With `ask`, a PC whose
    /// `ble_link` toggle is off for this phone may ask its user (at most once
    /// a minute); poll with `ask` false while it's `Asking`. Renew every
    /// 20 s while a touchpad shows: a hold not renewed ends after 45 s.
    /// `Unsupported` for a PC without `ble.remote`, `Offline` with neither path.
    pub async fn ble_use(&self, id: String, on: bool, ask: bool) -> Result<BleUseState> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.ble_use(id, on, ask).await?.into()) }).await
    }

    /// [`ble_use`](Self::ble_use), with what the PC says about its connect window.
    pub async fn ble_use_reply(&self, id: String, on: bool, ask: bool) -> Result<BleUseReply> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.ble_use_reply(id, on, ask).await?.into()) }).await
    }

    /// Renews [`ble_use`](Self::ble_use) for a touchpad that shows. `look`:
    /// this phone can look for the PC's connect window now. The PC opens one
    /// only then, and not while the route is Auto and the network answers
    /// well: the reply is then `Open` with `window_secs` 0 and no `retry_secs`.
    pub async fn ble_use_renew(&self, id: String, look: bool) -> Result<BleUseReply> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.ble_use_renew(id, look).await?.into()) }).await
    }

    /// The app icon `key` that a `TextFieldState.icon` from PC `id` named, as
    /// a PNG of at most 16 KiB (untrusted: decode it with bounds).
    pub async fn remote_app_icon(&self, id: String, key: String) -> Result<Vec<u8>> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_app_icon(id, key).await?) }).await
    }

    /// Tells PC `id` the typing box opened (`on`) or closed: while open, it
    /// sends `Event::PcTextState`.
    pub async fn remote_text_watch(&self, id: String, on: bool) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_text_watch(id, on).await?) }).await
    }

    /// Changes the focused text on PC `id`: either replaces the characters
    /// `range_start..range_end` of a mirrored field with `text`, or moves the
    /// caret `moves` characters (negative: left), deletes `backspaces`
    /// characters before it and types `text`. `focus` is the latest
    /// `TextFieldState.focus` (0 when there's none); a PC whose focus moved
    /// on refuses it with an `Internal` error ending in "stale focus".
    #[allow(clippy::too_many_arguments)]
    pub async fn remote_edit(
        &self,
        id: String,
        focus: u32,
        seq: u32,
        range_start: Option<u32>,
        range_end: Option<u32>,
        moves: i32,
        backspaces: u16,
        text: String,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let range = range_start.zip(range_end);
        let node = self.node.clone();
        let input = core::RemoteInput::Edit { focus, seq, range, moves, backspaces, text };
        self.run(async move { Ok(node.remote_input(id, input).await?) }).await
    }

    /// Places the caret of PC `id`'s mirrored field at `caret`, selecting
    /// from `anchor` (equal to `caret` for no selection).
    pub async fn remote_caret(
        &self,
        id: String,
        focus: u32,
        seq: u32,
        caret: u32,
        anchor: u32,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let input = core::RemoteInput::Caret { focus, seq, caret, anchor };
        self.run(async move { Ok(node.remote_input(id, input).await?) }).await
    }

    /// Presses a named key or shortcut (`key`) with optional modifiers
    /// (`"ctrl"`, `"alt"`, `"shift"`, `"win"`) on a paired PC.
    pub async fn remote_key(&self, id: String, key: String, mods: Vec<String>) -> Result<()> {
        let id = parse_id(&id)?;
        let mut parsed_mods = Vec::with_capacity(mods.len());
        for m in mods {
            let km = match m.as_str() {
                "ctrl" => core::KeyMod::Ctrl,
                "alt" => core::KeyMod::Alt,
                "shift" => core::KeyMod::Shift,
                "win" => core::KeyMod::Win,
                _ => return Err(G7LinkError::Internal { reason: format!("invalid key modifier: {m}") }),
            };
            parsed_mods.push(km);
        }
        let node = self.node.clone();
        self.run(async move {
            Ok(node.remote_input(id, core::RemoteInput::Key { key, mods: parsed_mods }).await?)
        })
        .await
    }

    /// Sends a presentation slide command (`"next"`, `"previous"`, `"start"`,
    /// `"stop"` or `"black"`) to a paired PC.
    pub async fn remote_slide(&self, id: String, action: String) -> Result<()> {
        let id = parse_id(&id)?;
        let action = match action.as_str() {
            "next" => core::SlideAction::Next,
            "previous" | "prev" => core::SlideAction::Previous,
            "start" => core::SlideAction::Start,
            "stop" => core::SlideAction::Stop,
            "black" => core::SlideAction::Black,
            _ => return Err(G7LinkError::Internal { reason: format!("invalid slide action: {action}") }),
        };
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_input(id, core::RemoteInput::Slide { action }).await?) }).await
    }

    /// Moves or hides the laser pointer overlay on a paired PC (`x`, `y` in
    /// `0.0..=1.0`).
    pub async fn remote_laser(&self, id: String, on: bool, x: f32, y: f32) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.remote_laser(id, on, x, y).await?) }).await
    }

    // ---- Deck (macro pad) ----

    /// The latest Deck layout reported by a connected PC, if any.
    pub fn deck_layout(&self, id: String) -> Result<Option<DeckLayout>> {
        let id = parse_id(&id)?;
        Ok(self.node.deck_layout(id).map(Into::into))
    }

    /// The latest live Deck state reported by a connected PC, if any.
    pub fn deck_state(&self, id: String) -> Result<Option<DeckState>> {
        let id = parse_id(&id)?;
        Ok(self.node.deck_state(id).map(Into::into))
    }

    /// Asks a paired PC to run the action bound to `tile` (`deck.press`).
    pub async fn deck_press(&self, id: String, tile: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.deck_press(id, tile).await?) }).await
    }

    /// Asks a paired PC to set its master volume (`0..=100`) and/or mute state (`deck.audio.set`).
    pub async fn set_pc_audio(&self, id: String, volume: Option<u8>, muted: Option<bool>) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.set_pc_audio(id, volume, muted).await?) }).await
    }

    /// Asks a paired PC to make one of its audio outputs (by its `id` in
    /// `DeckState.output_devices`) the default (`deck.audio.set { output }`).
    pub async fn set_pc_audio_output(&self, id: String, output: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.set_pc_audio_output(id, output).await?) }).await
    }
}
