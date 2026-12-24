// SPDX-License-Identifier: MPL-2.0
//! `Node`: screenshots and recordings of a PC, webcam, microphone and Continuity Camera.

use std::time::Duration;

use g7link_protocol::{DeviceId, Envelope, messages::types};

use super::Node;
use crate::{Error, Result, session::REQUEST_TIMEOUT};

impl Node {
    // ---- Screenshots and recordings of a PC (docs/protocol/pc-capture.md) ----

    /// Asks a paired PC for a screenshot. The answer names the transfer that
    /// brings the PNG, which arrives as any other [`NodeEvent::Transfer`].
    pub async fn pc_capture_shot(
        &self,
        pc: DeviceId,
    ) -> Result<crate::PcCaptureResult, crate::PcCaptureError> {
        crate::pc_capture::shot(&self.shared, pc).await
    }

    /// Asks a paired PC to record its screen; returns once it records.
    pub async fn pc_capture_record_start(&self, pc: DeviceId) -> Result<(), crate::PcCaptureError> {
        crate::pc_capture::record_start(&self.shared, pc).await
    }

    /// Stops a recording of a PC's screen this phone started. The answer names
    /// the transfer that brings the video.
    pub async fn pc_capture_record_stop(
        &self,
        pc: DeviceId,
    ) -> Result<crate::PcCaptureResult, crate::PcCaptureError> {
        crate::pc_capture::record_stop(&self.shared, pc).await
    }

    /// A recording a phone started ended on this PC by itself (its user, a lock,
    /// the length limit): sends `file`, when there is one, and tells the phone.
    pub async fn pc_capture_record_ended(&self, phone: DeviceId, file: Option<std::path::PathBuf>) {
        crate::pc_capture::record_ended(&self.shared, phone, file).await;
    }

    /// Sets this PC's Wake-on-LAN adapter addresses (`pc.wake_info`) and sends
    /// them to every connected phone when they changed.
    pub async fn set_wake_info(&self, info: g7link_protocol::messages::PcWakeInfo) {
        let prev = self.shared.wake_info.get();
        let clean = self.shared.wake_info.set(info);
        if prev.as_ref() != Some(&clean) {
            for session in self.shared.live_sessions() {
                crate::actions::send_wake_info(&self.shared, &session).await;
            }
        }
    }

    /// Returns the stored Wake-on-LAN addresses for a paired PC, if any.
    pub fn wake_info(&self, peer: DeviceId) -> Result<Option<g7link_protocol::messages::PcWakeInfo>> {
        Ok(self.shared.store.get_peer(&peer)?.ok_or(Error::NotPaired)?.wake_info)
    }

    /// Sends Wake-on-LAN magic packets for a paired PC over UDP to its stored
    /// subnet broadcasts and `255.255.255.255` on ports 9 and 7, repeated a
    /// few times over ~2 s.
    pub async fn wake(&self, peer: DeviceId) -> Result<()> {
        crate::actions::wake(
            &self.shared,
            &peer,
            g7link_protocol::messages::wake::DEFAULT_PORTS,
            &[],
            4,
            Duration::from_millis(650),
        )
        .await
    }

    /// Sends Wake-on-LAN magic packets for a paired PC on custom UDP ports and
    /// additional target IPv4 addresses (used by tests).
    pub async fn wake_on_ports(
        &self,
        peer: DeviceId,
        ports: &[u16],
        extra_targets: &[std::net::Ipv4Addr],
    ) -> Result<()> {
        crate::actions::wake(&self.shared, &peer, ports, extra_targets, 2, Duration::from_millis(40)).await
    }

    /// Asks a connected paired peer on the target LAN to broadcast a Wake-on-LAN
    /// magic packet for `mac` (`wake.relay`).
    pub async fn wake_via_relay(
        &self,
        relay_peer: &DeviceId,
        mac: [u8; 6],
        broadcast: Option<std::net::Ipv4Addr>,
    ) -> Result<()> {
        let session = self.connected(relay_peer)?;
        let env = Envelope::new(
            types::PC_WAKE_RELAY,
            &g7link_protocol::messages::WakeRelay { mac, broadcast: broadcast.map(|b| b.to_string()) },
        )?;
        session.request(env, REQUEST_TIMEOUT).await?.expect(types::OK)?;
        Ok(())
    }

