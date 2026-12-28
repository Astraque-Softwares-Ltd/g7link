// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a recording gets its pictures from: the desktop portal's screencast on
//! Wayland, or the X11 screen. Whichever works here is found when it's opened.

use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Sender, channel},
    },
    thread::JoinHandle,
    time::Duration,
};

use g7link_core::PcCaptureError;

use crate::{
    pc_mirror::{
        self,
        portal::{self, Negotiated, PortalAsk, PortalNames},
    },
    sys::{
        camera::Trouble,
        launcher_clicks,
        picture::{Area, Still},
        pipewire::{self, PictureStream},
        shell_clicks,
        x11_screen::{self, X11Screen},
    },
};

use super::{
    camera::{self, On},
    choose::{self, Answer, Choose, Offer},
    floating,
    hand::{Clicking, Feed},
    pen::{self, Ground, Pen},
};

mod filmed;
mod live;
mod piped;
mod x11;

/// The largest side a screen may have.
const MAX_SIDE: u32 = 16_384;
/// The most pictures a second that are ever recorded.
const MOST_FPS: u32 = 60;

/// A picture as the encoders take it: NV12, BT.709, limited range.
#[derive(Debug, Default)]
pub(crate) struct Frame {
    pub(crate) nv12: Vec<u8>,
    /// When it was on the screen, on the monotonic clock in microseconds.
    pub(crate) at_us: u64,
    /// How long reading it kept this app busy.
    pub(crate) took_us: u64,
}

#[derive(Debug, Default)]
struct Waiting {
    newest: Option<Frame>,
    spare: Vec<Vec<u8>>,
    ended: bool,
    /// Whoever waits has something else to do.
    nudged: bool,
}

/// Hands pictures from the thread that captures to the one that encodes. The
/// newest wins, and the buffers go round: none is made or copied per picture.
#[derive(Debug, Default)]
pub(crate) struct Slot {
    waiting: Mutex<Waiting>,
    arrived: Condvar,
    /// Who wants a copy of the picture that's recorded now.
    wanted: Mutex<Option<Sender<Vec<u8>>>>,
    /// The pictures a second that are used now; 0 is all of them.
    fps: AtomicU32,
    /// What the mouse does, if that isn't in the pictures.
    pub(super) mouse: Feed,
}

#[derive(Debug)]
pub(crate) enum Taken {
    New(Frame),
    Nothing,
    /// The source ended, and nothing more comes.
    Ended,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Gives a new picture, and gets a buffer for the next.
    pub(crate) fn put(&self, frame: Frame) -> Vec<u8> {
        let mut waiting = self.lock();
        let next = match waiting.newest.replace(frame) {
            Some(late) => late.nv12,
            None => waiting.spare.pop().unwrap_or_default(),
        };
        drop(waiting);
        self.arrived.notify_all();
        next
    }

    pub(crate) fn end(&self) {
        self.lock().ended = true;
        self.arrived.notify_all();
    }

    /// Wakes whoever waits for a picture: there's another one elsewhere.
    pub(crate) fn nudge(&self) {
        self.lock().nudged = true;
        self.arrived.notify_all();
    }

    /// The picture that's recorded now, if it comes in time.
    pub(crate) fn copy(&self, wait: Duration) -> Option<Vec<u8>> {
        let (give, given) = channel();
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(give);
        self.nudge();
        given.recv_timeout(wait).ok()
    }

