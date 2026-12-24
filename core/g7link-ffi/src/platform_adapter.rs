// SPDX-License-Identifier: MPL-2.0
//! The app's `Platform` and `KeyProtector` as the core's.

use std::sync::Arc;

use g7link_core as core;
use g7link_core::DeviceId;

use crate::Result;
use crate::control_records::PhoneToggleValue;
use crate::conversions::file_to_send;
use crate::event::Event;
use crate::foreign::{EventListener, KeyProtector, Platform};
use crate::mirror_records::{MirrorAgent, MirrorOptions, PcMirrorClock, PcMirrorClocks, WebcamOptions};
use crate::phone_content_records::{CallCommand, SmsAttachment};
use crate::storage_records::WatchFileOffer;

pub(crate) struct FfiMirrorSink {
    pub(crate) id: String,
    listener: Arc<dyn EventListener>,
    /// The next packet's `seq`: 0 after each config.
    pub(crate) seq: std::sync::atomic::AtomicU64,
    clocks: Arc<PcMirrorClocks>,
}

impl std::fmt::Debug for FfiMirrorSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FfiMirrorSink").field("id", &self.id).finish_non_exhaustive()
    }
}

impl FfiMirrorSink {
    /// A sink for a new stream from PC `id`: its clock isn't known until timed again.
    pub(crate) fn new(id: String, listener: Arc<dyn EventListener>, clocks: Arc<PcMirrorClocks>) -> Self {
        clocks.set(&id, None);
        Self { id, listener, seq: std::sync::atomic::AtomicU64::new(0), clocks }
    }
}

impl core::MirrorSink for FfiMirrorSink {
    fn config(&self, config: core::MirrorConfig) {
        // The core hands one stream's packets over in order, from one task.
        self.seq.store(0, std::sync::atomic::Ordering::Relaxed);
        self.listener.on_event(Event::PcMirrorConfig {
            id: self.id.clone(),
            codec: config.codec,
            width: config.width,
            height: config.height,
        });
    }

    fn packet(&self, keyframe: bool, time_us: u64, data: Vec<u8>) {
        let seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.listener.on_event(Event::PcMirrorFrame { id: self.id.clone(), seq, keyframe, time_us, data });
    }

    fn ended(&self) {
        self.listener.on_event(Event::PcMirrorEnded { id: self.id.clone() });
    }

    fn clock(&self, offset_us: i64, rtt_us: u32) {
        self.clocks.set(&self.id, Some(PcMirrorClock { offset_us, rtt_us }));
    }
}

pub(crate) struct PlatformAdapter(
    pub(crate) Arc<dyn Platform>,
    pub(crate) Arc<dyn EventListener>,
    pub(crate) Arc<PcMirrorClocks>,
);

impl std::fmt::Debug for PlatformAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PlatformAdapter")
    }
}

