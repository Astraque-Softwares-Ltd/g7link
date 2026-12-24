// SPDX-License-Identifier: MPL-2.0
//! `Node`: screen mirroring.

use std::sync::Arc;

use g7link_protocol::DeviceId;

use super::Node;
use crate::{Error, Result};

impl Node {
    // ---- Screen mirroring (docs/protocol/mirror.md) ----

    /// Asks a paired phone for its screen. The phone asks its user; video
    /// then arrives through [`Platform::mirror_sink`](crate::Platform::mirror_sink).
    pub async fn mirror_start(&self, peer: DeviceId, options: crate::MirrorStart) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mirror::start(&self.shared, &session, options).await
    }

    /// An agent on this PC finds an app the phone's user is building, or
    /// uses the one open in its window ([`crate::MirrorStart::agent`]).
    /// `Error::Unsupported` from a phone that can't.
    pub async fn mirror_act(&self, peer: DeviceId, act: crate::MirrorAct) -> Result<crate::MirrorActed> {
        let session = self.connected(&peer)?;
        crate::mirror::act(&self.shared, &session, act).await
    }

    /// Stops showing a phone's screen or app window (`mirroring`), and
    /// tells the phone.
    pub async fn mirror_stop(&self, peer: DeviceId, mirroring: u32) {
        self.shared.stop_showing(&peer, mirroring);
        if let Ok(session) = self.connected(&peer) {
            let _ = crate::mirror::stop(&session, mirroring).await;
        }
    }

    /// Asks a phone for a keyframe (the decoder lost its place).
    pub async fn mirror_keyframe(&self, peer: DeviceId, mirroring: u32) {
        if let Ok(session) = self.connected(&peer) {
            crate::mirror::request_keyframe(&session, mirroring).await;
        }
    }

    /// Resizes an app window's display (`mirroring` != 0) on a phone.
    pub async fn mirror_resize(&self, peer: DeviceId, mirroring: u32, width: u32, height: u32) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mirror::resize(&self.shared, &session, mirroring, width, height).await
    }

    /// Updates `stay_awake` and `screen_off` while mirroring a phone's screen (`session == 0`).
    pub async fn mirror_power(&self, peer: DeviceId, stay_awake: bool, screen_off: bool) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mirror::power(&self.shared, &session, stay_awake, screen_off).await
    }

    /// Sends a mirrored phone's sound to this PC, or leaves it on the phone.
    pub async fn mirror_sound(&self, peer: DeviceId, on: bool) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mirror::sound(&self.shared, &session, on).await
    }

    /// The PC's mouse and keyboard on a phone's mirrored screen or app window.
    pub async fn mirror_input(
        &self,
        peer: DeviceId,
        mirroring: u32,
        input: crate::MirrorInput,
    ) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mirror::input(&self.shared, &session, mirroring, input).await
    }

    /// Tells a phone whether what has the focus on this PC takes text
    /// (`remote.text_focus`), when it may control this PC: on the session,
    /// or else the Bluetooth link.
    pub async fn remote_text_focus(&self, peer: DeviceId, editable: bool) -> Result<()> {
        match self.connected(&peer) {
            Err(Error::Offline) if self.shared.ble_link(&peer).is_some() => {
                self.shared.ble_text_focus(peer, editable)
            }
            session => {
                let session = session?;
                crate::remote::text_focus(&self.shared, &session, editable).await
            }
        }
    }

    /// Sends a phone the field that has the focus on this PC
    /// (`remote.text_state`), when it may control this PC: on the path the
    /// phone's last `remote.text_watch` came on, or the other while that one
    /// is down. Over the link it's cut shorter, and a newer one replaces it
    /// while it waits.
    pub async fn remote_text_state(&self, peer: DeviceId, state: &crate::RemoteTextState) -> Result<()> {
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        let session = self.shared.session(&peer);
        let link = self.shared.ble_link(&peer).is_some() && self.shared.peer_offers_ble_remote(&peer);
        let over_link = match crate::remote::watch_via(&self.shared, &peer) {
            Some(crate::RemotePath::Ble) => link,
            _ => session.is_none() && link,
        };
        if over_link {
            return self.shared.ble_text_state(peer, state);
        }
        let session = session.ok_or(Error::Offline)?;
        crate::remote::text_state(&self.shared, &session, state).await
    }

    /// Phone: tells a PC its typing box opened (`on`) or closed
    /// (`remote.text_watch`), on the path input takes: the PC sends its
    /// states back on it. Send it again with `on` when that path changes
    /// ([`NodeEvent::RemoteRouteChanged`]). `Error::Unsupported` when that
    /// PC doesn't mirror its text fields.
    pub async fn remote_text_watch(&self, peer: DeviceId, on: bool) -> Result<()> {
        if !on {
            crate::remote::forget_text_state(&self.shared, &peer);
        }
        match self.shared.path_for(&peer)? {
            crate::RemotePath::Ble => self.shared.ble_text_watch(peer, on),
            crate::RemotePath::Session => {
                let session = self.connected(&peer)?;
                crate::remote::text_watch(&self.shared, &session, on).await
            }
        }
    }

    /// Phone: whether the PC `peer` mirrors its text fields and takes
    /// `RemoteInput::Edit` and `RemoteInput::Caret`.
    pub fn remote_mirrors_text(&self, peer: &DeviceId) -> bool {
        crate::remote::mirrors_text(&self.shared, peer)
    }

    /// PC: keeps the focused app's icon (a PNG of at most
    /// `remote::MAX_ICON_BYTES`) for phones to fetch by `key`, the key its
    /// text states name.
    pub fn keep_app_icon(&self, key: String, png: Vec<u8>) -> Result<()> {
        crate::remote::keep_app_icon(&self.shared, key, png)
    }

    /// Phone: fetches the app icon `key` that a text state from the PC
    /// `peer` named (`remote.app_icon`). `Error::Unsupported` when that PC
    /// serves none.
    pub async fn remote_app_icon(&self, peer: DeviceId, key: String) -> Result<Vec<u8>> {
        let session = self.connected(&peer)?;
        crate::remote::app_icon(&self.shared, &session, key).await
    }

    /// Tells a PC something about its mirroring, by `code` (`mirror.notice`):
    /// say, that this phone refuses its taps.
    pub async fn mirror_notice(&self, peer: DeviceId, mirroring: u32, code: &str) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mirror::notice(&session, mirroring, code).await
    }

    /// The apps a phone can open in windows of their own (Elevated), by name.
    pub async fn mirror_apps(&self, peer: DeviceId) -> Result<Vec<crate::PhoneApp>> {
        let session = self.connected(&peer)?;
        crate::mirror::apps(&self.shared, &session).await
    }

    /// Opens this phone's video stream to a PC that asked for the screen
    /// or an app window.
    pub async fn mirror_open(&self, peer: DeviceId) -> Result<crate::MirrorStream> {
        self.open_mirror_stream(peer, false).await
    }

    /// Opens this phone's sound stream to a PC that asked for the screen
    /// with its sound.
    pub async fn mirror_open_audio(&self, peer: DeviceId) -> Result<crate::MirrorStream> {
        self.open_mirror_stream(peer, true).await
    }

    /// The PC asked for the stream a moment ago, but the connection it asked
    /// over can drop or be replaced (a reconnect, a duplicate connection
    /// resolved) before the stream opens. Waits for the connection to come
    /// back, and retries once on a new one.
    async fn open_mirror_stream(&self, peer: DeviceId, audio: bool) -> Result<crate::MirrorStream> {
        let first = self.connected_soon(&peer).await?;
        match crate::mirror::open(&self.shared, &first, audio).await {
            Err(err @ (Error::Offline | Error::Network(_))) => {
                let next = self.connected_soon(&peer).await?;
                if Arc::ptr_eq(&next, &first) {
                    return Err(err);
                }
                crate::mirror::open(&self.shared, &next, audio).await
            }
            other => other,
        }
    }

    /// PC: the newest figures the phone `peer` sent about the sound it sends
    /// here, if any (docs/protocol/mirror.md §5.1).
    pub fn sound_source_figures(&self, peer: DeviceId) -> Option<crate::MirrorSoundStats> {
        self.shared.sound_sources.get(&peer)
    }
}
