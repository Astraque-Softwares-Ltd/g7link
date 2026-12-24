// SPDX-License-Identifier: MPL-2.0
//! `Node`: remote input, media, phone toggles and the deck.

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{MediaCommand, MediaPlayer, types},
};

use super::Node;
use crate::{Error, Result};

impl Node {
    // ---- Remote input (docs/protocol/remote.md) ----

    /// Checks whether a paired PC currently accepts remote input from this
    /// phone. If `remote_input` is off on the PC, returns [`Error::Denied`]
    /// and triggers the PC's one-time prompt the first time.
    pub async fn remote_check(&self, peer: DeviceId) -> Result<()> {
        match self.shared.path_for(&peer)? {
            crate::RemotePath::Ble => self.shared.ble_input_check(peer).await,
            crate::RemotePath::Session => {
                let session = self.connected(&peer)?;
                crate::remote::check(&self.shared, &session).await
            }
        }
    }

    /// Sends a remote input event to a paired PC, on the path its route
    /// gives (`set_remote_route`): the session, the Bluetooth link, or the
    /// other when that one is down. Discrete input goes one at a time: each
    /// waits for the one before it to be answered, whatever path each took.
    pub async fn remote_input(&self, peer: DeviceId, input: crate::RemoteInput) -> Result<()> {
        let lane = self.shared.input_lane(&peer)?;
        let _turn = lane.lock().await;
        let path = self.shared.path_for(&peer)?;
        let started = self.shared.input_started(&peer, &input);
        let result = match path {
            crate::RemotePath::Ble => self.shared.ble_input(peer, input).await,
            crate::RemotePath::Session => match self.connected(&peer) {
                Ok(session) => crate::remote::input(&self.shared, &session, input).await,
                Err(error) => Err(error),
            },
        };
        self.shared.input_done(&peer, path, started, &result);
        result
    }

    /// Sends relative pointer motion `(dx, dy)` in a QUIC datagram (never on
    /// the control stream), or over the Bluetooth link.
    pub async fn remote_move(&self, peer: DeviceId, dx: f32, dy: f32) -> Result<()> {
        let path = self.shared.path_for(&peer)?;
        self.shared.input_moved(&peer);
        match path {
            crate::RemotePath::Ble => self.shared.ble_input(peer, crate::RemoteInput::Move { dx, dy }).await,
            crate::RemotePath::Session => {
                let session = self.connected(&peer)?;
                crate::remote::move_pointer(&self.shared, &session, dx, dy).await
            }
        }
    }

    /// Sends smooth scroll `(dx, dy)` in a QUIC datagram, or over the Bluetooth link.
    pub async fn remote_scroll_fast(&self, peer: DeviceId, dx: f32, dy: f32) -> Result<()> {
        let path = self.shared.path_for(&peer)?;
        self.shared.input_moved(&peer);
        match path {
            crate::RemotePath::Ble => {
                self.shared.ble_input(peer, crate::RemoteInput::Scroll { dx, dy }).await
            }
            crate::RemotePath::Session => {
                let session = self.connected(&peer)?;
                crate::remote::scroll_fast(&self.shared, &session, dx, dy).await
            }
        }
    }

    /// Sends a laser pointer update to a paired PC (`x`, `y` in `0.0..=1.0`).
    /// Turning it off goes in its turn, as a key does.
    pub async fn remote_laser(&self, peer: DeviceId, on: bool, x: f32, y: f32) -> Result<()> {
        let event = crate::RemoteInput::Laser { on, x, y };
        let lane = if on { None } else { Some(self.shared.input_lane(&peer)?) };
        let _turn = match &lane {
            Some(lane) => Some(lane.lock().await),
            None => None,
        };
        let path = self.shared.path_for(&peer)?;
        let started = if on {
            self.shared.input_moved(&peer);
            None
        } else {
            Some(self.shared.input_started(&peer, &event))
        };
        let result = match path {
            crate::RemotePath::Ble => self.shared.ble_input(peer, event).await,
            crate::RemotePath::Session => match self.connected(&peer) {
                Ok(session) => crate::remote::laser(&self.shared, &session, on, x, y).await,
                Err(error) => Err(error),
            },
        };
        if let Some(started) = started {
            self.shared.input_done(&peer, path, started, &result);
        }
        result
    }

    // ---- Media (docs/protocol/media.md) ----

    /// This device's media players changed (most relevant first); sent to
    /// every connected device the user allows. Include each player's
    /// artwork every time: the core sends it once per device and session.
    pub async fn media_changed(&self, players: Vec<MediaPlayer>) {
        self.shared.media_changed(players).await;
    }

    /// Play on phone: offers `peer` (a phone) what this PC's `player` plays,
    /// streamed (`docs/protocol/media.md` §4). The phone shows the offer;
    /// taking it starts mirroring with `watch`, which this PC then allows
    /// for that phone and player.
    pub async fn offer_watch(&self, peer: DeviceId, player: String, title: Option<String>) -> Result<()> {
        crate::media::offer_watch(&self.shared, peer, player, title, None).await
    }

    /// Play on phone for a video file: offers `peer` the `file` this PC's
    /// `player` plays, at `position_ms`, for the phone to play itself. The
    /// phone reads it with [`Node::watch_file_read`] while the offer is open,
    /// and only that file.
    pub async fn offer_watch_file(
        &self,
        peer: DeviceId,
        player: String,
        title: Option<String>,
        file: std::path::PathBuf,
        position_ms: u64,
    ) -> Result<()> {
        crate::media::offer_watch(&self.shared, peer, player, title, Some((file, position_ms))).await
    }