impl core::Platform for PlatformAdapter {
    fn start_ringing(&self) {
        self.0.start_ringing();
    }
    fn stop_ringing(&self) {
        self.0.stop_ringing();
    }
    fn dismiss_notification(&self, key: &str) -> Result<(), core::NotificationError> {
        Ok(self.0.dismiss_notification(key.to_owned())?)
    }
    fn run_notification_action(
        &self,
        key: &str,
        action: &str,
        reply: Option<&str>,
    ) -> Result<(), core::NotificationError> {
        Ok(self.0.run_notification_action(key.to_owned(), action.to_owned(), reply.map(str::to_owned))?)
    }
    fn set_clipboard(&self, text: &str) -> Result<(), String> {
        if self.0.set_clipboard(text.to_owned()) { Ok(()) } else { Err("the clipboard rejected it".into()) }
    }
    fn set_clipboard_private(&self, text: &str) -> Result<(), String> {
        if self.0.set_clipboard_private(text.to_owned()) {
            Ok(())
        } else {
            Err("the phone couldn't set the clipboard".to_owned())
        }
    }
    fn clear_clipboard_private(&self, text: &str) {
        self.0.clear_clipboard_private(text.to_owned());
    }
    fn set_clipboard_rich(&self, text: &str, html: Option<&str>, rtf: Option<&str>) -> Result<(), String> {
        if self.0.set_clipboard_rich(text.to_owned(), html.map(str::to_owned), rtf.map(str::to_owned)) {
            Ok(())
        } else {
            Err("the clipboard rejected it".into())
        }
    }
    fn media_command(
        &self,
        player: &str,
        action: core::MediaAction,
        position: Option<u64>,
        _value: Option<&str>,
    ) -> Result<(), core::MediaError> {
        // A phone shares no player with shuffle or repeat (it doesn't offer them).
        if matches!(action, core::MediaAction::Shuffle | core::MediaAction::Loop) {
            return Err(core::MediaError::Unsupported);
        }
        Ok(self.0.media_command(player.to_owned(), action.into(), position)?)
    }
    fn open_link(&self, from: &DeviceId, url: &str, _user_shared: bool) -> Result<(), String> {
        if self.0.open_link(from.to_string(), url.to_owned()) { Ok(()) } else { Err("not shown".into()) }
    }
    fn watch_offered(
        &self,
        from: &DeviceId,
        player: &str,
        title: Option<&str>,
        file: Option<&core::WatchFile>,
    ) -> Result<(), String> {
        let file =
            file.map(|f| WatchFileOffer { name: f.name.clone(), size: f.size, position_ms: f.position });
        if self.0.watch_offered(from.to_string(), player.to_owned(), title.map(str::to_owned), file) {
            Ok(())
        } else {
            Err("not shown".into())
        }
    }
    fn task_notify(&self, from: &DeviceId, task: &core::TaskNotify) -> Result<(), String> {
        if self.0.task_notify(from.to_string(), task.clone().into()) {
            Ok(())
        } else {
            Err("not shown".into())
        }
    }
    fn set_clipboard_image(&self, mime: &str, bytes: &[u8]) -> Result<(), String> {
        if self.0.set_clipboard_image(mime.to_owned(), bytes.to_vec()) {
            Ok(())
        } else {
            Err("the clipboard rejected it".into())
        }
    }
    fn mirror_requested(&self, peer: &DeviceId, options: &core::MirrorStart) -> Result<(), String> {
        let options = MirrorOptions {
            max_size: options.max_size,
            fps: options.fps,
            bitrate: options.bitrate,
            audio: options.audio,
            session: options.session,
            app: options.app.clone(),
            stay_awake: options.stay_awake,
            screen_off: options.screen_off,
            sound_only: options.sound_only,
            apps_only: options.apps_only,
            agent: options.agent.clone().map(|a| MirrorAgent { name: a.name, thread: a.thread }),
        };
        if self.0.mirror_requested(peer.to_string(), options) {
            Ok(())
        } else {
            Err("the phone couldn't".into())
        }
    }
    fn mirror_stop_requested(&self, peer: &DeviceId, session: u32) {
        self.0.mirror_stop_requested(peer.to_string(), session);
    }
    fn mirror_keyframe_requested(&self, peer: &DeviceId, session: u32) {
        self.0.mirror_keyframe_requested(peer.to_string(), session);
    }
    fn mirror_resize_requested(&self, peer: &DeviceId, session: u32, width: u32, height: u32) {
        self.0.mirror_resize_requested(peer.to_string(), session, width, height);
    }
    fn mirror_power_requested(&self, peer: &DeviceId, stay_awake: bool, screen_off: bool) {
        self.0.mirror_power_requested(peer.to_string(), stay_awake, screen_off);
    }
    fn mirror_sound_requested(&self, peer: &DeviceId, on: bool) {
        self.0.mirror_sound_requested(peer.to_string(), on);
    }
    fn mirror_input(&self, peer: &DeviceId, session: u32, input: core::MirrorInput) {
        self.0.mirror_input(peer.to_string(), session, input.into());
    }
    fn phone_locked(&self) -> bool {
        self.0.phone_locked()
    }
    fn webcam_requested(&self, peer: &DeviceId, options: &core::WebcamStart) -> Result<(), String> {
        let options = WebcamOptions {
            camera: options.camera.clone(),
            width: options.width,
            height: options.height,
            fps: options.fps,
            bitrate: options.bitrate,
        };
        if self.0.webcam_requested(peer.to_string(), options) {
            Ok(())
        } else {
            Err("the phone couldn't".into())
        }
    }
    fn webcam_stop_requested(&self, peer: &DeviceId) {
        self.0.webcam_stop_requested(peer.to_string());
    }
    fn mic_requested(&self, peer: &DeviceId) -> Result<(), String> {
        if self.0.mic_requested(peer.to_string()) { Ok(()) } else { Err("not asked".into()) }
    }
    fn mic_stop_requested(&self, peer: &DeviceId) {
        self.0.mic_stop_requested(peer.to_string());
    }
    fn webcam_keyframe_requested(&self, peer: &DeviceId) {
        self.0.webcam_keyframe_requested(peer.to_string());
    }
    fn camera_capture_requested(
        &self,
        peer: &DeviceId,
        request: &core::CameraCaptureRequest,
    ) -> Result<(), String> {
        let mode = match request.mode {
            core::CameraCaptureMode::Photo => "photo",
            core::CameraCaptureMode::Scan => "scan",
        };
        if self.0.camera_capture_requested(peer.to_string(), request.request_id.clone(), mode.to_owned()) {
            Ok(())
        } else {
            Err("camera capture unavailable".into())
        }
    }
    fn camera_capture_cancelled(&self, peer: &DeviceId, request_id: &str) {
        self.0.camera_capture_cancelled(peer.to_string(), request_id.to_owned());
    }
    fn phone_apps(&self) -> Result<Vec<core::PhoneApp>, String> {
        Ok(self
            .0
            .phone_apps()
            .into_iter()
            .map(|a| core::PhoneApp { pkg: a.pkg, label: a.label, icon: a.icon })
            .collect())
    }
    fn app_act(&self, peer: &DeviceId, session: u32, act: core::AppAct) -> core::MirrorActed {
        self.0.app_act(peer.to_string(), session, act.into()).into()
    }
    fn sms_app(&self) -> Option<String> {
        self.0.sms_app()
    }
    fn sms_threads(&self, limit: u32) -> Result<Vec<core::SmsThread>, String> {
        Ok(self
            .0
            .sms_threads(limit)
            .into_iter()
            .map(|t| core::SmsThread {
                id: t.id,
                addresses: t.addresses,
                names: t.names,
                snippet: t.snippet,
                date: t.date,
                unread: t.unread,
                photo: t.photo,
            })
            .collect())
    }
    fn sms_messages(
        &self,
        thread: &str,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<core::SmsMessage>, String> {
        Ok(self
            .0
            .sms_messages(thread.to_owned(), before, limit)
            .into_iter()
            .map(|m| core::SmsMessage {
                id: m.id,
                thread: m.thread,
                address: m.address,
                body: m.body,
                date: m.date,
                outgoing: m.outgoing,
                status: m.status,
                parts: m
                    .parts
                    .into_iter()
                    .map(|p| core::SmsPart { id: p.id, mime: p.mime, size: p.size })
                    .collect(),
            })
            .collect())
    }
    fn sms_send(&self, to: &[String], body: &str) -> Result<(), String> {
        if self.0.sms_send(to.to_vec(), body.to_owned()) { Ok(()) } else { Err("not sent".into()) }
    }
    fn send_sms_with_attachments(
        &self,
        to: &[String],
        body: &str,
        attachments: &[core::SmsAttachment],
    ) -> Result<(), String> {
        if attachments.is_empty() {
            return self.sms_send(to, body);
        }
        let att: Vec<SmsAttachment> =
            attachments.iter().cloned().map(|a| SmsAttachment { mime: a.mime, data: a.data }).collect();
        if self.0.send_sms_with_attachments(to.to_vec(), body.to_owned(), att) {
            Ok(())
        } else {
            Err("not sent".into())
        }
    }
    fn sms_part(&self, id: &str) -> Result<(String, Vec<u8>), String> {
        let part = self.0.sms_part(id.to_owned()).ok_or("it's gone")?;
        Ok((part.mime, part.data))
    }
    fn call_command(&self, id: &str, command: core::CallCommand) -> Result<(), String> {
        let command = match command {
            core::CallCommand::Answer => CallCommand::Answer,
            core::CallCommand::Decline => CallCommand::Decline,
            core::CallCommand::Silence => CallCommand::Silence,
            core::CallCommand::Mute(on) => CallCommand::Mute { on },
            core::CallCommand::Speaker(on) => CallCommand::Speaker { on },
            core::CallCommand::Hold(on) => CallCommand::Hold { on },
            core::CallCommand::Dtmf(digit) => CallCommand::Dtmf { digit: digit.to_string() },
            core::CallCommand::Volume(up) => CallCommand::Volume { up },
        };
        if self.0.call_command(id.to_owned(), command) { Ok(()) } else { Err("the phone couldn't".into()) }
    }
    fn call_log(&self, before: Option<i64>, limit: u32) -> Result<Vec<core::CallLogEntry>, String> {
        Ok(self
            .0
            .call_log(before, limit)
            .into_iter()
            .map(|e| core::CallLogEntry {
                id: e.id,
                number: e.number,
                name: e.name,
                direction: e.direction,
                date: e.date,
                duration: e.duration,
                photo: e.photo,
            })
            .collect())
    }
    fn call_dial(&self, number: &str) -> Result<(), String> {
        if self.0.call_dial(number.to_owned()) { Ok(()) } else { Err("the phone couldn't".into()) }
    }
    fn call_sims(&self) -> Result<core::CallSims, String> {
        let sims = self.0.call_sims();
        let default = sims.iter().find(|s| s.is_default).map(|s| s.id.clone());
        Ok(core::CallSims {
            sims: sims.into_iter().map(|s| core::CallSim { id: s.id, label: s.label }).collect(),
            default,
        })
    }
    fn call_dial_on(&self, number: &str, sim: &str) -> Result<(), String> {
        if self.0.call_dial_on(number.to_owned(), sim.to_owned()) {
            Ok(())
        } else {
            Err("the phone couldn't".into())
        }
    }
    fn contacts(&self, query: Option<&str>, offset: u32, limit: u32) -> Result<Vec<core::Contact>, String> {
        Ok(self
            .0
            .contacts(query.map(str::to_owned), offset, limit)
            .into_iter()
            .map(|c| core::Contact {
                id: c.id,
                name: c.name,
                numbers: c
                    .numbers
                    .into_iter()
                    .map(|n| core::ContactNumber { number: n.number, label: n.label })
                    .collect(),
                starred: c.starred,
                photo: c.photo,
            })
            .collect())
    }
    fn open_photo(&self, id: &str) -> Result<core::OutgoingFile, String> {
        let file = self.0.open_photo(id.to_owned()).ok_or("it's gone")?;
        file_to_send(file).map_err(|e| e.to_string())
    }
    fn photo_albums(&self) -> Result<Vec<core::PhotoAlbum>, String> {
        Ok(self
            .0
            .photo_albums()
            .into_iter()
            .map(|a| core::PhotoAlbum { id: a.id, name: a.name, count: a.count, cover: a.cover })
            .collect())
    }
    fn photo_list(
        &self,
        album: Option<&str>,
        before: Option<(i64, &str)>,
        limit: u32,
    ) -> Result<Vec<core::PhotoItem>, String> {
        let (date, id) = before.map_or((None, String::new()), |(date, id)| (Some(date), id.to_owned()));
        Ok(self
            .0
            .photo_list(album.map(str::to_owned), date, id, limit)
            .into_iter()
            .map(|i| core::PhotoItem {
                id: i.id,
                name: i.name,
                date: i.date,
                size: i.size,
                width: i.width,
                height: i.height,
                duration: i.duration,
                album: i.album,
            })
            .collect())
    }
    fn photo_delete(&self, ids: &[String]) -> Result<u32, String> {
        Ok(self.0.photo_delete(ids.to_vec()))
    }
    fn photo_thumbs(&self, ids: &[String]) -> Result<Vec<core::PhotoThumb>, String> {
        Ok(self
            .0
            .photo_thumbs(ids.to_vec())
            .into_iter()
            .map(|t| core::PhotoThumb { id: t.id, data: t.data })
            .collect())
    }
    fn set_phone_toggle(&self, id: &str, value: &core::PhoneToggleValue) -> Result<(), String> {
        let value = match value {
            core::PhoneToggleValue::Bool(on) => PhoneToggleValue::Bool { on: *on },
            core::PhoneToggleValue::Level(level) => PhoneToggleValue::Level { level: *level },
            core::PhoneToggleValue::Mode(mode) => PhoneToggleValue::Mode { mode: mode.clone() },
        };
        if self.0.set_phone_toggle(id.to_owned(), value) { Ok(()) } else { Err("the phone couldn't".into()) }
    }
    fn storage_listing(&self, path: &str) -> Result<core::StorageListing, core::StorageError> {
        let listing = self.0.storage_list(path.to_owned())?;
        let entries = listing
            .entries
            .into_iter()
            .map(|e| core::StorageEntry {
                name: e.name,
                size: e.size,
                modified: e.modified,
                is_dir: e.is_dir,
            })
            .collect();
        Ok(core::StorageListing { entries, incomplete: listing.incomplete })
    }
    fn storage_open_read(&self, path: &str) -> Result<core::StorageReadFile, core::StorageError> {
        let file = self.0.storage_open_read(path.to_owned())?;
        let outgoing = file_to_send(file.source).map_err(|e| core::StorageError::Failed(e.to_string()))?;
        Ok(core::StorageReadFile { source: outgoing.source, size: file.size, modified: file.modified })
    }
    fn storage_write(
        &self,
        path: &str,
        staged: &std::path::Path,
        modified: Option<i64>,
    ) -> Result<core::StorageWriteDone, core::StorageError> {
        let staged = staged.to_string_lossy().into_owned();
        let done = self.0.storage_write(path.to_owned(), staged, modified, None)?;
        Ok(core::StorageWriteDone { size: done.size, modified: done.modified })
    }
    fn storage_write_expecting(
        &self,
        path: &str,
        staged: &std::path::Path,
        modified: Option<i64>,
        expect: core::StorageExpect,
    ) -> Result<core::StorageWriteDone, core::StorageError> {
        let staged = staged.to_string_lossy().into_owned();
        let done = self.0.storage_write(path.to_owned(), staged, modified, Some(expect.into()))?;
        Ok(core::StorageWriteDone { size: done.size, modified: done.modified })
    }
    fn storage_mkdir(&self, path: &str) -> Result<(), core::StorageError> {
        Ok(self.0.storage_mkdir(path.to_owned())?)
    }
    fn storage_rename(&self, from: &str, to: &str) -> Result<(), core::StorageError> {
        Ok(self.0.storage_rename(from.to_owned(), to.to_owned())?)
    }
    fn storage_delete(&self, path: &str, confirmed: bool) -> Result<(), core::StorageError> {
        Ok(self.0.storage_delete(path.to_owned(), confirmed, None)?)
    }
    fn storage_delete_expecting(
        &self,
        path: &str,
        confirmed: bool,
        expect: core::StorageExpect,
    ) -> Result<(), core::StorageError> {
        Ok(self.0.storage_delete(path.to_owned(), confirmed, Some(expect.into()))?)
    }
    fn mirror_sink(&self, peer: &DeviceId, session: u32) -> Option<Arc<dyn core::MirrorSink>> {
        if session != core::MIRROR_SCREEN {
            return None;
        }
        Some(Arc::new(FfiMirrorSink::new(peer.to_string(), self.1.clone(), self.2.clone())))
    }
}

pub(crate) struct KeyProtectorAdapter(pub(crate) Arc<dyn KeyProtector>);

/// Key files written with the Android Keystore protector.
const ANDROID_KEYSTORE_PROTECTOR: u8 = 2;

impl core::KeyProtector for KeyProtectorAdapter {
    fn id(&self) -> u8 {
        ANDROID_KEYSTORE_PROTECTOR
    }
    fn protect(&self, plaintext: &[u8]) -> std::io::Result<Vec<u8>> {
        self.0.protect(plaintext.to_vec()).map_err(std::io::Error::other)
    }
    fn unprotect(&self, ciphertext: &[u8]) -> std::io::Result<Vec<u8>> {
        self.0.unprotect(ciphertext.to_vec()).map_err(std::io::Error::other)
    }
}