    /// Gives a copy of this picture to whoever wants one.
    pub(crate) fn lend(&self, nv12: &[u8]) {
        if let Some(wanted) = self.wanted.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = wanted.send(nv12.to_vec());
        }
    }

    /// Waits up to `wait` for a picture, or a nudge.
    pub(crate) fn take(&self, wait: Duration) -> Taken {
        let waiting = self.lock();
        let (mut waiting, _) = self
            .arrived
            .wait_timeout_while(waiting, wait, |w| w.newest.is_none() && !w.ended && !w.nudged)
            .unwrap_or_else(|e| e.into_inner());
        waiting.nudged = false;
        match waiting.newest.take() {
            Some(frame) => Taken::New(frame),
            None if waiting.ended => Taken::Ended,
            None => Taken::Nothing,
        }
    }

    /// How many pictures a second are used from now on.
    pub(crate) fn set_fps(&self, fps: u32) {
        self.fps.store(fps, Ordering::Relaxed);
    }

    pub(crate) fn fps(&self) -> Option<u32> {
        Some(self.fps.load(Ordering::Relaxed)).filter(|fps| *fps > 0)
    }

    pub(crate) fn give_back(&self, buffer: Vec<u8>) {
        let mut waiting = self.lock();
        if waiting.spare.len() < 3 {
            waiting.spare.push(buffer);
        }
    }
}

/// A screen being captured. Dropping it stops the capture.
pub(crate) trait Source: Send {
    fn slot(&self) -> Arc<Slot>;
    /// Whether the desktop still lets it be seen. Asks the desktop, so not
    /// more than about once a second.
    fn allowed(&self) -> bool;
}

/// A thread that puts pictures into a slot. Dropping it stops the thread.
struct Reader {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    slot: Arc<Slot>,
}

impl Reader {
    /// `read` works until it's told to stop, or there's nothing more to read.
    fn start(read: impl FnOnce(&AtomicBool, &Slot) + Send + 'static) -> Result<Self, String> {
        let (stop, slot) = (Arc::new(AtomicBool::new(false)), Arc::new(Slot::default()));
        let work = {
            let (stop, slot) = (Arc::clone(&stop), Arc::clone(&slot));
            move || {
                read(&stop, &slot);
                slot.end();
            }
        };
        let thread = std::thread::Builder::new()
            .name("recorder-screen".into())
            .spawn(work)
            .map_err(|e| e.to_string())?;
        Ok(Self { stop, thread: Some(thread), slot })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a recording shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum What {
    #[default]
    Screen,
    Window,
    /// A part of a screen.
    Area,
    /// Nothing but the camera.
    Camera,
}

impl What {
    const ALL: [What; 4] = [What::Screen, What::Window, What::Area, What::Camera];

    pub(crate) fn name(self) -> &'static str {
        match self {
            What::Screen => "screen",
            What::Window => "window",
            What::Area => "area",
            What::Camera => "camera",
        }
    }

    /// This one, or else the first that can be recorded.
    pub(crate) fn among(self, can: &[What]) -> What {
        if can.contains(&self) { self } else { can.first().copied().unwrap_or_default() }
    }

    pub(crate) fn from_name(name: &str) -> Option<What> {
        Self::ALL.into_iter().find(|what| what.name() == name)
    }
}

/// The part of a screen the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Part {
    /// How large the screen was.
    pub(crate) screen: (u32, u32),
    pub(crate) area: Area,
    /// The user wants to choose again, beginning with this one.
    #[serde(default)]
    pub(crate) again: bool,
}

/// What to open.
pub(crate) struct Ask<'a> {
    pub(crate) what: What,
    pub(crate) pointer: bool,
    /// Shows where it's clicked, where the picture is this app's to draw on.
    pub(crate) clicks: bool,
    /// Where the desktop's answer is kept for the next time.
    pub(crate) remember: PathBuf,
    /// What was chosen the last time.
    pub(crate) part: Option<Part>,
    pub(crate) monitor: Option<Area>,
    pub(crate) choose: &'a dyn Choose,
}

/// What the user chose just now, to remember.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Chosen {
    Part(Part),
    Monitor(Area),
}

/// Something on the screen that may be captured, before it's captured.
pub(crate) enum Screen {
    /// Read in this process, with its first picture.
    Live {
        session: Negotiated,
        stream: PictureStream,
        first: Still,
        part: Option<Area>,
        clicking: Clicking,
    },
    Piped(Negotiated),
    X11(X11Screen, (u32, u32), Clicking),
    Camera(Arc<On>, (u32, u32)),
}

