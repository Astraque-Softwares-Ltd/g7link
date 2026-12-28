// SPDX-License-Identifier: GPL-3.0-or-later
//! The recorder's notifications: a quiet one while it records, with Pause and
//! Stop, and one for the finished video.

use std::path::Path;

use g7link_core::PcCaptureError;

use crate::{
    i18n::tr,
    sys::{
        camera::Trouble,
        fmp4::Finished,
        toast::{self, Toast},
        tray::{self, CameraMenu, Recording},
    },
};

use super::{
    control::{Refusal, View, Why},
    desk::Notes,
    edit::save::Failed,
    session::Phase,
    source::What,
    stage::Shown,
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
pub(super) fn trouble_text(view: &View) -> Option<String> {
    if let Some(secs) = view.room_secs {
        return Some(tr!("Recorder", "The disk has room for %1 more.", minutes(secs)));
    }
    if view.unheard {
        return Some(tr!("Recorder", "Nothing comes from the microphone. Is it switched off somewhere?"));
    }
    if view.unseen {
        return Some(tr!("Recorder", "Nothing comes from the camera. Is it still connected?"));
    }
    view.slowed.map(|fps| tr!("Recorder", "This PC can't keep up. It records %1 frames a second now.", fps))
}

/// Shows what the recording is doing.
pub(super) fn recording(view: &View) {
    let stop = (STOP.to_owned(), tr!("Recorder", "Stop"));
    let trouble = trouble_text(view);
    match view.phase {
        Phase::Countdown(_) | Phase::Recording => {
            let pause = (PAUSE.to_owned(), tr!("Recorder", "Pause"));
            let body = trouble.unwrap_or_else(|| tr!("Recorder", "Click to pause and open the recorder."));
            let title = match view.filmed {
                true => tr!("Recorder", "Recording the camera"),
                false => tr!("Recorder", "Recording the screen"),
            };
            show(title, body, vec![pause, stop]);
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

/// "1:02:03".
fn time(secs: u64) -> String {
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// What the tray's menu offers for it.
fn menu_for(view: &View) -> Option<Recording> {
    let time = time(view.recorded_secs);
    let (tip, pause) = match view.phase {
        Phase::Idle | Phase::Arming | Phase::Saving => return None,
        Phase::Countdown(_) | Phase::Recording => {
            (tr!("Recorder", "Recording · %1", time), tr!("Recorder", "Pause recording"))
        }
        Phase::Paused { .. } => {
            (tr!("Recorder", "Recording paused · %1", time), tr!("Recorder", "Resume recording"))
        }
    };
    let mute = match view.muted {
        true => tr!("Recorder", "Switch the microphone on"),
        false => tr!("Recorder", "Switch the microphone off"),
    };
    let ways = Shown::ALL.map(|shown| match shown {
        Shown::Bubble => tr!("Recorder", "In a corner"),
        Shown::Whole => tr!("Recorder", "Only the camera"),
        Shown::Nothing => tr!("Recorder", "Hidden"),
    });
    let camera = view.camera.map(|now| CameraMenu {
        title: tr!("Recorder", "Camera"),
        ways,
        now: Shown::ALL.iter().position(|shown| *shown == now).unwrap_or(0),
    });
    let stop = tr!("Recorder", "Stop and save");
    let draw = match view.drawing {
        Some(_) => tr!("Recorder", "Stop drawing"),
        None => tr!("Recorder", "Draw on the screen"),
    };
    let (mute, draw) = (view.hears.then_some(mute), view.can_draw.then_some(draw));
    Some(Recording { tip, stop, pause, mute, draw, camera })
}

pub(super) fn menu(view: &View) {
    tray::set_recording(menu_for(view).as_ref());
}

/// Why a recording that ended by itself did, or `None` when the user ended it.
pub(super) fn why_text(why: &Why, what: What) -> Option<String> {
    match why {
        Why::Asked => None,
        Why::ScreenGone if what == What::Camera => Some(tr!("Recorder", "It ended when the camera stopped.")),
        Why::ScreenGone => Some(tr!("Recorder", "It ended when the screen stopped being shared.")),
        Why::NoRoom => Some(tr!("Recorder", "It ended because the disk is almost full.")),
        Why::Failed(_) => Some(tr!("Recorder", "It ended early because something went wrong.")),
    }
}

/// Why nothing comes from the camera.
pub(super) fn camera_text(trouble: &Trouble) -> String {
    match trouble {
        Trouble::Busy => tr!("Recorder", "Another app is using the camera."),
        Trouble::Gone => tr!("Recorder", "The camera isn't connected."),
        Trouble::Forbidden => tr!("Recorder", "This account isn't allowed to use the camera."),
        Trouble::Failed(_) => {
            tr!("Recorder", "The camera doesn't work. Plug it in again, or choose another one.")
        }
    }
}

/// Why there's no recording. `None` when the user chose so.
pub(super) fn refusal_text(refusal: &Refusal) -> Option<String> {
    let error = match refusal {
        Refusal::Camera(trouble) => return Some(camera_text(trouble)),
        Refusal::Screen(error) => error,
    };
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

fn saved_toast(path: &Path, body: String, done: bool) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let actions = vec![
        (crate::transfers::ACTION_OPEN.into(), tr!("Recorder", "Open")),
        (crate::transfers::ACTION_SHOW.into(), tr!("Recorder", "Show in folder")),
    ];
    toast::show(Toast {
        device: crate::transfers::TOAST_GROUP.into(),
        key: path.to_string_lossy().into_owned(),
        title: name,
        body,
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: if done { actions } else { Vec::new() },
        reply: None,
        silent: !done,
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
    if notes.no_camera {
        return Some(tr!("Recorder", "There's no camera in it: none was connected."));
    }
    if notes.unseen {
        return Some(tr!("Recorder", "Nothing came from the camera at the end. It may have been unplugged."));
    }
    let slowest = notes.slowest?;
    Some(tr!("Recorder", "This PC couldn't keep up, so parts of it have only %1 frames a second.", slowest))
}

/// It isn't there any more, or has another name.
pub(super) fn gone(path: &Path) {
    toast::remove(crate::transfers::TOAST_GROUP, &path.to_string_lossy());
}

/// The recording is there, and changes once more.
pub(super) fn zooming(path: &Path) {
    saved_toast(
        path,
        tr!("Recorder", "Zooming in where you clicked. It will be in Videos in a moment."),
        false,
    );
}

/// `note` is what the user should know about it.
pub(super) fn saved(path: &Path, what: What, zoomed: bool, note: Option<String>) {
    let body = note.unwrap_or_else(|| match what {
        What::Camera => tr!("Recorder", "Camera recording saved in Videos"),
        _ if zoomed => tr!("Recorder", "Saved in Videos, zoomed in where you clicked"),
        _ => tr!("Recorder", "Screen recording saved in Videos"),
    });
    saved_toast(path, body, true);
}

/// Why a recording isn't zoomed in. `None` when the user chose so.
pub(super) fn unzoomed_text(failed: &Failed) -> Option<String> {
    match failed {
        Failed::Stopped => None,
        Failed::File(error) if error.kind() == std::io::ErrorKind::StorageFull => {
            Some(tr!("Recorder", "Saved in Videos. There isn't enough room on the disk to zoom in."))
        }
        _ => Some(tr!("Recorder", "Saved in Videos. It couldn't be zoomed in.")),
    }
}

pub(super) fn recovered(file: &Finished) {
    saved_toast(
        &file.path,
        tr!("Recorder", "G7 Link closed while recording. The recording is recovered."),
        true,
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_offers_what_the_recording_can_do() {
        let mut view = View { phase: Phase::Recording, recorded_secs: 62, ..View::default() };
        let menu = menu_for(&view).expect("it records");
        assert_eq!((menu.tip.as_str(), menu.pause.as_str()), ("Recording · 01:02", "Pause recording"));
        assert_eq!((menu.mute, menu.camera), (None, None), "it has neither");

        view.phase = Phase::Paused { locked: false };
        (view.recorded_secs, view.hears, view.muted) = (3723, true, true);
        view.camera = Some(Shown::Whole);
        let menu = menu_for(&view).expect("it's paused");
        assert_eq!(
            (menu.tip.as_str(), menu.pause.as_str()),
            ("Recording paused · 1:02:03", "Resume recording")
        );
        assert_eq!(menu.mute.as_deref(), Some("Switch the microphone on"));
        let camera = menu.camera.expect("there's one in it");
        assert_eq!(camera.ways[camera.now], "Only the camera");

        for phase in [Phase::Idle, Phase::Arming, Phase::Saving] {
            assert_eq!(menu_for(&View { phase, ..view.clone() }), None);
        }
    }
}
