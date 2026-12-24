// SPDX-License-Identifier: MPL-2.0
//! What the app implements for the core: `Platform`, `KeyProtector`, `EventListener`.

use g7link_core as core;

use crate::Result;
use crate::control_records::PhoneToggleValue;
use crate::event::Event;
use crate::media_records::MediaAction;
use crate::mirror_records::{AppAct, AppActed, MirrorInputEvent, MirrorOptions, PhoneApp, WebcamOptions};
use crate::notification_records::TaskNotify;
use crate::phone_content_records::{
    CallCommand, CallLogEntry, CallSim, Contact, PhotoAlbum, PhotoItem, PhotoThumb, SmsAttachment,
    SmsMessage, SmsPartData, SmsThread,
};
use crate::storage_records::{
    StorageExpect, StorageListing, StorageReadFile, StorageWriteDone, WatchFileOffer,
};
use crate::transfer_records::FileToSend;

// ---- Foreign interfaces (implemented in Kotlin) ----

/// Why a notification couldn't be dismissed or its action run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum NotificationFailure {
    /// The notification or action is gone.
    #[error("no longer exists")]
    NotFound,
    /// Not possible here (e.g. notification access was revoked).
    #[error("not available")]
    Unsupported,
    /// `reason` is for logs; never put notification content in it.
    #[error("failed: {reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for NotificationFailure {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        NotificationFailure::Failed { reason: e.reason }
    }
}

impl From<NotificationFailure> for core::NotificationError {
    fn from(f: NotificationFailure) -> Self {
        match f {
            NotificationFailure::NotFound => core::NotificationError::NotFound,
            NotificationFailure::Unsupported => core::NotificationError::Unsupported,
            NotificationFailure::Failed { reason } => core::NotificationError::Failed(reason),
        }
    }
}

/// Why a media command didn't run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum MediaFailure {
    /// The player is gone.
    #[error("no such player")]
    NotFound,
    /// The player can't do that (or media access was revoked).
    #[error("not available")]
    Unsupported,
    /// `reason` is for logs.
    #[error("failed: {reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for MediaFailure {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        MediaFailure::Failed { reason: e.reason }
    }
}

impl From<MediaFailure> for core::MediaError {
    fn from(f: MediaFailure) -> Self {
        match f {
            MediaFailure::NotFound => core::MediaError::NotFound,
            MediaFailure::Unsupported => core::MediaError::Unsupported,
            MediaFailure::Failed { reason } => core::MediaError::Failed(reason),
        }
    }
}

/// Why a phone storage operation failed (`docs/protocol/storage.md`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum StorageFailure {
    #[error("no longer exists")]
    NotFound,
    #[error("access denied")]
    Denied,
    #[error("invalid path: {reason}")]
    Invalid { reason: String },
    #[error("not enough space")]
    NoSpace,
    /// What's there isn't what the PC expects, so it was left as it is.
    #[error("changed in the meantime")]
    Conflict,
    #[error("not available")]
    Unsupported,
    #[error("failed: {reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for StorageFailure {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        StorageFailure::Failed { reason: e.reason }
    }
}

impl From<StorageFailure> for core::StorageError {
    fn from(f: StorageFailure) -> Self {
        match f {
            StorageFailure::NotFound => core::StorageError::NotFound,
            StorageFailure::Denied => core::StorageError::Denied,
            StorageFailure::Invalid { reason } => core::StorageError::Invalid(reason),
            StorageFailure::NoSpace => core::StorageError::NoSpace,
            StorageFailure::Conflict => core::StorageError::Conflict,
            StorageFailure::Unsupported => core::StorageError::Unsupported,
            StorageFailure::Failed { reason } => core::StorageError::Failed(reason),
        }
    }
}