/// On Wayland the X11 screen is there as well, but without the windows that
/// are Wayland's own.
pub(super) fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var_os("XDG_SESSION_TYPE").is_some_and(|kind| kind == "wayland")
}

/// What can be recorded on this desktop.
pub(crate) fn can_record() -> Vec<What> {
    let mut can = can_capture();
    if !camera::cameras().is_empty() {
        can.push(What::Camera);
    }
    can
}

/// In which recordings a click can be shown.
pub(crate) fn can_show_clicks() -> Vec<What> {
    let kinds = [What::Screen, What::Area, What::Window];
    match is_wayland() {
        false if x11_screen::available() => kinds.to_vec(),
        // The rings are on the screen there, not in a window.
        true if shell_clicks::possible() => kinds[..2].to_vec(),
        // Drawn here, where the pointer is told apart from the picture.
        true if live_pointer() && launcher_clicks::possible() => kinds.to_vec(),
        _ => Vec::new(),
    }
}

/// Whether a recording notes where the pointer goes. Clicks nobody tells of
/// are guessed from that.
pub(crate) fn can_zoom() -> bool {
    if is_wayland() { live_pointer() } else { x11_screen::available() }
}

/// The desktop says it can tell where the pointer is, and then doesn't. Trying
/// again would have the user choose a window twice each time.
static NO_LIVE_POINTER: AtomicBool = AtomicBool::new(false);

/// Whether the desktop can say where the pointer is, beside the picture.
fn live_pointer() -> bool {
    pipewire::available() && portal::cursor_modes() & 4 != 0 && !NO_LIVE_POINTER.load(Ordering::Relaxed)
}

fn can_capture() -> Vec<What> {
    let kinds = [What::Screen, What::Window, What::Area];
    if !is_wayland() {
        return if x11_screen::available() { kinds.to_vec() } else { Vec::new() };
    }
    let types = portal::source_types();
    let live = pipewire::available();
    let can = |what: &What| match what {
        What::Screen => types & 1 != 0 && (live || pc_mirror::uses_screencast()),
        // Without the library a window's place in its picture isn't known,
        // and there's no picture to choose an area on.
        What::Window => types & 2 != 0 && live,
        What::Area => types & 1 != 0 && live,
        What::Camera => false,
    };
    kinds.into_iter().filter(can).collect()
}

/// Whether there's a question which screen: in the desktop's own dialog, or
/// here where there are several.
pub(crate) fn asks_for_screen() -> bool {
    is_wayland() || x11_screen::monitors().len() > 1
}

/// Whether `monitor` is still there, where it was.
pub(crate) fn has_monitor(monitor: Area) -> bool {
    !is_wayland() && x11_screen::monitors().iter().any(|m| m.area == monitor)
}

/// What the recorder asks the portal for: one monitor, chosen in the desktop's
/// own dialog and remembered, or one window, asked for each time. The names
/// are the recorder's own, new each time, so it can run beside the phone's
/// screencast.
fn portal_ask(ask: &Ask<'_>, cursor_mode: u32) -> PortalAsk {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let (pid, n) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let window = ask.what == What::Window;
    PortalAsk {
        types: if window { 2 } else { 1 },
        cursor_mode,
        names: PortalNames {
            requests: ["create", "select", "start"].map(|kind| format!("g7link_rec_{kind}_{pid}_{n}")),
            session: format!("g7link_rec_session_{pid}_{n}"),
        },
        remember: (!window).then(|| ask.remember.clone()),
    }
}

/// The part of a screen of this size that was recorded the last time.
fn part_as_before(ask: &Ask<'_>, screen: (u32, u32)) -> Option<Area> {
    let part = ask.part.filter(|part| part.screen == screen && !part.again)?;
    choose::fit(part.area, Area::whole(screen.0, screen.1))
}