    /// On the phone: reads up to `length` bytes (at most 4 MiB) from
    /// `offset` of the file the PC `peer` offered. Returns the file's size
    /// and the bytes (fewer at its end).
    pub async fn watch_file_read(&self, peer: DeviceId, offset: u64, length: u64) -> Result<(u64, Vec<u8>)> {
        let session = self.connected(&peer)?;
        crate::media::read_file(&session, offset, length).await
    }

    /// Runs a command on a paired device's media player.
    pub async fn media_command(
        &self,
        peer: DeviceId,
        player: String,
        action: crate::MediaAction,
        position: Option<u64>,
    ) -> Result<()> {
        if !self.shared.toggle_on(&peer, crate::media::TOGGLE) {
            return Err(Error::Denied);
        }
        let command = MediaCommand { player, action: action.as_str().into(), position, value: None };
        let env = Envelope::new(types::MEDIA_COMMAND, &command)?;
        self.request(peer, env).await?.expect(types::OK)?;
        Ok(())
    }

    /// Runs a command that takes a value on a paired device's media player:
    /// [`MediaAction::Shuffle`](crate::MediaAction::Shuffle) with `on` or
    /// `off`, [`MediaAction::Loop`](crate::MediaAction::Loop) with `none`,
    /// `track` or `playlist`.
    pub async fn media_command_value(
        &self,
        peer: DeviceId,
        player: String,
        action: crate::MediaAction,
        value: String,
    ) -> Result<()> {
        if !self.shared.toggle_on(&peer, crate::media::TOGGLE) {
            return Err(Error::Denied);
        }
        let command =
            MediaCommand { player, action: action.as_str().into(), position: None, value: Some(value) };
        if !command.value_fits() {
            return Err(Error::Protocol("that action doesn't take that value".into()));
        }
        let env = Envelope::new(types::MEDIA_COMMAND, &command)?;
        self.request(peer, env).await?.expect(types::OK)?;
        Ok(())
    }

    /// The large picture a paired device's player names as `art_full`
    /// (`docs/protocol/media.md` §2.3): its bytes (at most 2 MiB) and format.
    /// Fetch it when it's shown, and keep it in memory by key.
    pub async fn media_art(&self, peer: DeviceId, key: String) -> Result<(Vec<u8>, crate::ArtFormat)> {
        if !self.shared.toggle_on(&peer, crate::media::TOGGLE) {
            return Err(Error::Denied);
        }
        let session = self.connected(&peer)?;
        crate::media::read_art(&self.shared, &session, key).await
    }

    /// The app icon (PNG, at most 16 KiB) a paired device's player names as
    /// `icon` (`docs/protocol/media.md` §2.2).
    pub async fn media_icon(&self, peer: DeviceId, key: String) -> Result<Vec<u8>> {
        if !self.shared.toggle_on(&peer, crate::media::TOGGLE) {
            return Err(Error::Denied);
        }
        let session = self.connected(&peer)?;
        crate::media::icon(&self.shared, &session, key).await
    }

    // ---- Phone toggles (docs/protocol/toggles.md) ----

    /// The latest quick settings reported by a connected phone, if any.
    pub fn phone_toggles(&self, peer: DeviceId) -> Option<crate::PhoneToggles> {
        self.shared.toggles.peer(&peer)
    }

    /// This phone's quick settings state (on startup and whenever any toggle
    /// changes); sent to every connected PC the user allows (and to PCs that
    /// connect later).
    pub async fn toggles_changed(&self, toggles: crate::PhoneToggles) -> Result<()> {
        self.shared.toggles_changed(toggles).await
    }

    /// Asks a paired phone to change one quick setting (`id`: `dnd`, `ringer`,
    /// `flashlight`, `volume`, `brightness`, `wifi`, `bluetooth`).
    pub async fn set_phone_toggle(
        &self,
        peer: DeviceId,
        id: String,
        value: crate::PhoneToggleValue,
    ) -> Result<()> {
        // A phone the PC shares no network with may turn its hotspot on over Bluetooth.
        if self.shared.session(&peer).is_none()
            && id == g7link_protocol::messages::toggle_ids::HOTSPOT
            && self.shared.ble_usable(&peer)
        {
            return crate::toggles::set_over_ble(&self.shared, peer, value).await;
        }
        let session = self.connected(&peer)?;
        crate::toggles::set(&self.shared, &session, id, value).await
    }

    // ---- Deck (docs/protocol/deck.md) ----

    /// The latest Deck layout reported by a connected PC, if any.
    pub fn deck_layout(&self, peer: DeviceId) -> Option<crate::DeckLayout> {
        self.shared.deck.peer_layout(&peer)
    }

    /// The latest live Deck state reported by a connected PC, if any.
    pub fn deck_state(&self, peer: DeviceId) -> Option<crate::DeckState> {
        self.shared.deck.peer_state(&peer)
    }

    /// Updates this PC's Deck layout and sends it to every connected phone
    /// when this device offers `deck.actions`.
    pub async fn set_deck_layout(&self, layout: crate::DeckLayout) -> Result<()> {
        self.shared.set_deck_layout(layout).await
    }

    /// Updates this PC's live Deck state and sends it to every connected phone
    /// when it changed and this device offers `deck.actions`.
    pub async fn set_deck_state(&self, state: crate::DeckState) -> Result<()> {
        self.shared.set_deck_state(state).await
    }
}
