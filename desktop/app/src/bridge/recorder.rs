// SPDX-License-Identifier: GPL-3.0-or-later
//! `Recorder`: QML singleton for the screen recorder's window. The choices for
//! the next recording, what a running one is doing, and how the last one ended.

use std::pin::Pin;

use cxx_qt::Threading;
use cxx_qt_lib::QString;
use serde_json::json;

use crate::{
    recorder::{self, COUNTDOWNS, Ended, Facts, Level, Options, Phase},
    state::Changes,
};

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
        // "idle", "arming", "countdown", "recording", "paused" or "saving".
        #[qproperty(QString, phase)]
        #[qproperty(i32, count)]
        #[qproperty(bool, locked)]
        #[qproperty(i32, seconds)]
        #[qproperty(bool, muted)]
        #[qproperty(QString, setup)]
        #[qproperty(QString, ended)]
        type Recorder = super::RecorderRust;
    }

    impl cxx_qt::Threading for Recorder {}
    impl cxx_qt::Initialize for Recorder {}

    unsafe extern "RustQt" {
        #[qinvokable]
        fn open(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "lookAt"]
        fn look_at(self: &Recorder, width: i32, height: i32);
        #[qinvokable]
        fn start(self: &Recorder);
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
        #[qinvokable]
        #[cxx_name = "setMicrophone"]
        fn set_microphone(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setPcSound"]
        fn set_pc_sound(self: &Recorder, on: bool);
        #[qinvokable]
        #[cxx_name = "setPointer"]
        fn set_pointer(self: &Recorder, on: bool);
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
        #[cxx_name = "forgetScreen"]
        fn forget_screen(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "playSaved"]
        fn play_saved(self: &Recorder);
        #[qinvokable]
        #[cxx_name = "showSaved"]
        fn show_saved(self: &Recorder);
        #[qinvokable]
        fn seen(self: &Recorder);
    }
}

#[derive(Default)]
pub struct RecorderRust {
    asked: i32,
    phase: QString,
    count: i32,
    locked: bool,
    seconds: i32,
    muted: bool,
    setup: QString,
    ended: QString,
}

impl cxx_qt::Initialize for qobject::Recorder {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().refresh();
        super::subscribe(self.qt_thread(), Changes::RECORDER, Self::refresh);
    }
}

/// The choices, and what there is to choose from.
fn setup(options: &Options, facts: &Facts) -> String {
    let sizes: Vec<_> =
        facts.sizes.iter().map(|(w, h)| json!({ "side": w.min(h), "width": w, "height": h })).collect();
    json!({
        "microphone": options.microphone,
        "pcSound": options.pc_sound,
        "pointer": options.pointer,
        "countdown": options.countdown,
        "countdowns": COUNTDOWNS,
        "side": options.side.unwrap_or(0),
        "fps": options.fps.unwrap_or(0),
        "level": options.level.name(),
        // Nothing is said to be missing before it was looked for.
        "known": !facts.sizes.is_empty(),
        "available": facts.available,
        "hasSound": facts.sound,
        "hasMicrophone": facts.microphone,
        "asks": facts.asks,
        "remembered": facts.remembered,
        "sizes": sizes,
        "automatic": facts.automatic.map(|s| json!({ "width": s.width, "height": s.height, "fps": s.fps })),
        "minuteBytes": facts.minute,
        "roomSecs": facts.room_secs,
    })
    .to_string()
}

fn ended(ended: &Ended) -> String {
    match ended {
        Ended::Nothing => String::new(),
        Ended::Failed(text) => json!({ "failed": text }).to_string(),
        Ended::Saved { path, duration, bytes, why } => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            json!({ "name": name, "seconds": duration.as_secs(), "bytes": bytes, "why": why }).to_string()
        }
    }
}

fn whole(n: u64) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

impl qobject::Recorder {
    fn refresh(mut self: Pin<&mut Self>) {
        let state = recorder::state();
        let (phase, count, locked) = match state.phase {
            Phase::Idle => ("idle", 0, false),
            Phase::Arming => ("arming", 0, false),
            Phase::Countdown(left) => ("countdown", left, false),
            Phase::Recording => ("recording", 0, false),
            Phase::Paused { locked } => ("paused", 0, locked),
            Phase::Saving => ("saving", 0, false),
        };
        self.as_mut().set_setup(QString::from(&setup(&recorder::options(), &state.facts)));
        self.as_mut().set_ended(QString::from(&ended(&state.ended)));
        self.as_mut().set_count(i32::from(count));
        self.as_mut().set_locked(locked);
        self.as_mut().set_seconds(whole(state.recorded_secs));
        self.as_mut().set_muted(state.muted);
        self.as_mut().set_phase(QString::from(phase));
        self.as_mut().set_asked(state.asked);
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

    pub fn set_microphone(&self, on: bool) {
        recorder::change_options(|o| o.microphone = on);
    }

    pub fn set_pc_sound(&self, on: bool) {
        recorder::change_options(|o| o.pc_sound = on);
    }

    pub fn set_pointer(&self, on: bool) {
        recorder::change_options(|o| o.pointer = on);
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

    pub fn seen(&self) {
        recorder::seen();
    }
}