/// Has the user choose a part of `still`.
fn choose_part(ask: &Ask<'_>, still: Still) -> Result<Part, PcCaptureError> {
    let screen = (still.width, still.height);
    let before = ask.part.filter(|part| part.screen == screen).map(|part| part.area);
    match ask.choose.choose(still, Offer::Part(before)) {
        Some(Answer::Part(area)) => Ok(Part { screen, area, again: false }),
        _ => Err(PcCaptureError::Declined),
    }
}

impl Screen {
    /// Waits for the camera's first picture, which says how large it is.
    pub(crate) fn film(on: Arc<On>) -> Result<Screen, Trouble> {
        let first = filmed::first(&on)?;
        Ok(Screen::Camera(on, (first.width, first.height)))
    }

    /// Asks for the screen, which may wait for the user to choose one.
    pub(crate) fn open(ask: &Ask<'_>) -> Result<(Screen, Option<Chosen>), PcCaptureError> {
        let (screen, chosen) = if is_wayland() { Self::ask_portal(ask)? } else { Self::open_x11(ask)? };
        let (width, height) = screen.size();
        if !(2..=MAX_SIDE).contains(&width) || !(2..=MAX_SIDE).contains(&height) {
            return Err(PcCaptureError::Failed(format!("a {width}x{height} screen")));
        }
        Ok((screen, chosen))
    }

    fn open_x11(ask: &Ask<'_>) -> Result<(Screen, Option<Chosen>), PcCaptureError> {
        let (target, chosen) = x11::choose(ask)?;
        let screen = X11Screen::open(target, ask.pointer).map_err(PcCaptureError::Failed)?;
        let size = screen.size().ok_or_else(|| PcCaptureError::Failed("the window is gone".into()))?;
        let clicking = if ask.clicks { Clicking::Shown } else { Clicking::Known };
        Ok((Screen::X11(screen, size, clicking), chosen))
    }

    /// The pointer is best had apart from the picture, where the desktop does
    /// that: it's known then where it goes.
    fn ask_portal(ask: &Ask<'_>) -> Result<(Screen, Option<Chosen>), PcCaptureError> {
        let tries_live = ask.pointer && live_pointer();
        if tries_live {
            let session = portal::ask(&portal_ask(ask, 4), None)?;
            match live::open(&session, ask.what == What::Window, true) {
                Ok((stream, first)) if stream.tells_pointer() => {
                    return Self::of_portal(ask, session, stream, first);
                }
                Ok(_) => tracing::warn!("the desktop doesn't tell where the pointer is; it has to draw it"),
                Err(error) => tracing::warn!(%error, "can't read the screen with the pointer beside it"),
            }
            session.close();
        }
        let mut session = portal::ask(&portal_ask(ask, if ask.pointer { 2 } else { 1 }), None)?;
        let opened = live::open(&session, ask.what == What::Window, false);
        let pipes = ask.what == What::Screen && pc_mirror::uses_screencast();
        if tries_live && (opened.is_ok() || pipes) {
            NO_LIVE_POINTER.store(true, Ordering::Relaxed);
        }
        match opened {
            Ok((stream, first)) => Self::of_portal(ask, session, stream, first),
            Err(error) if pipes => {
                tracing::warn!(%error, "can't read the screen in this process; GStreamer has to");
                session.connect_again()?;
                session.measure();
                Ok((Screen::Piped(session), None))
            }
            Err(error) => {
                session.close();
                Err(PcCaptureError::Failed(error))
            }
        }
    }

