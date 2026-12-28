// SPDX-License-Identifier: GPL-3.0-or-later
//! `Takes`: QML singleton for the window with this PC's screen recordings:
//! the list of them, and the one that's open for cutting and zooming.

use std::{path::PathBuf, pin::Pin};

use cxx_qt::Threading;
use cxx_qt_lib::QString;
use serde_json::json;

use crate::{
    i18n::tr,
    recorder::{
        editor::{self, Block, Change, Shown},
        library::{self, BadName, Library},
        zoom::View,
    },
    state::Changes,
    sys::h264::Picture,
};

use super::native::ffi;

/// The view of the recording that's open.
const VIEW: &str = "recorder-take";
/// The view of the small pictures under it.
const STRIP: &str = "recorder-strip";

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
        // Counted up each time the window is asked for.
        #[qproperty(i32, asked)]
        // The recording it was asked for with; empty for all of them.
        #[qproperty(QString, wanted)]
        // The recordings, as JSON: `path`, `name`, `changed` (milliseconds
        // since 1970), `seconds`, `bytes`, `width`, `height`, `sound`, and
        // `cover`, the address of a picture out of it.
        #[qproperty(QString, list)]
        // The folder has been looked at.
        #[qproperty(bool, known)]
        // The recording that's open, as JSON; empty without one.
        #[qproperty(QString, current)]
        #[qproperty(bool, opening)]
        #[qproperty(bool, playing)]
        // How much of a new video is made, from 0 to 1; -1 when none is.
        #[qproperty(f32, making)]
        // What went wrong, or what to know.
        #[qproperty(QString, said)]
        type Takes = super::TakesRust;
    }

    impl cxx_qt::Threading for Takes {}
    impl cxx_qt::Initialize for Takes {}

    unsafe extern "RustQt" {
        // Brings the window up.
        #[qinvokable]
        fn ask(self: &Takes);
        // Looks at the folder again.
        #[qinvokable]
        fn look(self: &Takes);
        // Its pictures go to the "recorder-take" view, and small ones side by
        // side to "recorder-strip", which is `wide` times as wide as it's high.
        #[qinvokable]
        #[cxx_name = "openTake"]
        fn open_take(self: &Takes, path: &QString, wide: f64);
        #[qinvokable]
        #[cxx_name = "closeTake"]
        fn close_take(self: &Takes);
        #[qinvokable]
        fn play(self: &Takes, on: bool);
        // Times are in seconds.
        #[qinvokable]
        fn go(self: &Takes, at: f64);
        #[qinvokable]
        #[cxx_name = "goBy"]
        fn go_by(self: &Takes, pictures: i32);
        // Where it is now.
        #[qinvokable]
        fn at(self: &Takes) -> f64;
        #[qinvokable]
        fn cut(self: &Takes, from: f64, to: f64);
        // Puts the part that's cut out there back.
        #[qinvokable]
        #[cxx_name = "putBack"]
        fn put_back(self: &Takes, at: f64);
        // Cuts out everything before, or after.
        #[qinvokable]
        #[cxx_name = "beginAt"]
        fn begin_at(self: &Takes, at: f64);
        #[qinvokable]
        #[cxx_name = "endAt"]
        fn end_at(self: &Takes, at: f64);
        // Zooms come by themselves where it was clicked, or there are none.
        #[qinvokable]
        #[cxx_name = "autoZoom"]
        fn auto_zoom(self: &Takes, on: bool);
        // Zooms in from here to there; for a while when that's the same.
        #[qinvokable]
        fn zoom(self: &Takes, from: f64, to: f64);
        // `n` is a zoom's place in `current.zooms`.
        #[qinvokable]
        fn unzoom(self: &Takes, n: i32);
        // Moves it, or one of its ends, as far as there's room.
        #[qinvokable]
        #[cxx_name = "putZoom"]
        fn put_zoom(self: &Takes, n: i32, from: f64, to: f64);
        #[qinvokable]
        fn deepen(self: &Takes, n: i32, depth: f64);
        // Moves what it shows, by shares of what's seen now. All of it until
        // `letGo` is one step.
        #[qinvokable]
        fn pan(self: &Takes, n: i32, x: f64, y: f64);
        #[qinvokable]
        #[cxx_name = "letGo"]
        fn let_go(self: &Takes);
        // It shows where the pointer is again.
        #[qinvokable]
        fn follow(self: &Takes, n: i32);
        #[qinvokable]
        fn undo(self: &Takes);
        #[qinvokable]
        fn redo(self: &Takes);
        // Saves it as it's shown: as another file, or in its place.
        #[qinvokable]
        fn save(self: &Takes, beside: bool);
        #[qinvokable]
        #[cxx_name = "stopMaking"]
        fn stop_making(self: &Takes);
        // `paths` are JSON lists.
        #[qinvokable]
        fn join(self: &Takes, paths: &QString);
        // Why it can't have this name; empty when it has it now.
        #[qinvokable]
        fn rename(self: &Takes, path: &QString, name: &QString) -> QString;
        // Moves them to the trash. False if one wouldn't go.
        #[qinvokable]
        fn discard(self: &Takes, paths: &QString) -> bool;
        // Puts the files on the clipboard.
        #[qinvokable]
        fn copy(self: &Takes, paths: &QString) -> bool;
        #[qinvokable]
        #[cxx_name = "showInFolder"]
        fn show_in_folder(self: &Takes, path: &QString);
        // In the desktop's own player.
        #[qinvokable]
        #[cxx_name = "playOutside"]
        fn play_outside(self: &Takes, path: &QString);
    }
}