    /// Sends a piece of PC sound to a connected paired device: a datagram
    /// (`docs/protocol/v1.md` §5) numbered and timed by the session, or, when
    /// datagrams can't carry it, a frame on the `media/sound` stream. `pcm`
    /// is whole frames of 16-bit PCM, at most 960 bytes.
    pub async fn send_pc_audio_pcm(
        &self,
        peer: &DeviceId,
        sample_rate: u32,
        channels: u8,
        pcm: Vec<u8>,
    ) -> Result<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        let session = self.connected(peer)?;
        crate::sound::send(&session, sample_rate, channels, pcm).await
    }

    /// Opens a web link on a paired device. The other device asks its user
    /// before opening it.
    pub async fn open_link(&self, peer: DeviceId, url: String) -> Result<()> {
        crate::actions::open_link(&self.shared, peer, url, false).await
    }

    /// Opens a link this device's user shared from the system share sheet
    /// themselves on a paired device, which opens it without asking. Only
    /// the share-sheet flow may call this.
    pub async fn open_shared_link(&self, peer: DeviceId, url: String) -> Result<()> {
        crate::actions::open_link(&self.shared, peer, url, true).await
    }

    /// Sends an ongoing or completed task notification (`task.notify`) to a
    /// paired device (or to all connected devices that offer `task.notify`
    /// when `peer` is `None`).
    pub async fn task_notify(&self, peer: Option<DeviceId>, task: crate::TaskNotify) -> Result<()> {
        crate::actions::task_notify(&self.shared, peer, task).await
    }

    // ---- Webcam (docs/protocol/webcam.md) ----

    /// Webcam codecs accepted by the connected receiver, in preference order.
    /// Older receivers advertise no HEVC capability and always use H.264.
    pub fn webcam_codecs(&self, peer: DeviceId) -> Result<Vec<String>> {
        let _ = self.connected(&peer)?;
        let record = self.shared.store.get_peer(&peer)?.ok_or(Error::NotPaired)?;
        let mut codecs = Vec::new();
        if record.caps.contains(crate::WEBCAM_HEVC) {
            codecs.push(crate::WEBCAM_H265.into());
        }
        codecs.push(crate::WEBCAM_H264.into());
        Ok(codecs)
    }

    /// Screen codecs accepted by the connected receiver, in preference order.
    /// Older receivers do not advertise HEVC and continue to use H.264.
    pub fn mirror_codecs(&self, peer: DeviceId) -> Result<Vec<String>> {
        let _ = self.connected(&peer)?;
        let record = self.shared.store.get_peer(&peer)?.ok_or(Error::NotPaired)?;
        let mut codecs = Vec::new();
        if record.caps.contains(crate::MIRROR_HEVC) {
            codecs.push(crate::MIRROR_H265.into());
        }
        codecs.push(crate::MIRROR_H264.into());
        Ok(codecs)
    }

    /// Asks a paired phone to start streaming its camera as a webcam.
    /// Video then arrives through [`Platform::webcam_sink`](crate::Platform::webcam_sink).
    pub async fn webcam_start(&self, peer: DeviceId, options: crate::WebcamStart) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::webcam::start(&self.shared, &session, options).await
    }

    /// Stops a webcam stream with `peer` (either direction) and tells `peer`.
    pub async fn webcam_stop(&self, peer: DeviceId) {
        self.shared.stop_webcam(&peer);
        if let Ok(session) = self.connected(&peer) {
            let _ = crate::webcam::stop(&session).await;
        }
    }

    /// Asks a phone for a fresh keyframe on the webcam stream.
    pub async fn webcam_keyframe(&self, peer: DeviceId) {
        if let Ok(session) = self.connected(&peer) {
            crate::webcam::request_keyframe(&session).await;
        }
    }

    /// Opens this phone's camera stream to a paired PC.
    pub async fn webcam_open(&self, peer: DeviceId) -> Result<crate::MirrorStream> {
        let session = self.connected(&peer)?;
        crate::webcam::open(&self.shared, &session).await
    }

    /// What keeps this PC from starting `peer`'s Elevated through its Wireless
    /// debugging, as of its last try. `None` when nothing does, or the phone
    /// hasn't asked.
    pub fn elevated_adb_problem(&self, peer: &DeviceId) -> Option<crate::ElevatedAdbProblem> {
        crate::elevated_usb::problem(&self.shared, peer)
    }

    /// Has `peer` ask this PC to start its Elevated again, now that its user
    /// says the problem is gone.
    pub async fn elevated_retry(&self, peer: DeviceId) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::elevated_usb::retry(&self.shared, &session).await
    }

    /// Pairs this PC's adb with `peer`'s Wireless debugging, using the six
    /// digits its **Pair device with pairing code** shows while it's open. The
    /// `port` it shows is only needed when this PC can't find it
    /// ([`AdbPairError::NoCodeBox`](crate::AdbPairError::NoCodeBox)).
    pub async fn elevated_pair(
        &self,
        peer: DeviceId,
        code: &str,
        port: Option<u16>,
    ) -> std::result::Result<(), crate::AdbPairError> {
        let session = self.connected(&peer).map_err(|_| crate::AdbPairError::Unreachable)?;
        crate::elevated_usb::pair(&self.shared, &session, code, port).await
    }

    /// Asks `pc` to start this phone's Elevated helper from `apk` with `token`
    /// after running `grants` (`docs/protocol/elevated-usb.md`): a PC this
    /// phone is plugged into over USB, or, with `adb_port` (the port this
    /// phone's Wireless debugging listens on), one that Wireless debugging
    /// has paired. Returns the helper's loopback port.
    pub async fn elevated_usb_start(
        &self,
        pc: DeviceId,
        apk: String,
        token: String,
        grants: Vec<String>,
        adb_port: Option<u16>,
    ) -> Result<u16> {
        let session = self.connected(&pc)?;
        crate::elevated_usb::start(
            &session,
            g7link_protocol::messages::ElevatedUsbStart { apk, token, grants, adb_port },
        )
        .await
    }

    // ---- Phone as microphone (docs/protocol/mic.md) ----

    /// Asks a paired phone to stream its microphone; the phone asks its
    /// user. Sound then arrives through [`Platform::mic_sink`](crate::Platform::mic_sink).
    pub async fn mic_start(&self, peer: DeviceId) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::mic::start(&self.shared, &session).await
    }

    /// Stops a microphone stream with `peer` (either direction) and tells `peer`.
    pub async fn mic_stop(&self, peer: DeviceId) {
        self.shared.stop_mic(&peer);
        if let Ok(session) = self.connected(&peer) {
            let _ = crate::mic::stop(&session).await;
        }
    }

    /// Opens this phone's microphone stream to a paired PC.
    pub async fn mic_open(&self, peer: DeviceId) -> Result<crate::MirrorStream> {
        let session = self.connected(&peer)?;
        crate::mic::open(&self.shared, &session).await
    }

    // ---- Continuity Camera (docs/protocol/v1.md §14) ----

    /// Asks a paired phone to capture a photo or scan a document and stream the result back.
    pub async fn request_camera_capture(
        &self,
        peer: DeviceId,
        request_id: String,
        mode: crate::CameraCaptureMode,
    ) -> Result<()> {
        crate::continuity_camera::request(&self.shared, peer, request_id, mode).await
    }

    /// Cancels an in-flight Continuity Camera request on either side.
    pub async fn cancel_camera_capture(
        &self,
        peer: DeviceId,
        request_id: String,
        reason: Option<String>,
    ) -> Result<()> {
        crate::continuity_camera::cancel(&self.shared, peer, request_id, reason).await
    }

    /// Sends a captured photo or scanned document from this phone to the requesting PC.
    pub async fn send_camera_capture_result(
        &self,
        peer: DeviceId,
        meta: crate::CameraCaptureResultMeta,
        bytes: Vec<u8>,
    ) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::continuity_camera::send_result(&self.shared, &session, meta, bytes).await
    }
}