    /// A session that's read in this process, once the user chose which part.
    fn of_portal(
        ask: &Ask<'_>,
        session: Negotiated,
        stream: PictureStream,
        first: Still,
    ) -> Result<(Screen, Option<Chosen>), PcCaptureError> {
        // GNOME's own rings are in the picture already.
        let shown = ask.clicks && !shell_clicks::possible();
        let clicking = if shown { Clicking::Shown } else { Clicking::Known };
        let mut screen = Screen::Live { session, stream, first, part: None, clicking };
        if ask.what != What::Area {
            return Ok((screen, None));
        }
        let Screen::Live { session, stream, first, part, .. } = &mut screen else { unreachable!() };
        *part = part_as_before(ask, (first.width, first.height));
        if part.is_some() {
            return Ok((screen, None));
        }
        ask.choose.clear();
        if let Some(cleared) = live::newest(stream) {
            *first = cleared;
        }
        match choose_part(ask, first.clone()) {
            Ok(chosen) => {
                *part = Some(chosen.area);
                Ok((screen, Some(Chosen::Part(chosen))))
            }
            Err(error) => {
                session.close();
                Err(error)
            }
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        match self {
            Screen::Live { part: Some(part), .. } => (part.width, part.height),
            Screen::Live { first, .. } => (first.width, first.height),
            Screen::Piped(session) => (session.src_w, session.src_h),
            Screen::X11(_, size, _) | Screen::Camera(_, size) => *size,
        }
    }

    /// Whether other windows stay out of the picture, also when they're in
    /// front.
    pub(crate) fn is_apart(&self, what: What) -> bool {
        match self {
            Screen::Camera(..) => true,
            Screen::X11(screen, ..) => screen.sees_covered(),
            Screen::Live { .. } | Screen::Piped(_) => what == What::Window,
        }
    }

    /// Where on the desktop it is, if that's known and it stays there.
    pub(crate) fn ground(&self) -> Option<Ground> {
        let (area, pixels) = match self {
            Screen::Live { session, first, part, .. } => {
                (pen::part_of(session.place?, (first.width, first.height), *part), false)
            }
            Screen::Piped(session) => (session.place?, false),
            Screen::X11(screen, ..) => (screen.ground()?, true),
            Screen::Camera(..) => return None,
        };
        Some(Ground { area, pixels })
    }

    /// How to draw on it, unless that couldn't be seen.
    pub(crate) fn pen(&self, what: What) -> Option<Pen> {
        (!self.is_apart(what)).then(|| Pen::here(is_wayland()))
    }

    /// Starts capturing at `width` x `height`, at most `fps` a second. `apart`
    /// if other windows stay out of it.
    pub(crate) fn start(
        self,
        (width, height): (u32, u32),
        fps: u32,
        apart: bool,
    ) -> Result<Box<dyn Source>, String> {
        floating::begin();
        Ok(match self {
            Screen::Live { session, stream, first, part, clicking } => {
                let size = (width, height);
                Box::new(live::Live::start(session, (stream, first), clicking, part, !apart, size, fps)?)
            }
            Screen::Piped(session) => Box::new(piped::Piped::start(session, width, height)?),
            Screen::X11(screen, _, clicking) => {
                Box::new(x11::X11::start(screen, clicking, (width, height), fps)?)
            }
            Screen::Camera(on, _) => Box::new(filmed::Filmed::start(on, (width, height), fps)?),
        })
    }
}

/// The bytes of a `width` x `height` picture, without padding.
pub(crate) fn nv12_len(width: u32, height: u32) -> usize {
    width as usize * height as usize * 3 / 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::picture::{Order, Picture};

    const NOW: Duration = Duration::ZERO;

    /// Answers with this part, and keeps the one it was offered.
    #[derive(Default)]
    struct Chooser(Option<Area>, Mutex<Option<Offer>>);

    impl Choose for Chooser {
        fn clear(&self) {}

        fn choose(&self, _: Still, offer: Offer) -> Option<Answer> {
            *self.1.lock().unwrap() = Some(offer);
            self.0.map(Answer::Part)
        }
    }

    fn ask(what: What, pointer: bool, part: Option<Part>, choose: &Chooser) -> Ask<'_> {
        Ask { what, pointer, clicks: false, remember: "a".into(), part, monitor: None, choose }
    }