/// What the app does for the core: ring the phone, act on its
/// notifications.
#[uniffi::export(with_foreign)]
pub trait Platform: Send + Sync {
    /// Ring loudly, even in silent mode, until `stop_ringing`.
    fn start_ringing(&self);
    fn stop_ringing(&self);
    /// A PC dismissed this notification.
    fn dismiss_notification(&self, key: String) -> Result<(), NotificationFailure>;
    /// A PC ran this notification's action; `reply` is the text for a reply
    /// action.
    fn run_notification_action(
        &self,
        key: String,
        action: String,
        reply: Option<String>,
    ) -> Result<(), NotificationFailure>;
    /// A PC sent this text: put it on the clipboard. False if that failed.
    fn set_clipboard(&self, text: String) -> bool;
    /// A PC sent this text (with optional HTML and RTF rich text): put it on
    /// the clipboard. False if that failed.
    fn set_clipboard_rich(&self, text: String, html: Option<String>, rtf: Option<String>) -> bool;
    /// A PC sent a password or the like: put it on the clipboard marked
    /// sensitive. False if that failed.
    fn set_clipboard_private(&self, text: String) -> bool;
    /// Takes that password off the clipboard, if it's still what's there.
    fn clear_clipboard_private(&self, text: String);
    /// A PC sent this image (`image/png` or `image/jpeg`): put it on the
    /// clipboard. False if that failed.
    fn set_clipboard_image(&self, mime: String, bytes: Vec<u8>) -> bool;
    /// A paired device asked one of this phone's media players to do
    /// something; `position` (milliseconds) is set for seeking.
    fn media_command(
        &self,
        player: String,
        action: MediaAction,
        position: Option<u64>,
    ) -> Result<(), MediaFailure>;
    /// A paired PC sent a web link (http or https, checked) to open.
    /// False if it couldn't be shown.
    fn open_link(&self, from_id: String, url: String) -> bool;
    /// Play on phone: a paired PC offers to stream what its `player` plays
    /// (`title`). Show the offer; taking it starts PC mirroring with
    /// `watch` set to `player`, or with `file`, plays that video file read
    /// with `watch_file_read`. False if it couldn't be shown.
    fn watch_offered(
        &self,
        from_id: String,
        player: String,
        title: Option<String>,
        file: Option<WatchFileOffer>,
    ) -> bool;
    /// A paired PC sent an ongoing or completed task notification (`task.notify`).
    /// False if it couldn't be shown.
    fn task_notify(&self, from_id: String, task: TaskNotify) -> bool;
    /// A PC asked for a photo or video from the gallery: open it, or
    /// `null` when it's gone.
    fn open_photo(&self, id: String) -> Option<FileToSend>;
    /// A PC asked for this phone's photo albums (folders), Camera and
    /// Screenshots first, then by count.
    fn photo_albums(&self) -> Vec<PhotoAlbum>;
    /// A PC asked for photos and videos in `album` (or all when null),
    /// newest first by date, then by media ID (highest first). When
    /// `before` is set, only items after the previous page's last one:
    /// older than `before`, or of that date with an ID below `before_id`
    /// (none of that date when `before_id` is empty).
    fn photo_list(
        &self,
        album: Option<String>,
        before: Option<i64>,
        before_id: String,
        limit: u32,
    ) -> Vec<PhotoItem>;
    /// A PC asked for small JPEG thumbnails (at most 32 KiB each) for
    /// these gallery item IDs.
    fn photo_thumbs(&self, ids: Vec<String>) -> Vec<PhotoThumb>;
    /// A PC asked to move these gallery items to the trash. Returns how many went.
    fn photo_delete(&self, ids: Vec<String>) -> u32;
    /// A PC asked to answer, decline or silence call `id` (the call in
    /// progress). False if the phone couldn't.
    fn call_command(&self, id: String, command: CallCommand) -> bool;
    /// A PC asked for recent calls before `before` (Unix ms; the latest when
    /// null), newest first.
    fn call_log(&self, before: Option<i64>, limit: u32) -> Vec<CallLogEntry>;
    /// A PC asked to call `number` (or open the dialer with it filled in).
    /// False if the phone couldn't.
    fn call_dial(&self, number: String) -> bool;
    /// A PC asked which SIMs this phone calls with.
    fn call_sims(&self) -> Vec<CallSim>;
    /// Like `call_dial`, on the SIM `sim` (an id from `call_sims`).
    fn call_dial_on(&self, number: String, sim: String) -> bool;
    /// A PC asked for contacts matching `query` (or all with phone numbers
    /// when null), favorites first then alphabetical, skipping `offset`.
    fn contacts(&self, query: Option<String>, offset: u32, limit: u32) -> Vec<Contact>;
    /// A PC asked for this phone's screen (and, with `audio`, its sound):
    /// ask the user (then call `mirror_open`, and `mirror_open_audio` for
    /// the sound). With `app` (and a `session` other than 0): run that app
    /// on a display of its own and stream it with `mirror_open`, its config
    /// packets carrying the session. False if it can't.
    fn mirror_requested(&self, pc_id: String, options: MirrorOptions) -> bool;
    /// The PC stopped watching the screen (session 0) or an app window.
    fn mirror_stop_requested(&self, pc_id: String, session: u32);
    /// The PC needs a keyframe.
    fn mirror_keyframe_requested(&self, pc_id: String, session: u32);
    /// The PC resized an app window (`session` != 0) to `width × height`.
    fn mirror_resize_requested(&self, pc_id: String, session: u32, width: u32, height: u32);
    /// The PC updated `stay_awake` or `screen_off` while mirroring the screen (`session == 0`).
    fn mirror_power_requested(&self, pc_id: String, stay_awake: bool, screen_off: bool);
    /// The PC wants the phone's sound sent to it, or left on the phone, while
    /// mirroring the screen.
    fn mirror_sound_requested(&self, pc_id: String, on: bool);
    /// The PC's mouse or keyboard on the mirrored screen (only while this
    /// phone offers `mirror.input`) or an app window. Return quickly.
    fn mirror_input(&self, pc_id: String, session: u32, input: MirrorInputEvent);
    /// Whether the phone's lock screen is up: a PC then opens no app windows
    /// on it. Return quickly.
    fn phone_locked(&self) -> bool;
    /// A PC asked for this phone's camera as a webcam: start streaming (or
    /// ask the user) and call `webcam_open`. False if it can't or the user
    /// declined.
    fn webcam_requested(&self, pc_id: String, options: WebcamOptions) -> bool;
    /// The PC stopped watching the webcam stream.
    fn webcam_stop_requested(&self, pc_id: String);
    /// A PC asked for this phone's microphone (`docs/protocol/mic.md`): ask
    /// the user, then stream with `mic_open`. False if it couldn't ask.
    fn mic_requested(&self, pc_id: String) -> bool;
    /// The PC stopped listening to this phone's microphone: stop recording.
    fn mic_stop_requested(&self, pc_id: String);
    /// The PC needs a fresh H.264 keyframe on the webcam stream.
    fn webcam_keyframe_requested(&self, pc_id: String);
    /// A PC asked this phone to capture a photo or scan a document (`mode` is
    /// `"photo"` or `"scan"`). Return `true` if the capture UI was launched.
    fn camera_capture_requested(&self, pc_id: String, request_id: String, mode: String) -> bool;
    /// The PC cancelled an in-flight Continuity Camera capture request.
    fn camera_capture_cancelled(&self, pc_id: String, request_id: String);
    /// A PC asked for the apps it may open in windows (launchable ones).
    fn phone_apps(&self) -> Vec<PhoneApp>;
    /// An agent on a PC finds an app this phone's user is building, or uses
    /// the one in its window (`session`, opened with `MirrorOptions.agent`).
    /// Answers once the app settled: up to a few seconds.
    fn app_act(&self, pc_id: String, session: u32, act: AppAct) -> AppActed;
    /// A PC asked for the latest conversations, newest first.
    fn sms_threads(&self, limit: u32) -> Vec<SmsThread>;
    /// The default SMS app's package name, sent with the conversations so a
    /// PC can show its icon. Null when unknown.
    fn sms_app(&self) -> Option<String>;
    /// A PC asked for a conversation's messages before `before` (Unix ms;
    /// the latest when null), newest first.
    fn sms_messages(&self, thread: String, before: Option<i64>, limit: u32) -> Vec<SmsMessage>;
    /// A PC asked to send a text (checked: 1-20 recipients, not empty).
    /// False if it couldn't be sent.
    fn sms_send(&self, to: Vec<String>, body: String) -> bool;
    /// A PC asked to send a text or MMS with optional image attachments.
    /// False if it couldn't be sent.
    fn send_sms_with_attachments(
        &self,
        to: Vec<String>,
        body: String,
        attachments: Vec<SmsAttachment>,
    ) -> bool;
    /// A PC asked for a message's attachment; null when it's gone.
    fn sms_part(&self, id: String) -> Option<SmsPartData>;
    /// A PC asked to change one of this phone's quick settings (`id`: `"dnd"`,
    /// `"ringer"`, `"flashlight"`, `"volume"`, `"brightness"`, `"wifi"`,
    /// `"bluetooth"`). False if the phone couldn't.
    fn set_phone_toggle(&self, id: String, value: PhoneToggleValue) -> bool;
    /// A PC asked to list a folder in this phone's storage (`""` is root).
    fn storage_list(&self, path: String) -> Result<StorageListing, StorageFailure>;
    /// A PC asked to open a file in this phone's storage for ranged reading.
    fn storage_open_read(&self, path: String) -> Result<StorageReadFile, StorageFailure>;
    /// A PC finished uploading a file to `staged_path`: move/copy it into
    /// `path` in this phone's storage. With `expect`, only if that's what is
    /// at `path` right before; otherwise it fails with `Conflict`.
    fn storage_write(
        &self,
        path: String,
        staged_path: String,
        modified: Option<i64>,
        expect: Option<StorageExpect>,
    ) -> Result<StorageWriteDone, StorageFailure>;
    /// A PC asked to create a folder at `path` in this phone's storage.
    fn storage_mkdir(&self, path: String) -> Result<(), StorageFailure>;
    /// A PC asked to rename or move `from` to `to` in this phone's storage.
    fn storage_rename(&self, from: String, to: String) -> Result<(), StorageFailure>;
    /// A PC asked to delete `path` in this phone's storage (`confirmed`: the
    /// PC user confirmed permanent deletion if trash isn't available). With
    /// `expect`, only if that's what is there right before; otherwise it fails
    /// with `Conflict`.
    fn storage_delete(
        &self,
        path: String,
        confirmed: bool,
        expect: Option<StorageExpect>,
    ) -> Result<(), StorageFailure>;
}

/// Encrypts the device key at rest (Android: a Keystore key).
#[uniffi::export(with_foreign)]
pub trait KeyProtector: Send + Sync {
    fn protect(&self, plaintext: Vec<u8>) -> Result<Vec<u8>>;
    fn unprotect(&self, ciphertext: Vec<u8>) -> Result<Vec<u8>>;
}

/// Receives core events on a core thread. Hand them off; don't block.
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: Event);
}