pub struct TakesRust {
    asked: i32,
    wanted: QString,
    list: QString,
    known: bool,
    current: QString,
    opening: bool,
    playing: bool,
    making: f32,
    said: QString,
}

impl Default for TakesRust {
    fn default() -> Self {
        Self {
            asked: 0,
            wanted: QString::default(),
            list: QString::from("[]"),
            known: false,
            current: QString::default(),
            opening: false,
            playing: false,
            making: -1.0,
            said: QString::default(),
        }
    }
}

impl cxx_qt::Initialize for qobject::Takes {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().refresh();
        super::subscribe(self.qt_thread(), Changes::RECORDER, Self::refresh);
    }
}

fn name_of(path: &std::path::Path) -> String {
    path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn list(library: &Library) -> String {
    let entries = library.entries.iter().map(|entry| {
        json!({
            "path": entry.path.to_string_lossy(),
            "name": name_of(&entry.path),
            "changed": entry.changed,
            "seconds": entry.millis as f64 / 1000.0,
            "bytes": entry.bytes,
            "width": entry.width,
            "height": entry.height,
            "sound": entry.sound,
            "cover": entry.cover.as_deref().map(crate::icons::file_url),
        })
    });
    serde_json::Value::from_iter(entries).to_string()
}

fn current(shown: &Shown) -> String {
    let Some(path) = &shown.path else { return String::new() };
    let gone: Vec<_> = shown.gone.iter().map(|gone| json!({ "from": gone.start, "to": gone.end })).collect();
    let zoom = |zoom: &Block| json!({ "from": zoom.from, "to": zoom.to, "depth": zoom.depth, "follows": zoom.follows });
    json!({
        "path": path.to_string_lossy(),
        "name": name_of(path),
        "width": shown.size.0,
        "height": shown.size.1,
        "seconds": shown.length,
        "kept": shown.kept,
        "gone": gone,
        "zooms": shown.zooms.iter().map(zoom).collect::<Vec<_>>(),
        "auto": shown.auto,
        "pointer": shown.pointer,
        "changed": shown.changed,
        "sound": shown.sound,
        "canUndo": shown.can_undo,
        "canRedo": shown.can_redo,
    })
    .to_string()
}

fn show(picture: Option<&Picture>, view: View) {
    let half = view.side / 2.0;
    ffi::video_look(VIEW, view.middle.x - half, view.middle.y - half, view.side);
    let Some(picture) = picture else { return };
    ffi::video_frame_nv12(
        VIEW,
        picture.width,
        picture.height,
        picture.stride as u32,
        picture.plane_rows as u32,
        &picture.nv12,
        picture.colors.bt601,
        picture.colors.full_range,
    );
}

fn paths(json: &QString) -> Vec<PathBuf> {
    serde_json::from_str(&String::from(json)).unwrap_or_default()
}

impl qobject::Takes {
    fn refresh(mut self: Pin<&mut Self>) {
        let library = library::library();
        self.as_mut().set_list(QString::from(&list(&library)));
        self.as_mut().set_known(library.known);
        let shown = editor::shown();
        // What it's asked for with has to be known first.
        let wanted = shown.wanted.as_ref().map(|path| path.to_string_lossy().into_owned());
        self.as_mut().set_wanted(QString::from(wanted.as_deref().unwrap_or_default()));
        self.as_mut().set_asked(shown.asked);
        self.as_mut().set_opening(shown.opening);
        self.as_mut().set_playing(shown.playing);
        self.as_mut().set_making(shown.making.unwrap_or(-1.0));
        self.as_mut().set_said(QString::from(shown.said.as_deref().unwrap_or_default()));
        self.as_mut().set_current(QString::from(&current(&shown)));
    }

    pub fn ask(&self) {
        editor::ask(None);
    }

    pub fn look(&self) {
        library::look();
    }

    pub fn open_take(&self, path: &QString, wide: f64) {
        ffi::video_clear(VIEW);
        ffi::video_clear(STRIP);
        let strip: editor::ShowStrip =
            |strip| ffi::video_frame(STRIP, strip.width, strip.height, &strip.bgrx);
        editor::open(PathBuf::from(String::from(path)), wide, show, strip);
    }

    pub fn close_take(&self) {
        editor::close();
        ffi::video_clear(VIEW);
        ffi::video_clear(STRIP);
    }

    pub fn play(&self, on: bool) {
        editor::play(on);
    }

    pub fn go(&self, at: f64) {
        editor::go(at);
    }

    pub fn go_by(&self, pictures: i32) {
        editor::go_by(pictures);
    }

    pub fn at(&self) -> f64 {
        editor::at()
    }

    pub fn cut(&self, from: f64, to: f64) {
        editor::change(Change::Cut(from, to));
    }

    pub fn put_back(&self, at: f64) {
        editor::change(Change::PutBack(at));
    }

    pub fn begin_at(&self, at: f64) {
        editor::change(Change::BeginAt(at));
    }

    pub fn end_at(&self, at: f64) {
        editor::change(Change::EndAt(at));
    }

    pub fn auto_zoom(&self, on: bool) {
        editor::change(Change::Auto(on));
    }

    pub fn zoom(&self, from: f64, to: f64) {
        editor::change(Change::Zoom(from, to));
    }

    pub fn unzoom(&self, n: i32) {
        Self::zoomed(n, Change::Unzoom);
    }

    pub fn put_zoom(&self, n: i32, from: f64, to: f64) {
        Self::zoomed(n, |n| Change::PutZoom(n, from, to));
    }

    pub fn deepen(&self, n: i32, depth: f64) {
        Self::zoomed(n, |n| Change::Deepen(n, depth as f32));
    }

    pub fn pan(&self, n: i32, x: f64, y: f64) {
        Self::zoomed(n, |n| Change::Pan(n, x as f32, y as f32));
    }

    pub fn let_go(&self) {
        editor::change(Change::LetGo);
    }

    pub fn follow(&self, n: i32) {
        Self::zoomed(n, Change::Follow);
    }

    fn zoomed(n: i32, change: impl FnOnce(usize) -> Change) {
        if let Ok(n) = usize::try_from(n) {
            editor::change(change(n));
        }
    }

    pub fn undo(&self) {
        editor::change(Change::Undo);
    }

    pub fn redo(&self) {
        editor::change(Change::Redo);
    }

    pub fn save(&self, beside: bool) {
        editor::save_cut(beside);
    }

    pub fn stop_making(&self) {
        editor::stop_making();
    }

    pub fn join(&self, list: &QString) {
        editor::join(paths(list));
    }

    pub fn rename(&self, path: &QString, name: &QString) -> QString {
        let path = PathBuf::from(String::from(path));
        match library::rename(&path, &String::from(name)) {
            Ok(to) => {
                editor::renamed(&path, &to);
                QString::default()
            }
            Err(BadName::Taken) => {
                QString::from(&tr!("ScreenRecordings", "There's a file with this name already."))
            }
            Err(BadName::Impossible) => {
                QString::from(&tr!("ScreenRecordings", "A file can't have this name."))
            }
            Err(BadName::Failed) => QString::from(&tr!("ScreenRecordings", "It couldn't be renamed.")),
        }
    }

    pub fn discard(&self, list: &QString) -> bool {
        editor::hush();
        library::discard(&paths(list))
    }

    pub fn copy(&self, list: &QString) -> bool {
        crate::sys::clipboard::write_files(&paths(list))
    }

    pub fn show_in_folder(&self, path: &QString) {
        crate::transfers::show_in_folder(&PathBuf::from(String::from(path)));
    }

    pub fn play_outside(&self, path: &QString) {
        crate::transfers::open(&PathBuf::from(String::from(path)));
    }
}