    #[test]
    fn the_newest_picture_wins_and_buffers_go_round() {
        let slot = Slot::default();
        assert!(matches!(slot.take(NOW), Taken::Nothing));
        let next = slot.put(Frame { nv12: vec![1; 6], at_us: 1, took_us: 0 });
        assert!(next.is_empty(), "none to reuse yet");
        let next = slot.put(Frame { nv12: vec![2; 6], at_us: 2, took_us: 0 });
        assert_eq!(next, vec![1; 6], "the one nobody took");
        let Taken::New(frame) = slot.take(NOW) else { panic!("a picture waits") };
        assert_eq!((frame.at_us, frame.nv12.as_slice()), (2, [2u8; 6].as_slice()));
        slot.give_back(frame.nv12);
        assert_eq!(slot.put(Frame::default()), vec![2; 6]);
        slot.end();
        assert!(matches!(slot.take(NOW), Taken::New(_)), "what came before the end still counts");
        assert!(matches!(slot.take(NOW), Taken::Ended));
    }

    #[test]
    fn every_session_has_names_of_its_own() {
        let names = |ask: PortalAsk| {
            let mut all = ask.names.requests.to_vec();
            all.push(ask.names.session);
            all
        };
        let chooser = Chooser::default();
        let ask = |what, pointer| portal_ask(&ask(what, true, None, &chooser), pointer);
        let first = ask(What::Screen, 2);
        assert_eq!((first.types, first.cursor_mode, first.remember.is_some()), (1, 2, true));
        let second = ask(What::Window, 1);
        assert_eq!((second.types, second.cursor_mode), (2, 1));
        assert!(second.remember.is_none(), "the next window is another one");
        let third = ask(What::Area, 4);
        assert_eq!((third.types, third.remember), (1, first.remember.clone()), "of the same screen");
        let mut all = [names(first), names(second)].concat();
        assert!(all.iter().all(|n| n.starts_with("g7link_rec_")), "never the phone's `g7link_sc_`");
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 8);
    }
    #[test]
    fn an_area_is_asked_for_once_per_screen() {
        let still = || {
            let picture = Picture {
                bytes: &[0; 640 * 480 * 4],
                stride: 640 * 4,
                order: Order::Bgrx,
                shown: Area::whole(640, 480),
                at_us: 0,
            };
            Still::of(&picture).expect("a whole picture")
        };
        let area = Area { x: 10, y: 20, width: 320, height: 240 };
        let chooser = Chooser(Some(area), Mutex::default());
        let offered = || chooser.1.lock().unwrap().take();
        let new = choose_part(&ask(What::Area, true, None, &chooser), still()).expect("chosen");
        assert_eq!(new, Part { screen: (640, 480), area, again: false });
        assert_eq!(offered(), Some(Offer::Part(None)));

        let as_before = |part, screen| part_as_before(&ask(What::Area, true, Some(part), &chooser), screen);
        assert_eq!(as_before(new, (640, 480)), Some(area));
        assert_eq!(as_before(new, (1920, 1080)), None, "another screen");
        let broken = Part { area: Area { x: 600, ..area }, ..new };
        assert_eq!(as_before(broken, (640, 480)), None);
        let again = Part { again: true, ..new };
        assert_eq!(as_before(again, (640, 480)), None);
        choose_part(&ask(What::Area, true, Some(again), &chooser), still()).expect("chosen");
        assert_eq!(offered(), Some(Offer::Part(Some(area))), "it begins with the last one");

        let nothing = Chooser::default();
        let declined = choose_part(&ask(What::Area, true, None, &nothing), still());
        assert!(matches!(declined, Err(PcCaptureError::Declined)));
    }

    #[test]
    fn what_to_record_has_a_name() {
        for what in What::ALL {
            assert_eq!(What::from_name(what.name()), Some(what));
            assert_eq!(serde_json::to_value(what).unwrap(), what.name());
        }
        assert_eq!(What::from_name("everything"), None);
    }
}
