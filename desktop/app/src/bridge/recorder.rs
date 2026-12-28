// SPDX-License-Identifier: GPL-3.0-or-later
//! `Recorder`: QML singleton for the screen recorder's window. The choices for
//! the next recording, what a running one is doing, and how the last one ended.

use std::{
    pin::Pin,
    sync::{Mutex, PoisonError},
};

use cxx_qt::{CxxQtThread, Threading};
use cxx_qt_lib::QString;
use serde_json::json;

use crate::{
    recorder::{
        self, Answer, Bubble, COUNTDOWNS, Drawing, Ended, Facts, Form, Format, Ground, LEAST, Level, Offer,
        Options, Phase, Question, Shown, Size, Spot, What,
    },
    state::Changes,
    sys::picture::{Area, Still},
};

use super::{native::ffi, panel::BRUSH};

/// The view of the picture a question is about.
const STILL: &str = "recorder-still";
/// The view of the camera.
const CAMERA: &str = "recorder-camera";
/// The view of what's behind a drawing.
const BEHIND: &str = "recorder-pen";

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        // Goes up each time the window is asked for.
        #[qproperty(i32, asked)]
        // Goes up each time its shortcut is pressed with nothing to stop.
        #[qproperty(i32, called)]
        // "idle", "arming", "choosing", "countdown", "recording", "paused" or
        // "saving". While choosing, the recorder's windows stay away, but for
        // the one that asks `question`.
        #[qproperty(QString, phase)]
        #[qproperty(i32, count)]
        #[qproperty(bool, locked)]
        #[qproperty(i32, seconds)]
        #[qproperty(bool, muted)]
        // What of the camera is in the video now: "bubble", "whole" for
        // nothing else, or "nothing"; empty without one over the screen.
        #[qproperty(QString, camera)]
        // There's a microphone in the video.
        #[qproperty(bool, hears)]
        // The recorder's own windows can't get into the video.
        #[qproperty(bool, apart)]
        // The part of the desktop that's recorded, and whether that's in the
        // screen's own `pixels`; empty where that isn't known. RecorderGround
        // reads it.
        #[qproperty(QString, ground)]
        // The screen can be drawn on while it's recorded.
        #[qproperty(bool, can_draw, cxx_name = "canDraw")]
        // Set while the user draws: the `color` (0 to 4), and whether it's a
        // `still` that's drawn on, which goes to the "recorder-pen" view.
        #[qproperty(QString, pen)]
        // The speaker's notes are open. They stay away while they'd be in the
        // video.
        #[qproperty(bool, notes_open, cxx_name = "notesOpen")]
        // What's wrong with the recording that runs, in words.
        #[qproperty(QString, trouble)]
        // The controls at the edge of the screen are wanted, and there's no way
        // to have them on this desktop.
        #[qproperty(bool, bar_wanted, cxx_name = "barWanted")]
        #[qproperty(bool, bar_missing, cxx_name = "barMissing")]
        #[qproperty(QString, setup)]
        #[qproperty(QString, ended)]
        #[qproperty(QString, question)]
        type Recorder = super::RecorderRust;
    }

    impl cxx_qt::Threading for Recorder {}
    impl cxx_qt::Initialize for Recorder {}

    unsafe extern "RustQt" {
        // One of the controls was clicked.
        #[qsignal]
        #[cxx_name = "barClicked"]
        fn bar_clicked(self: Pin<&mut Recorder>, act: QString);
    }

    unsafe extern "RustQt" {
        #[qinvokable]
        fn open(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "lookAt"]
        fn look_at(self: &Recorder, width: i32, height: i32);
        #[qinvokable]
        fn start(self: &Recorder);
        #[qinvokable]
        fn pause(self: &Recorder);
        #[qinvokable]
        fn resume(self: &Recorder);
        #[qinvokable]
        fn stop(self: &Recorder);
        #[qinvokable]
        fn cancel(self: &Recorder);
        #[qinvokable]
        fn restart(self: &Recorder);
        #[qinvokable]
        fn mute(self: &Recorder, on: bool);
        // "screen", "window" or "area".
        #[qinvokable]
        #[cxx_name = "setWhat"]
        fn set_what(self: &Recorder, what: &QString);
        // The picture `question` is about goes to the "recorder-still" view.
        #[qinvokable]
        #[cxx_name = "showPicture"]
        fn show_picture(self: &Recorder);
        // The answer: a part of the picture, or one of `question.spots`.
        #[qinvokable]
        #[cxx_name = "choosePart"]
        fn choose_part(self: &Recorder, x: i32, y: i32, width: i32, height: i32);
        #[qinvokable]
        #[cxx_name = "chooseSpot"]
        fn choose_spot(self: &Recorder, index: i32);
        #[qinvokable]
        #[cxx_name = "forgetPart"]
        fn forget_part(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "setMicrophone"]
        fn set_microphone(self: &Recorder, on: bool);
        // The id of one of `setup.microphones`; empty is the desktop's default.
        #[qinvokable]
        #[cxx_name = "chooseMicrophone"]
        fn choose_microphone(self: &Recorder, id: &QString);
        // Listens to the microphone, for `loudness` (0 to 1).
        #[qinvokable]
        #[cxx_name = "showLevel"]
        fn show_level(self: &Recorder, on: bool);
        #[qinvokable]
        fn loudness(self: &Recorder) -> f32;
        #[qinvokable]
        #[cxx_name = "useCamera"]
        fn use_camera(self: &Recorder, on: bool);
        // The id of one of `setup.cameras`.
        #[qinvokable]
        #[cxx_name = "chooseCamera"]
        fn choose_camera(self: &Recorder, id: &QString);
        // Sends the camera to the "recorder-camera" view, if it's wanted.
        #[qinvokable]
        #[cxx_name = "showPreview"]
        fn show_preview(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setMirrored"]
        fn set_mirrored(self: &Recorder, on: bool);
        // "circle", "square", "wide" or "tall".
        #[qinvokable]
        #[cxx_name = "setBubbleForm"]
        fn set_bubble_form(self: &Recorder, form: &QString);
        // "small", "medium" or "large".
        #[qinvokable]
        #[cxx_name = "setBubbleSize"]
        fn set_bubble_size(self: &Recorder, size: &QString);
        // Where the bubble's middle is to be, from 0 to 1 across the video.
        #[qinvokable]
        #[cxx_name = "moveBubble"]
        fn move_bubble(self: &Recorder, x: f32, y: f32);
        // One of the values of `camera`.
        #[qinvokable]
        #[cxx_name = "showCamera"]
        fn show_camera(self: &Recorder, shown: &QString);
        // The next of them.
        #[qinvokable]
        #[cxx_name = "nextCamera"]
        fn next_camera(self: &Recorder);
        // A paused recording goes on first.
        #[qinvokable]
        fn draw(self: &Recorder, on: bool);
        // The recorder's windows are closed, now that it records: pictures of
        // the screen come from here on.
        #[qinvokable]
        fn clear(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "choosePen"]
        fn choose_pen(self: &Recorder, color: i32);
        #[qinvokable]
        #[cxx_name = "showBehind"]
        fn show_behind(self: &Recorder);
        #[qinvokable]
        fn notes(self: &Recorder) -> QString;
        // False if they can't be saved.
        #[qinvokable]
        #[cxx_name = "keepNotes"]
        fn keep_notes(self: &Recorder, text: &QString) -> bool;
        // How large they're shown, and how fast they roll by, 0 for not.
        #[qinvokable]
        #[cxx_name = "setNotesLook"]
        fn set_notes_look(self: &Recorder, size: i32, speed: i32);
        #[qinvokable]
        #[cxx_name = "setPcSound"]
        fn set_pc_sound(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setPointer"]
        fn set_pointer(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setLessNoise"]
        fn set_less_noise(self: &Recorder, on: bool);
        // Shows where the mouse is clicked.
        #[qinvokable]
        #[cxx_name = "setClicks"]
        fn set_clicks(self: &Recorder, on: bool);
        // Zooms finished recordings in where the mouse was clicked.
        #[qinvokable]
        #[cxx_name = "setAutoZoom"]
        fn set_auto_zoom(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setBar"]
        fn set_bar(self: &Recorder, on: bool);
        // RecorderFloat says what's on it.
        #[qinvokable]
        #[cxx_name = "showBar"]
        fn show_bar(self: &Recorder, bar: &QString);
        #[qinvokable]
        #[cxx_name = "hideBar"]
        fn hide_bar(self: &Recorder);
        // Hides notifications while they'd be in the video.
        #[qinvokable]
        #[cxx_name = "setQuiet"]
        fn set_quiet(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setCountdown"]
        fn set_countdown(self: &Recorder, seconds: i32);
        // The shorter side and the frames a second; 0 is "Automatic".
        #[qinvokable]
        #[cxx_name = "setSide"]
        fn set_side(self: &Recorder, side: i32);
        #[qinvokable]
        #[cxx_name = "setRate"]
        fn set_rate(self: &Recorder, fps: i32);
        #[qinvokable]
        #[cxx_name = "setLevel"]
        fn set_level(self: &Recorder, level: &QString);
        #[qinvokable]
        #[cxx_name = "setFormat"]
        fn set_format(self: &Recorder, format: &QString);
        #[qinvokable]
        #[cxx_name = "forgetScreen"]
        fn forget_screen(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "playSaved"]
        fn play_saved(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "showSaved"]
        fn show_saved(self: &Recorder);
        // Opens it for cutting.
        #[qinvokable]
        #[cxx_name = "cutSaved"]
        fn cut_saved(self: &Recorder);
        #[qinvokable]
        fn seen(self: &Recorder);
    }
}

#[derive(Default)]
pub struct RecorderRust {
    asked: i32,
    called: i32,
    phase: QString,
    count: i32,
    locked: bool,
    seconds: i32,
    muted: bool,
    camera: QString,
    hears: bool,
    apart: bool,
    ground: QString,
    can_draw: bool,
    pen: QString,
    notes_open: bool,
    trouble: QString,
    bar_wanted: bool,
    bar_missing: bool,
    setup: QString,
    ended: QString,
    question: QString,
}

/// Whom the controls tell that they were clicked.
static CLICKED: Mutex<Option<CxxQtThread<qobject::Recorder>>> = Mutex::new(None);

fn clicked(act: &str) {
    let act = QString::from(act);
    if let Some(recorder) = &*CLICKED.lock().unwrap_or_else(PoisonError::into_inner) {
        // It may be gone while the app quits.
        let _ = recorder.queue(move |recorder| recorder.bar_clicked(act));
    }
}

impl cxx_qt::Initialize for qobject::Recorder {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().refresh();
        *CLICKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.qt_thread());
        super::subscribe(self.qt_thread(), Changes::RECORDER, Self::refresh);
    }
}

/// How large the video is, or what it will look like.
fn video_size(options: &Options, facts: &Facts, now: (u32, u32)) -> (u32, u32) {
    if now != (0, 0) {
        return now;
    }
    let part = options.part.filter(|_| options.what == What::Area).map(|part| part.area);
    let size = part.map(|area| (area.width, area.height)).or_else(|| facts.filmed(options));
    let size = size.or_else(|| facts.sizes.first().copied());
    size.unwrap_or((1920, 1080))
}

/// Where the bubble is in a video of this size, from 0 to 1 across it.
fn stage(bubble: &Bubble, (width, height): (u32, u32)) -> serde_json::Value {
    let place = bubble.place(width, height);
    let of = |length: u32, all: u32| f64::from(length) / f64::from(all.max(1));
    json!({
        "width": width,
        "height": height,
        "bubble": {
            "x": of(place.x, width),
            "y": of(place.y, height),
            "width": of(place.width, width),
            "height": of(place.height, height),
            "form": bubble.form.name(),
            "size": bubble.size.name(),
            "roundness": bubble.roundness(),
        },
    })
}

/// The choices, and what there is to choose from. `size` is the running
/// recording's.
fn setup(options: &Options, facts: &Facts, size: (u32, u32), trouble: Option<String>) -> String {
    // More than this PC was found to keep up with.
    let slow_size = |w: u32, h: u32| {
        facts
            .automatic
            .is_some_and(|a| u64::from(w) * u64::from(h) > u64::from(a.width) * u64::from(a.height))
    };
    let sizes: Vec<_> = facts
        .sizes
        .iter()
        .map(|(w, h)| json!({ "side": w.min(h), "width": w, "height": h, "slow": slow_size(*w, *h) }))
        .collect();
    let chosen = options.microphone_device.as_deref();
    let microphones: Vec<_> = facts
        .microphones
        .list
        .iter()
        .map(|m| json!({ "id": m.id, "name": m.name, "muted": m.muted, "chosen": Some(m.id.as_str()) == chosen }))
        .collect();
    let current = facts.microphones.current(chosen);
    let film = options.camera_device.as_deref();
    let film = facts.cameras.iter().position(|c| Some(c.id.as_str()) == film).unwrap_or(0);
    let cameras: Vec<_> = facts
        .cameras
        .iter()
        .enumerate()
        .map(|(i, camera)| {
            let (width, height) = camera.largest().unwrap_or_default();
            json!({ "id": camera.id, "name": camera.name, "width": width, "height": height, "chosen": i == film })
        })
        .collect();
    let can: Vec<_> = facts.can.iter().map(|what| what.name()).collect();
    let part = options.part.filter(|part| !part.again).map(|part| part.area);
    json!({
        "what": options.what.among(&facts.can).name(),
        "can": can,
        "part": part.map(|area| json!({ "width": area.width, "height": area.height })),
        "microphone": options.microphone,
        "microphones": microphones,
        "microphoneName": current.map(|m| &m.name),
        "microphoneOff": current.is_some_and(|m| m.muted),
        "defaultMicrophone": facts.microphones.current(None).map(|m| &m.name),
        "camera": options.camera,
        "cameras": cameras,
        "cameraTrouble": trouble,
        "mirrored": options.mirrored,
        "stage": stage(&options.bubble, video_size(options, facts, size)),
        "pcSound": options.pc_sound,
        "pointer": options.pointer,
        "lessNoise": options.less_noise,
        "notesSize": options.notes_size,
        "notesSpeed": options.notes_speed,
        "clicks": options.clicks,
        "autoZoom": options.auto_zoom,
        "canClick": facts.clicks.iter().map(|what| what.name()).collect::<Vec<_>>(),
        "quiet": options.quiet,
        "canZoom": facts.zooms,
        "canQuiet": facts.quiet,
        "countdown": options.countdown,
        "countdowns": COUNTDOWNS,
        "side": options.side.unwrap_or(0),
        "fps": options.fps.unwrap_or(0),
        "level": options.level.name(),
        "format": options.format.name(),
        // Nothing is said to be missing before it was looked for.
        "known": !facts.sizes.is_empty(),
        "available": !facts.can.is_empty(),
        "hasSound": facts.sound,
        "hasMicrophone": facts.microphones.any,
        "hasHevc": facts.hevc,
        "asks": facts.asks,
        "remembered": facts.remembered,
        "sizes": sizes,
        "automatic": facts.automatic.map(|s| json!({ "width": s.width, "height": s.height, "fps": s.fps })),
        "minuteBytes": facts.minute,
        "roomSecs": facts.room_secs,
    })
    .to_string()
}

fn ground(ground: Option<Ground>) -> String {
    let Some(Ground { area: Area { x, y, width, height }, pixels }) = ground else { return String::new() };
    json!({ "x": x, "y": y, "width": width, "height": height, "pixels": pixels }).to_string()
}

/// What the user draws on.
fn pen(drawing: Option<&Drawing>, color: u8) -> String {
    let Some(drawing) = drawing else { return String::new() };
    json!({ "color": color, "still": matches!(drawing, Drawing::Paper(_)) }).to_string()
}

/// What the user is asked on the picture.
fn question(question: &Question, what: What) -> String {
    let Question::Asked { number, still, offer } = question else { return String::new() };
    let place = |area: Area| json!({ "x": area.x, "y": area.y, "width": area.width, "height": area.height });
    let mut asked = json!({
        "number": number,
        "kind": what.name(),
        "width": still.width,
        "height": still.height,
        "least": LEAST,
    });
    match offer {
        Offer::Part(before) => {
            asked["kind"] = "part".into();
            asked["part"] = before.map(place).into();
        }
        Offer::OneOf(spots) => {
            let named = |spot: &Spot| {
                let mut named = place(spot.area);
                named["name"] = spot.name.as_str().into();
                named
            };
            asked["spots"] = spots.iter().map(named).collect();
        }
    }
    asked.to_string()
}

fn ended(ended: &Ended) -> String {
    match ended {
        Ended::Nothing => String::new(),
        Ended::Failed(text) => json!({ "failed": text }).to_string(),
        Ended::Saved { path, duration, bytes, why, zooming } => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let seconds = duration.as_secs();
            json!({ "name": name, "seconds": seconds, "bytes": bytes, "why": why, "zooming": zooming })
                .to_string()
        }
    }
}

fn whole(n: u64) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

impl qobject::Recorder {
    fn refresh(mut self: Pin<&mut Self>) {
        let state = recorder::state();
        let view = &state.view;
        let (phase, count, locked) = match view.phase {
            Phase::Idle => ("idle", 0, false),
            Phase::Arming if matches!(state.question, Question::None) => ("arming", 0, false),
            Phase::Arming => ("choosing", 0, false),
            Phase::Countdown(left) => ("countdown", left, false),
            Phase::Recording => ("recording", 0, false),
            Phase::Paused { locked } => ("paused", 0, locked),
            Phase::Saving => ("saving", 0, false),
        };
        let options = recorder::options();
        self.as_mut().set_setup(QString::from(&setup(
            &options,
            &state.facts,
            view.size,
            recorder::camera_trouble(),
        )));
        let question = question(&state.question, options.what.among(&state.facts.can));
        if question.is_empty() && !self.question.is_empty() {
            ffi::video_clear(STILL);
        }
        self.as_mut().set_question(QString::from(&question));
        self.as_mut().set_ended(QString::from(&ended(&state.ended)));
        self.as_mut().set_count(i32::from(count));
        self.as_mut().set_locked(locked);
        self.as_mut().set_seconds(whole(view.recorded_secs));
        self.as_mut().set_muted(view.muted);
        self.as_mut().set_camera(QString::from(view.camera.map_or("", Shown::name)));
        self.as_mut().set_hears(view.hears);
        self.as_mut().set_apart(view.apart);
        self.as_mut().set_ground(QString::from(&ground(view.ground)));
        self.as_mut().set_can_draw(view.can_draw);
        if view.drawing.is_none() && !self.pen.is_empty() {
            ffi::video_clear(BEHIND);
        }
        self.as_mut().set_pen(QString::from(&pen(view.drawing.as_ref(), options.pen)));
        self.as_mut().set_trouble(QString::from(&recorder::trouble().unwrap_or_default()));
        self.as_mut().set_bar_wanted(options.bar);
        self.as_mut().set_bar_missing(recorder::floating::is_missing());
        self.as_mut().set_phase(QString::from(phase));
        self.as_mut().set_asked(state.asked);
        self.as_mut().set_called(state.called);
    }

    pub fn open(&self) {
        recorder::open();
    }

    pub fn look_at(&self, width: i32, height: i32) {
        if let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) {
            recorder::look_at(width, height);
        }
    }

    pub fn start(&self) {
        recorder::start();
    }

    pub fn pause(&self) {
        recorder::pause();
    }

    pub fn resume(&self) {
        recorder::resume();
    }

    pub fn stop(&self) {
        recorder::stop();
    }

    pub fn cancel(&self) {
        recorder::cancel();
    }

    pub fn restart(&self) {
        recorder::restart();
    }

    pub fn mute(&self, on: bool) {
        recorder::mute(on);
    }

    pub fn set_what(&self, what: &QString) {
        if let Some(what) = What::from_name(&String::from(what)) {
            recorder::change_options(|o| o.what = what);
        }
    }

    pub fn show_picture(&self) {
        if let Question::Asked { still, .. } = recorder::state().question {
            ffi::video_frame(STILL, still.width, still.height, &still.bgrx());
        }
    }

    pub fn draw(&self, on: bool) {
        recorder::draw(on);
    }

    pub fn clear(&self) {
        recorder::clear();
    }

    pub fn choose_pen(&self, color: i32) {
        if let Some(color) = u8::try_from(color).ok().filter(|color| *color < recorder::COLORS) {
            recorder::change_options(|o| o.pen = color);
        }
    }

    pub fn show_behind(&self) {
        if let Some(Drawing::Paper(Some(behind))) = recorder::state().view.drawing {
            let (width, height) = (behind.width, behind.height);
            ffi::video_frame_nv12(BEHIND, width, height, width, height, &behind.nv12, false, false);
        }
    }

    pub fn notes(&self) -> QString {
        QString::from(&recorder::notes::text())
    }

    pub fn keep_notes(&self, text: &QString) -> bool {
        recorder::notes::keep(&String::from(text))
    }

    pub fn set_notes_look(&self, size: i32, speed: i32) {
        let small = |n: i32| u8::try_from(n.clamp(0, 255)).unwrap_or(0);
        recorder::change_options(|o| {
            o.notes_size = small(size);
            o.notes_speed = small(speed);
        });
    }

    pub fn choose_part(&self, x: i32, y: i32, width: i32, height: i32) {
        let [x, y, width, height] = [x, y, width, height].map(|n| u32::try_from(n).unwrap_or(0));
        recorder::choose(Answer::Part(Area { x, y, width, height }));
    }

    pub fn choose_spot(&self, index: i32) {
        if let Ok(index) = usize::try_from(index) {
            recorder::choose(Answer::One(index));
        }
    }

    pub fn forget_part(&self) {
        recorder::forget_part();
    }

    pub fn set_microphone(&self, on: bool) {
        recorder::change_options(|o| o.microphone = on);
    }

    pub fn choose_microphone(&self, id: &QString) {
        recorder::choose_microphone(Some(String::from(id)).filter(|id| !id.is_empty()));
    }

    pub fn show_level(&self, on: bool) {
        recorder::show_level(on);
    }

    pub fn loudness(&self) -> f32 {
        recorder::level()
    }

    pub fn use_camera(&self, on: bool) {
        recorder::change_options(|o| o.camera = on);
    }

    pub fn choose_camera(&self, id: &QString) {
        recorder::choose_camera(Some(String::from(id)).filter(|id| !id.is_empty()));
    }

    pub fn show_preview(&self, on: bool) {
        let show = |still: Option<&Still>| match still {
            Some(still) => ffi::video_frame(CAMERA, still.width, still.height, &still.bgrx()),
            None => ffi::video_clear(CAMERA),
        };
        recorder::show_preview(on.then_some(show));
    }

    pub fn set_mirrored(&self, on: bool) {
        recorder::change_options(|o| o.mirrored = on);
    }

    pub fn set_bubble_form(&self, form: &QString) {
        if let Some(form) = Form::from_name(&String::from(form)) {
            recorder::change_bubble(|bubble| Bubble { form, ..bubble });
        }
    }

    pub fn set_bubble_size(&self, size: &QString) {
        if let Some(size) = Size::from_name(&String::from(size)) {
            recorder::change_bubble(|bubble| Bubble { size, ..bubble });
        }
    }

    pub fn move_bubble(&self, x: f32, y: f32) {
        let state = recorder::state();
        let (width, height) = video_size(&recorder::options(), &state.facts, state.view.size);
        recorder::change_bubble(|bubble| bubble.moved_to(x, y, width, height));
    }

    pub fn show_camera(&self, shown: &QString) {
        if let Some(shown) = Shown::from_name(&String::from(shown)) {
            recorder::show_camera(shown);
        }
    }

    pub fn next_camera(&self) {
        recorder::next_camera();
    }

    pub fn set_pc_sound(&self, on: bool) {
        recorder::change_options(|o| o.pc_sound = on);
    }

    pub fn set_pointer(&self, on: bool) {
        recorder::change_options(|o| o.pointer = on);
    }

    pub fn set_less_noise(&self, on: bool) {
        recorder::change_options(|o| o.less_noise = on);
    }

    pub fn set_clicks(&self, on: bool) {
        recorder::change_options(|o| o.clicks = on);
    }

    pub fn set_auto_zoom(&self, on: bool) {
        recorder::change_options(|o| o.auto_zoom = on);
    }

    pub fn set_bar(&self, on: bool) {
        recorder::change_options(|o| o.bar = on);
    }

    pub fn show_bar(&self, bar: &QString) {
        recorder::floating::show(&String::from(bar), BRUSH, clicked);
    }

    pub fn hide_bar(&self) {
        recorder::floating::hide();
    }

    pub fn set_quiet(&self, on: bool) {
        recorder::change_options(|o| o.quiet = on);
    }

    pub fn set_countdown(&self, seconds: i32) {
        if let Some(seconds) = COUNTDOWNS.into_iter().find(|s| i32::from(*s) == seconds) {
            recorder::change_options(|o| o.countdown = seconds);
        }
    }

    pub fn set_side(&self, side: i32) {
        recorder::change_options(|o| o.side = u32::try_from(side).ok().filter(|side| *side > 0));
    }

    pub fn set_rate(&self, fps: i32) {
        recorder::change_options(|o| o.fps = u32::try_from(fps).ok().filter(|fps| *fps > 0));
    }

    pub fn set_level(&self, level: &QString) {
        if let Some(level) = Level::from_name(&String::from(level)) {
            recorder::change_options(|o| o.level = level);
        }
    }

    pub fn set_format(&self, format: &QString) {
        if let Some(format) = Format::from_name(&String::from(format)) {
            recorder::change_options(|o| o.format = format);
        }
    }

    pub fn forget_screen(&self) {
        recorder::forget_screen();
    }

    pub fn play_saved(&self) {
        if let Ended::Saved { path, .. } = recorder::state().ended {
            crate::transfers::open(&path);
        }
    }

    pub fn show_saved(&self) {
        if let Ended::Saved { path, .. } = recorder::state().ended {
            crate::transfers::show_in_folder(&path);
        }
    }

    pub fn cut_saved(&self) {
        if let Ended::Saved { path, .. } = recorder::state().ended {
            recorder::editor::ask(Some(path));
        }
    }

    pub fn seen(&self) {
        recorder::seen();
    }
}
