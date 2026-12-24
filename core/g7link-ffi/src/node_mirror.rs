// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: screen mirroring, webcam and microphone.

use std::sync::Arc;

use g7link_core as core;

use crate::mirror_records::{MirrorInputEvent, MirrorStream, PcMirrorClock, PcMirrorStart, pc_mirror_start};
use crate::{G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    /// Opens this phone's screen stream to a PC that asked (after the user
    /// agreed).
    pub async fn mirror_open(&self, pc_id: String) -> Result<Arc<MirrorStream>> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(Arc::new(MirrorStream(node.mirror_open(id).await?))) }).await
    }

    /// Opens this phone's sound stream to a PC that asked for it with the
    /// screen.
    pub async fn mirror_open_audio(&self, pc_id: String) -> Result<Arc<MirrorStream>> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(Arc::new(MirrorStream(node.mirror_open_audio(id).await?))) }).await
    }

    /// The Elevated helper's taps and keys are refused by this phone (Xiaomi,
    /// until USB debugging (Security settings) is on): tells the PC showing
    /// mirroring `session`, so it can say what to turn on.
    pub async fn mirror_input_blocked(&self, pc_id: String, session: u32) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.mirror_notice(id, session, core::MIRROR_NOTICE_INPUT_BLOCKED).await.map_err(Into::into)
        })
        .await
    }

    /// This phone is locked and ignores the PC's taps and keys on mirroring
    /// `session` until it's unlocked: tells the PC, so it can say why.
    pub async fn mirror_locked(&self, pc_id: String, session: u32) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.mirror_notice(id, session, core::MIRROR_NOTICE_LOCKED).await.map_err(Into::into)
        })
        .await
    }

    /// This phone's user pressed Stop on the app window `session` that an
    /// agent on the PC uses: the agent must ask again. Sent before it closes.
    pub async fn mirror_agent_stopped(&self, pc_id: String, session: u32) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.mirror_notice(id, session, core::MIRROR_NOTICE_STOPPED).await.map_err(Into::into)
        })
        .await
    }

    /// Tells a paired PC that mirroring or remote keyboard input on `session` has stopped (`mirror.stop`).
    pub async fn mirror_stop(&self, pc_id: String, session: u32) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.mirror_stop(id, session).await;
            Ok(())
        })
        .await
    }

    /// Asks a paired PC to stream its screen to this phone (`mirror.start`, `session == 0`),
    /// or with `watch`, what that PC player plays, with its sound (Play on phone, after the
    /// PC offered it). Says whether the PC agreed; offline and transport failures are errors.
    pub async fn start_pc_mirror(
        &self,
        pc_id: String,
        max_size: u32,
        fps: u32,
        bitrate: u32,
        watch: Option<String>,
    ) -> Result<PcMirrorStart> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        let options = core::MirrorStart {
            max_size,
            fps,
            bitrate,
            audio: watch.is_some(),
            session: core::MIRROR_SCREEN,
            app: None,
            stay_awake: false,
            screen_off: false,
            watch,
            sound_only: false,
            apps_only: false,
            agent: None,
        };
        self.run(async move { pc_mirror_start(node.mirror_start(id, options).await) }).await
    }

    /// PC `pc_id`'s clock against this phone's, while its screen shows here:
    /// `None` until it's first timed, after each new stream starts.
    pub fn pc_mirror_clock(&self, pc_id: String) -> Option<PcMirrorClock> {
        self.pc_mirror_clocks.get(&pc_id)
    }

    /// Asks a paired PC for a fresh keyframe on its screen stream (`mirror.keyframe`).
    pub async fn request_pc_mirror_keyframe(&self, pc_id: String) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.mirror_keyframe(id, core::MIRROR_SCREEN).await;
            Ok(())
        })
        .await
    }

    /// Sends touch, scroll, key, or text input to a paired PC's mirrored screen (`mirror.input`).
    pub async fn send_pc_mirror_input(&self, pc_id: String, input: MirrorInputEvent) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        let input: core::MirrorInput = input.into();
        self.run(async move { Ok(node.mirror_input(id, core::MIRROR_SCREEN, input).await?) }).await
    }

    /// Preferred webcam codecs accepted by the connected PC, with H.264 as fallback.
    pub fn webcam_codecs(&self, pc_id: String) -> Result<Vec<String>> {
        Ok(self.node.webcam_codecs(parse_id(&pc_id)?)?)
    }

    /// Screen codecs accepted by the connected receiver, with H.264 fallback.
    pub fn mirror_codecs(&self, pc_id: String) -> Result<Vec<String>> {
        Ok(self.node.mirror_codecs(parse_id(&pc_id)?)?)
    }

    /// Opens this phone's camera stream to a paired PC (`docs/protocol/webcam.md`).
    pub async fn webcam_open(&self, pc_id: String) -> Result<Arc<MirrorStream>> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(Arc::new(MirrorStream(node.webcam_open(id).await?))) }).await
    }

    /// Opens this phone's microphone stream to a paired PC (`docs/protocol/mic.md`):
    /// a config packet (`mirror_audio_config`) first, then 16-bit PCM.
    pub async fn mic_open(&self, pc_id: String) -> Result<Arc<MirrorStream>> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(Arc::new(MirrorStream(node.mic_open(id).await?))) }).await
    }

    /// Stops this phone's microphone stream to a paired PC and tells the PC.
    pub async fn mic_stop(&self, pc_id: String) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.mic_stop(id).await;
            Ok(())
        })
        .await
    }

    /// Stops this phone's webcam stream to a paired PC and tells the PC.
    pub async fn webcam_stop(&self, pc_id: String) -> Result<()> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            node.webcam_stop(id).await;
            Ok(())
        })
        .await
    }
}
