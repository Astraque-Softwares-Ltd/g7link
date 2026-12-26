// SPDX-License-Identifier: GPL-3.0-or-later
//! The recorder's notifications: a quiet one while it records, with Pause and
//! Stop, and one for the finished video.

use std::path::Path;

use g7link_core::PcCaptureError;

use crate::{
    i18n::tr,
    sys::{
        fmp4::Finished,
        toast::{self, Toast},
    },
};

use super::{
    control::{View, Why},
    desk::Notes,
    session::Phase,
};

/// The group of the notification shown while recording.
pub const TOAST_GROUP: &str = "recorder";
const KEY: &str = "recording";
const PAUSE: &str = "pause";
const RESUME: &str = "resume";
const STOP: &str = "stop";

fn show(title: String, body: String, actions: Vec<(String, String)>) {
    toast::show(Toast {
        device: TOAST_GROUP.into(),
        key: KEY.into(),
        title,
        body,
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions,
        reply: None,
        // Kept out of sight: a banner would be in the video.
        silent: true,
        progress: None,
        call: false,
    });
}

/// "about 9 minutes", for the room that's left.
fn minutes(secs: u64) -> String {
    match secs / 60 {
        0 | 1 => tr!("Recorder", "about a minute"),
        minutes => tr!("Recorder", "about %1 minutes", minutes),
    }
}

/// What is wrong with a recording that runs, the most pressing first.
pub(super) fn trouble_text(room_secs: Option<u64>, slowed: Option<u32>, unheard: bool) -> Option<String> {
    if let Some(secs) = room_secs {
        return Some(tr!("Recorder", "The disk has room for %1 more.", minutes(secs)));
    }
    if unheard {
        return Some(tr!("Recorder", "Nothing comes from the microphone. Is it switched off somewhere?"));
    }
    slowed.map(|fps| tr!("Recorder", "This PC can't keep up. It records %1 frames a second now.", fps))
}

/// Shows what the recording is doing.
pub(super) fn recording(view: &View) {
    let stop = (STOP.to_owned(), tr!("Recorder", "Stop"));
    let trouble = trouble_text(view.room_secs, view.slowed, view.unheard);
    match view.phase {
        Phase::Countdown(_) | Phase::Recording => {
            let pause = (PAUSE.to_owned(), tr!("Recorder", "Pause"));
            let body = trouble.unwrap_or_else(|| tr!("Recorder", "Click to pause and open the recorder."));
            show(tr!("Recorder", "Recording the screen"), body, vec![pause, stop]);
        }
        Phase::Paused { locked } => {
            let resume = (RESUME.to_owned(), tr!("Recorder", "Resume"));
            let body = trouble.unwrap_or_else(|| match locked {
                true => tr!("Recorder", "It paused when this PC was locked."),
                false => tr!("Recorder", "Click to open the recorder."),
            });
            show(tr!("Recorder", "Recording paused"), body, vec![resume, stop]);
        }
        Phase::Idle | Phase::Arming | Phase::Saving => toast::remove(TOAST_GROUP, KEY),
    }
}

/// Why a recording that ended by itself did, or `None` when the user ended it.
pub(super) fn why_text(why: &Why) -> Option<String> {
    match why {
        Why::Asked => None,
        Why::ScreenGone => Some(tr!("Recorder", "It ended when the screen stopped being shared.")),
        Why::NoRoom => Some(tr!("Recorder", "It ended because the disk is almost full.")),
        Why::Failed(_) => Some(tr!("Recorder", "It ended early because something went wrong.")),
    }
}

/// Why there's no recording. `None` when the user chose so.
pub(super) fn refusal_text(error: &PcCaptureError) -> Option<String> {
    match error {
        PcCaptureError::Declined => None,
        PcCaptureError::Locked => Some(tr!("Recorder", "Unlock this PC to record its screen.")),
        PcCaptureError::Unsupported => Some(tr!(
            "Recorder",
            "This desktop doesn't let apps record the screen. On Wayland it needs PipeWire and a desktop portal."
        )),
        _ => Some(tr!("Recorder", "The screen couldn't be recorded. Try again, or choose another screen.")),
    }
}

pub(super) fn no_room_text() -> String {
    tr!("Recorder", "There isn't enough free space in Videos to record.")
}

fn saved_toast(path: &Path, body: String) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    toast::show(Toast {
        device: crate::transfers::TOAST_GROUP.into(),
        key: path.to_string_lossy().into_owned(),
        title: name,
        body,
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: vec![
            (crate::transfers::ACTION_OPEN.into(), tr!("Recorder", "Open")),
            (crate::transfers::ACTION_SHOW.into(), tr!("Recorder", "Show in folder")),
        ],
        reply: None,
        silent: false,
        progress: None,
        call: false,
    });
}

/// What to know about a recording that's saved.
pub(super) fn notes_text(notes: Notes) -> Option<String> {
    if notes.silent {
        return Some(tr!(
            "Recorder",
            "It has no sound: that needs FFmpeg's libavcodec, and parec or pw-record."
        ));
    }
    if notes.unheard {
        return Some(tr!("Recorder", "Nothing came from the microphone. Is it switched off somewhere?"));
    }
    let slowest = notes.slowest?;
    Some(tr!("Recorder", "This PC couldn't keep up, so parts of it have only %1 frames a second.", slowest))
}

/// `note` is what the user should know about it.
pub(super) fn saved(file: &Finished, note: Option<String>) {
    let body = note.unwrap_or_else(|| tr!("Recorder", "Screen recording saved in Videos"));
    saved_toast(&file.path, body);
}

pub(super) fn recovered(file: &Finished) {
    saved_toast(&file.path, tr!("Recorder", "G7 Link closed while recording. The recording is recovered."));
}

pub(super) fn unfinished() {
    toast::show(Toast {
        device: TOAST_GROUP.into(),
        key: "unfinished".into(),
        title: tr!("Recorder", "Screen recording"),
        body: unfinished_text(),
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: Vec::new(),
        reply: None,
        silent: false,
        progress: None,
        call: false,
    });
}

pub(super) fn unfinished_text() -> String {
    tr!("Recorder", "The recording couldn't be finished. G7 Link tries again when it starts next.")
}

/// What the user chose on the notification.
pub fn on_toast(action: Option<&str>) {
    match action {
        Some(PAUSE) => super::pause(),
        Some(RESUME) => super::resume(),
        Some(STOP) => super::stop(),
        _ => super::open(),
    }
}
