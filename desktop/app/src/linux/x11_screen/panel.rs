// SPDX-License-Identifier: GPL-3.0-or-later
//! A small panel in front of everything, which the user can click and drag.
//! It's a window of the X server's, also on Wayland, where one of an app's own
//! can't stay in front or say where it is. Whoever has one draws it.

use std::{
    ffi::{CStr, c_int, c_ulong, c_void},
    io::{Read, Write},
    mem::MaybeUninit,
    os::{fd::AsRawFd, unix::net::UnixStream},
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::sys::picture::Area;

use super::{
    Connection, Monitor,
    api::{self, Event, Xid},
    is_composited,
};

mod window;

use window::{
    ATOM, AnyEvent, ENTER, EVENTS, EVENTS_OVER, EXPOSE, INPUT_ONLY, INPUT_OUTPUT, LEAVE, LEFT, Lost, MOVE,
    PRESS, PointerEvent, RELEASE, SEEN, SeenEvent, TRUE_COLOR, VisualInfo, WANTED, WANTED_OVER, Wanted,
    Windows, lost,
};

/// So long the pointer rests on a part before it says what it does.
const TIP_AFTER: Duration = Duration::from_millis(450);
/// The room between the panel and what it says.
const TIP_GAP: i32 = 8;
/// So far the pointer moves with a button down before that drags the panel.
const DRAG_FROM: f32 = 6.0;
/// So long after the pointer is seen somewhere else, it's believed.
const AWAY: Duration = Duration::from_millis(150);
/// How long it takes to its place, and how often it's drawn on the way.
const SLIDE: Duration = Duration::from_millis(160);
const SLIDE_STEP: Duration = Duration::from_millis(12);
/// The largest side of a panel.
const MOST: u32 = 4096;

/// 32 bits a pixel, blue first, the colours already multiplied by how solid
/// it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Image {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

impl Image {
    pub(crate) fn is_whole(&self) -> bool {
        let sides = 1..=MOST;
        sides.contains(&self.width)
            && sides.contains(&self.height)
            && self.pixels.len() == self.width as usize * self.height as usize * 4
    }
}

/// What the panel is on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Desk {
    pub(crate) monitors: Vec<Monitor>,
    /// Without the desktop's own bars, where that's known.
    pub(crate) work: Option<Area>,
    /// So many pixels are one of the panel's.
    pub(crate) scale: f32,
    /// It can be seen through where it isn't solid.
    pub(crate) clear: bool,
}

/// What's in a panel. All of it is called on the panel's own thread.
pub(crate) trait Face: Send + 'static {
    /// How many pixels of these monitors one of its own is, if it knows.
    fn scale(&self, monitors: &[Monitor]) -> Option<f32>;
    /// It's there, or there can't be one.
    fn opened(&self, is_there: bool);
    /// `on` is the part the pointer is on, and whether that's pressed.
    fn image(&self, desk: &Desk, on: Option<(usize, bool)>) -> Image;
    /// Which part is at this pixel, if any is.
    fn part(&self, desk: &Desk, at: (i32, i32)) -> Option<usize>;
    /// What a part does, and where the middle of the part is.
    fn tip(&self, desk: &Desk, part: usize) -> Option<(Image, (i32, i32))>;
    /// Where its corner belongs, unless there's no place for it here.
    fn place(&self, desk: &Desk) -> Option<(i32, i32)>;
    /// The user let go of it there. Where it goes then; it may look different
    /// by that.
    fn dropped(&self, desk: &Desk, at: Area) -> (i32, i32);
    /// Whether it slides there.
    fn slides(&self) -> bool;
    /// One of its windows, the panel's own or what it says, is about to be
    /// there, look like that, or be gone.
    fn shows(&self, desk: &Desk, tip: bool, at: Option<(Area, &Arc<Image>)>);
    fn clicked(&self, part: usize);
    /// The pointer moved on it, or isn't on it any more.
    fn entered(&self, is_over: bool);
}

/// It's gone once this is dropped.
#[derive(Debug)]
pub(crate) struct Panel {
    told: Arc<Told>,
    wake: UnixStream,
    thread: Option<JoinHandle<()>>,
}

#[derive(Debug, Default)]
struct Told {
    changed: AtomicBool,
    away: AtomicBool,
    over: AtomicBool,
}

/// Some desktops start their X server only once somebody asks for it, which
/// takes seconds. It's there for a panel that opens soon after this.
pub(crate) fn prepare() {
    let ask = || drop(Connection::open());
    let _ = std::thread::Builder::new().name("panel-ready".into()).spawn(ask);
}

impl Panel {
    pub(crate) fn open(face: impl Face) -> std::io::Result<Self> {
        let told = Arc::<Told>::default();
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let theirs = Arc::clone(&told);
        let run = move || {
            let opened = Shown::open(&face);
            face.opened(opened.is_some());
            if let Some(mut shown) = opened {
                shown.run(&face, &theirs, woken);
                shown.close(&face);
                face.entered(false);
            }
        };
        let thread = std::thread::Builder::new().name("panel".into()).spawn(run)?;
        Ok(Self { told, wake, thread: Some(thread) })
    }

    /// The face looks different now.
    pub(crate) fn changed(&self) {
        self.told.changed.store(true, Ordering::Release);
        // When it's full it wakes up anyway.
        let _ = (&self.wake).write(&[0]);
    }

    /// The pointer is somewhere else, or back. It may not have heard of that,
    /// and may know better for a moment.
    pub(crate) fn pointer_is_away(&self, is_away: bool) {
        self.told.away.store(is_away, Ordering::Release);
        let _ = (&self.wake).write(&[0]);
    }

    /// Closes it, and says when it's closed.
    pub(crate) fn close(mut self) -> Option<JoinHandle<()>> {
        self.thread.take()
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.told.over.store(true, Ordering::Release);
        let _ = (&self.wake).write(&[0]);
    }
}

/// One window and what it's drawn with.
struct Pane {
    window: Xid,
    /// All over it, unseen, for the pointer: that it left is only told by
    /// Xwayland if it was on a window in this one.
    over: Xid,
    pen: *mut c_void,
    area: Area,
    image: Arc<Image>,
    is_tip: bool,
}

/// On the way to its place.
#[derive(Clone, Copy)]
struct Slide {
    since: Instant,
    from: (i32, i32),
    to: (i32, i32),
}

struct Shown {
    connection: Connection,
    windows: &'static Windows,
    visual: *mut c_void,
    colors: Xid,
    gone: Box<AtomicBool>,
    desk: Desk,
    pane: Pane,
    tip: Option<Pane>,
    /// Where on the screen the pointer was heard of last.
    at: Option<(i32, i32)>,
    /// The part it's on.
    on: Option<usize>,
    /// Since when it's said to be somewhere else.
    away: Option<Instant>,
    /// Since when, until it said what it does.
    since: Option<Instant>,
    /// The part that's pressed, and where the pointer went down.
    pressed: Option<usize>,
    down: (i32, i32),
    /// It's dragged: where the pointer took hold of it.
    held: Option<(i32, i32)>,
    /// Where it was dragged since it was moved last.
    dragged: Option<(i32, i32)>,
    slide: Option<Slide>,
    is_covered: bool,
}

impl Shown {
    fn open(face: &dyn Face) -> Option<Self> {
        let windows = Windows::get()?;
        let connection = Connection::open()?;
        let gone = Box::new(AtomicBool::new(false));
        if let Some(lost_api) = Lost::get() {
            // SAFETY: the flag stays where it is until the display is closed.
            unsafe { (lost_api.tell)(connection.display, Some(lost), (&raw const *gone).cast_mut().cast()) };
        }
        let monitors = connection.monitors();
        let work = connection.work(monitors.len());
        let scale = face.scale(&monitors).map(|scale| scale.clamp(0.75, 4.0));
        let scale = scale.unwrap_or_else(|| connection.scale(windows));
        let desk = Desk { work, scale, clear: is_composited(), monitors };
        if desk.monitors.is_empty() {
            return None;
        }
        // SAFETY: Xlib fills in the visual if it says so.
        let (visual, colors) = unsafe {
            let screen = (connection.xlib.default_screen)(connection.display);
            let mut info = MaybeUninit::<VisualInfo>::zeroed();
            if (windows.visual)(connection.display, screen, 32, TRUE_COLOR, info.as_mut_ptr()) == 0 {
                return None;
            }
            let visual = info.assume_init().visual;
            (visual, (windows.colors)(connection.display, connection.root, visual, 0))
        };
        let corner = face.place(&desk)?;
        let image = face.image(&desk, None);
        let pane = Pane::open(&connection, windows, (visual, colors), corner, image, false)?;
        let shown = Self {
            connection,
            windows,
            visual,
            colors,
            gone,
            desk,
            pane,
            tip: None,
            at: None,
            on: None,
            away: None,
            since: None,
            pressed: None,
            down: (0, 0),
            held: None,
            dragged: None,
            slide: None,
            is_covered: false,
        };
        shown.show(face, &shown.pane);
        Some(shown)
    }

    fn show(&self, face: &dyn Face, pane: &Pane) {
        pane.tell(face, &self.desk);
        // SAFETY: it's a window of this connection.
        unsafe { (self.windows.show)(self.connection.display, pane.window) };
        pane.draw(&self.connection, self.windows, self.visual);
    }

    fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    fn run(&mut self, face: &dyn Face, told: &Told, mut woken: UnixStream) {
        // SAFETY: the display is open.
        let socket = unsafe { (self.windows.socket)(self.connection.display) };
        while !self.is_gone() && !told.over.load(Ordering::Acquire) {
            self.hear(face);
            if told.changed.swap(false, Ordering::AcqRel) {
                self.redraw(face);
                if std::mem::take(&mut self.is_covered) {
                    // SAFETY: it's a window of this connection.
                    unsafe { (self.windows.raise)(self.connection.display, self.pane.window) };
                }
            }
            let is_away = told.away.load(Ordering::Acquire) && self.on.is_some();
            if !is_away || self.held.is_some() || self.pressed.is_some() {
                self.away = None;
            } else if self.away.get_or_insert_with(Instant::now).elapsed() >= AWAY {
                (self.on, self.away) = (None, None);
                self.hush(face);
                self.redraw(face);
            }
            let wait = self.since.map(|since| TIP_AFTER.saturating_sub(since.elapsed()));
            if wait.is_some_and(|wait| wait.is_zero()) {
                self.since = None;
                self.say(face);
            }
            self.go_on(face);
            if self.is_gone() {
                break;
            }
            // SAFETY: the display is open.
            unsafe { (self.connection.xlib.sync)(self.connection.display, 0) };
            // What came with that is already here, and wouldn't wake it.
            if self.is_gone() || self.waits() {
                continue;
            }
            let ready = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let mut both = [ready(socket), ready(woken.as_raw_fd())];
            let tip = self.since.map(|since| TIP_AFTER.saturating_sub(since.elapsed()));
            let away = self.away.map(|since| AWAY.saturating_sub(since.elapsed()));
            let wait = tip.into_iter().chain(away).chain(self.slide.map(|_| SLIDE_STEP)).min();
            let most = wait.map_or(-1, |wait| wait.as_millis() as c_int + 1);
            // SAFETY: two that are open.
            unsafe { libc::poll(both.as_mut_ptr(), 2, most) };
            let mut bytes = [0; 64];
            while woken.read(&mut bytes).is_ok_and(|n| n == bytes.len()) {}
        }
    }

    fn waits(&self) -> bool {
        // SAFETY: the display is open.
        unsafe { (self.connection.xlib.pending)(self.connection.display) > 0 }
    }

    /// Does what the server tells.
    fn hear(&mut self, face: &dyn Face) {
        while !self.is_gone() && self.waits() {
            let mut event = MaybeUninit::<Event>::zeroed();
            // SAFETY: an event is as large as the largest, and which one it
            // is says what's in it.
            unsafe {
                (self.connection.xlib.next_event)(self.connection.display, event.as_mut_ptr());
                let any = event.as_ptr().cast::<AnyEvent>();
                if (*any).kind == EXPOSE {
                    self.draw((*any).window);
                }
                match (*any).kind {
                    SEEN if (*any).window == self.pane.window => {
                        self.is_covered = (*event.as_ptr().cast::<SeenEvent>()).state != 0
                    }
                    PRESS | RELEASE | MOVE | ENTER | LEAVE if (*any).window == self.pane.over => {
                        self.point(face, &*event.as_ptr().cast::<PointerEvent>());
                    }
                    _ => {}
                }
            }
        }
        self.follow(face);
    }

    fn follow(&mut self, face: &dyn Face) {
        if let Some(to) = self.dragged.take() {
            self.go(face, to);
        }
    }

    fn draw(&self, window: Xid) {
        for pane in [Some(&self.pane), self.tip.as_ref()].into_iter().flatten() {
            if pane.window == window {
                pane.draw(&self.connection, self.windows, self.visual);
            }
        }
    }

    fn point(&mut self, face: &dyn Face, event: &PointerEvent) {
        // Xwayland may not know that it left, and tells where it was again
        // when a window opens or closes.
        let at = Some((event.root_x, event.root_y));
        if std::mem::replace(&mut self.at, at) == at && matches!(event.any.kind, ENTER | MOVE) {
            return;
        }
        let part = face.part(&self.desk, (event.x, event.y));
        let is_left = event.button == LEFT;
        let was = (self.on, self.pressed);
        match event.any.kind {
            ENTER => {
                face.entered(true);
                self.on = part;
            }
            LEAVE => {
                // It's still held while it's dragged.
                if self.held.is_none() {
                    face.entered(false);
                }
                self.on = None;
            }
            PRESS if is_left => {
                face.entered(true);
                (self.on, self.pressed, self.down) = (part, part, (event.x, event.y));
                if part.is_none() {
                    self.hold();
                }
            }
            RELEASE if is_left => {
                let pressed = self.pressed.take();
                self.follow(face);
                if self.held.take().is_some() {
                    self.let_go(face);
                } else if pressed.is_some() && pressed == part {
                    self.hush(face);
                    face.clicked(part.unwrap_or_default());
                    // It may do something else from now on, and says so.
                    self.since = Some(Instant::now());
                }
                self.on = part;
            }
            MOVE => {
                face.entered(true);
                let (x, y) = self.down;
                let far = (event.x - x).abs().max((event.y - y).abs()) as f32;
                // Whoever presses a button and moves on wants to drag it all.
                if self.pressed.is_some() && far > DRAG_FROM * self.desk.scale {
                    self.hold();
                }
                match self.held {
                    Some((x, y)) => self.dragged = Some((event.root_x - x, event.root_y - y)),
                    None => self.on = part,
                }
            }
            _ => {}
        }
        if self.on != was.0 {
            self.hush(face);
            self.since = self.on.filter(|_| self.pressed.is_none()).map(|_| Instant::now());
        }
        if self.pressed.is_some() || self.held.is_some() {
            self.hush(face);
        }
        if (self.on, self.pressed) != was {
            self.redraw(face);
        }
    }

    fn hold(&mut self) {
        (self.on, self.pressed, self.held) = (None, None, Some(self.down));
        self.slide = None;
    }

    /// Moves it, and tells before it does.
    fn go(&mut self, face: &dyn Face, to: (i32, i32)) {
        self.pane.go(to);
        self.pane.tell(face, &self.desk);
        self.pane.move_there(&self.connection, self.windows);
    }

    fn let_go(&mut self, face: &dyn Face) {
        let was = self.pane.area;
        let to = face.dropped(&self.desk, was);
        self.redraw(face);
        let from = self.pane.corner();
        if face.slides() && from != to {
            self.slide = Some(Slide { since: Instant::now(), from, to });
        } else {
            self.go(face, to);
        }
    }

    /// Takes it further to its place.
    fn go_on(&mut self, face: &dyn Face) {
        let Some(slide) = self.slide else { return };
        let (at, is_there) = slide.at(slide.since.elapsed());
        if is_there {
            self.slide = None;
        }
        if at != self.pane.corner() {
            self.go(face, at);
        }
    }

    fn redraw(&mut self, face: &dyn Face) {
        let on = self.on.map(|part| (part, self.pressed == Some(part)));
        let image = face.image(&self.desk, on);
        if !image.is_whole() || image == *self.pane.image {
            return;
        }
        let half = |was: u32, is: u32| (was as i32 - is as i32) / 2;
        let grown = (half(self.pane.image.width, image.width), half(self.pane.image.height, image.height));
        self.pane.image = Arc::new(image);
        if grown == (0, 0) && self.pane.is_as_large() {
            self.pane.tell(face, &self.desk);
        } else {
            // It grows to all sides, as far as there's room.
            let (x, y) = self.pane.corner();
            self.pane.go((x + grown.0, y + grown.1));
            let area = self.desk.nearest(self.pane.area);
            self.go(face, (area.x as i32, area.y as i32));
        }
        self.pane.draw(&self.connection, self.windows, self.visual);
        if self.tip.is_some() {
            self.hush(face);
            self.say(face);
        }
    }

    /// Says what the part does that the pointer rests on: beside a panel that
    /// stands, and above or below one that lies.
    fn say(&mut self, face: &dyn Face) {
        let Some((image, (across, down))) = self.on.and_then(|part| face.tip(&self.desk, part)) else {
            return;
        };
        if !image.is_whole() {
            return;
        }
        let (bar, monitor) = (self.pane.area, self.desk.monitor_of(self.pane.area));
        let to = beside(bar, monitor, (image.width, image.height), (across, down));
        let (corner, looks) = ((to.x as i32, to.y as i32), (self.visual, self.colors));
        if let Some(tip) = Pane::open(&self.connection, self.windows, looks, corner, image, true) {
            self.show(face, &tip);
            self.tip = Some(tip);
        }
    }

    fn hush(&mut self, face: &dyn Face) {
        self.since = None;
        if let Some(tip) = self.tip.take() {
            tip.close(&self.connection, self.windows);
            face.shows(&self.desk, true, None);
        }
    }

    /// Takes it off the screen, unless there's none any more.
    fn close(self, face: &dyn Face) {
        let desk = self.desk.clone();
        drop(self);
        face.shows(&desk, true, None);
        face.shows(&desk, false, None);
    }
}

impl Slide {
    /// Where it is by then, and whether that's its place.
    fn at(&self, after: Duration) -> ((i32, i32), bool) {
        let left = 1.0 - (after.as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
        let done = 1.0 - left * left * left;
        let along = |from: i32, to: i32| from + ((to - from) as f32 * done).round() as i32;
        ((along(self.from.0, self.to.0), along(self.from.1, self.to.1)), left <= 0.0)
    }
}

/// Where something of this `size` goes next to `bar`, at `middle` of it.
fn beside(bar: Area, monitor: Area, (width, height): (u32, u32), (across, down): (i32, i32)) -> Area {
    let area = |x: i32, y: i32| Area { x: x.max(0) as u32, y: y.max(0) as u32, width, height };
    let (left, top) = (bar.x as i32, bar.y as i32);
    let (right, bottom) = (left + bar.width as i32 + TIP_GAP, top + bar.height as i32 + TIP_GAP);
    let (wide, high) = (width as i32, height as i32);
    let sides = if bar.height > bar.width {
        let y = top + down - high / 2;
        [area(right, y), area(left - TIP_GAP - wide, y)]
    } else {
        let x = left + across - wide / 2;
        [area(x, top - TIP_GAP - high), area(x, bottom)]
    };
    let free = sides.map(|side| inside(side, monitor));
    // One that had to move out of the way of the edge may be over it now.
    free.into_iter().find(|side| side.within(bar).is_none()).unwrap_or(free[0])
}

impl Drop for Shown {
    fn drop(&mut self) {
        if self.is_gone() {
            // Nothing can be asked of it any more, not even to close.
            self.connection.display = ptr::null_mut();
            return;
        }
        for pane in [Some(&self.pane), self.tip.as_ref()].into_iter().flatten() {
            pane.close(&self.connection, self.windows);
        }
        // SAFETY: nothing uses them any more. The connection closes itself.
        unsafe { (self.windows.free_colors)(self.connection.display, self.colors) };
    }
}

impl Pane {
    fn open(
        connection: &Connection,
        windows: &Windows,
        (visual, colors): (*mut c_void, Xid),
        (x, y): (i32, i32),
        image: Image,
        is_tip: bool,
    ) -> Option<Self> {
        if !image.is_whole() {
            return None;
        }
        let Connection { xlib, display, root } = *connection;
        // SAFETY: all of it belongs to this connection, and Xlib copies what
        // it's given.
        let (window, over, pen) = unsafe {
            let mut wanted: Wanted = std::mem::zeroed();
            (wanted.events, wanted.unmanaged, wanted.colors) = (EVENTS, 1, colors);
            let (width, height) = (image.width, image.height);
            let window = (windows.create)(
                display,
                root,
                x,
                y,
                width,
                height,
                0,
                32,
                INPUT_OUTPUT,
                visual,
                WANTED,
                &raw mut wanted,
            );
            if window == 0 {
                return None;
            }
            (windows.name)(display, window, c"G7 Link".as_ptr());
            let atom = |name: &CStr| (xlib.atom)(display, name.as_ptr(), 0);
            let kind = atom(c"_NET_WM_WINDOW_TYPE_UTILITY");
            let name = atom(c"_NET_WM_WINDOW_TYPE");
            (windows.change)(display, window, name, ATOM, 32, 0, (&raw const kind).cast(), 1);
            wanted.events = EVENTS_OVER;
            let over = (windows.create)(
                display,
                window,
                0,
                0,
                MOST,
                MOST,
                0,
                0,
                INPUT_ONLY,
                ptr::null_mut(),
                WANTED_OVER,
                &raw mut wanted,
            );
            (windows.show)(display, over);
            (window, over, (windows.pen)(display, window, 0, ptr::null_mut()))
        };
        let area = Area { x: x.max(0) as u32, y: y.max(0) as u32, width: image.width, height: image.height };
        Some(Self { window, over, pen, area, image: Arc::new(image), is_tip })
    }

    fn corner(&self) -> (i32, i32) {
        (self.area.x as i32, self.area.y as i32)
    }

    fn is_as_large(&self) -> bool {
        (self.area.width, self.area.height) == (self.image.width, self.image.height)
    }

    fn tell(&self, face: &dyn Face, desk: &Desk) {
        face.shows(desk, self.is_tip, Some((self.area, &self.image)));
    }

    /// It's to be there, as large as its picture is.
    fn go(&mut self, (x, y): (i32, i32)) {
        let (width, height) = (self.image.width, self.image.height);
        self.area = Area { x: x.max(0) as u32, y: y.max(0) as u32, width, height };
    }

    fn move_there(&self, connection: &Connection, windows: &Windows) {
        let (Area { width, height, .. }, (x, y)) = (self.area, self.corner());
        // SAFETY: it's a window of this connection.
        unsafe { (windows.place)(connection.display, self.window, x, y, width, height) };
    }

    fn draw(&self, connection: &Connection, windows: &Windows, visual: *mut c_void) {
        let Image { width, height, pixels } = &*self.image;
        // SAFETY: Xlib only reads the pixels, of which there are as many as it
        // says, and must not free them with its own.
        unsafe {
            let data = pixels.as_ptr().cast_mut().cast();
            let image = (windows.image)(
                connection.display,
                visual,
                32,
                api::Z_PIXMAP,
                0,
                data,
                *width,
                *height,
                32,
                0,
            );
            if image.is_null() {
                return;
            }
            // A large image goes to the server in pieces, and nobody is to see
            // only some of them.
            let page = (windows.page)(connection.display, self.window, *width, *height, 32);
            (windows.put_image)(connection.display, page, self.pen, image, 0, 0, 0, 0, *width, *height);
            (windows.copy)(connection.display, page, self.window, self.pen, 0, 0, *width, *height, 0, 0);
            (windows.free_page)(connection.display, page);
            (*image).data = ptr::null_mut();
            if let Some(destroy) = (*image).f.destroy_image {
                destroy(image);
            }
        }
    }

    fn close(&self, connection: &Connection, windows: &Windows) {
        // SAFETY: both are of this connection, and nothing uses them any more.
        unsafe {
            (windows.free_pen)(connection.display, self.pen);
            (windows.destroy)(connection.display, self.window);
        }
    }
}

impl Desk {
    /// The monitor most of `area` is on, or the first.
    pub(crate) fn monitor_of(&self, area: Area) -> Area {
        let shared =
            |on: &Area| area.within(*on).map_or(0, |part| u64::from(part.width) * u64::from(part.height));
        let all = self.monitors.iter().map(|monitor| monitor.area);
        let best = all.clone().max_by_key(shared).filter(|on| shared(on) > 0);
        best.or_else(|| all.clone().next()).unwrap_or(area)
    }

    fn nearest(&self, area: Area) -> Area {
        inside(area, self.monitor_of(area))
    }
}

/// `area`, moved as little as it takes for all of it to be on `monitor`.
pub(crate) fn inside(area: Area, monitor: Area) -> Area {
    let fit = |at: u32, size: u32, from: u32, all: u32| at.clamp(from, from + all.saturating_sub(size));
    Area {
        x: fit(area.x, area.width, monitor.x, monitor.width),
        y: fit(area.y, area.height, monitor.y, monitor.height),
        ..area
    }
}

impl Connection {
    /// The screen without the desktop's bars. With several monitors nobody
    /// says where on them those are.
    fn work(&self, monitors: usize) -> Option<Area> {
        let all = self.numbers(self.root, c"_NET_WORKAREA", 4);
        let [x, y, width, height] =
            <[c_ulong; 4]>::try_from(all).ok()?.map(|n| u32::try_from(n).unwrap_or(0));
        (monitors == 1 && width > 0 && height > 0).then_some(Area { x, y, width, height })
    }

    /// How much larger things are to be than their size in pixels.
    fn scale(&self, windows: &Windows) -> f32 {
        // SAFETY: the text belongs to the display, which is open.
        let text = unsafe {
            let text = (windows.resources)(self.display);
            if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into_owned() }
        };
        let own = std::env::var("QT_SCALE_FACTOR").ok().and_then(|own| own.parse().ok());
        scale(&text, own)
    }
}

/// The desktop says it in dots per inch, of which 96 are the normal size.
fn scale(resources: &str, own: Option<f32>) -> f32 {
    let dots = resources.lines().find_map(|line| line.strip_prefix("Xft.dpi:")?.trim().parse::<f32>().ok());
    let scale = dots.map_or(1.0, |dots| dots / 96.0) * own.unwrap_or(1.0);
    if scale.is_finite() { scale.clamp(0.75, 4.0) } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: u32, y: u32, width: u32, height: u32) -> Area {
        Area { x, y, width, height }
    }

    #[test]
    fn all_of_it_stays_on_the_monitor_it_was_put_on() {
        let monitor = |name: &str, area| Monitor { name: name.into(), area };
        let desk = Desk {
            monitors: vec![
                monitor("one", area(0, 0, 1920, 1080)),
                monitor("two", area(1920, 200, 1280, 720)),
            ],
            ..Desk::default()
        };
        for (put, lands) in [
            (area(100, 100, 300, 48), area(100, 100, 300, 48)),
            (area(1700, 1060, 300, 48), area(1620, 1032, 300, 48)),
            (area(1900, 890, 300, 48), area(1920, 872, 300, 48)),
            // Below the second one, where no monitor is.
            (area(2500, 1000, 300, 48), area(1620, 1000, 300, 48)),
        ] {
            assert_eq!(desk.nearest(put), lands, "{put:?}");
        }
        assert_eq!(
            inside(area(5, 5, 900, 48), area(10, 10, 800, 600)),
            area(10, 10, 900, 48),
            "it's too wide"
        );
    }

    #[test]
    fn what_it_says_is_next_to_it_and_on_the_same_monitor() {
        let screen = area(0, 0, 1920, 1080);
        let size = (120, 28);
        let says = |bar: Area, middle| beside(bar, screen, size, middle);
        // Standing on the left and on the right.
        assert_eq!(says(area(16, 400, 52, 300), (26, 40)), area(76, 426, 120, 28));
        assert_eq!(says(area(1852, 400, 52, 300), (26, 40)), area(1724, 426, 120, 28));
        assert_eq!(says(area(16, 0, 52, 300), (26, 5)).y, 0);
        // Lying at the bottom and at the top.
        assert_eq!(says(area(800, 1012, 300, 52), (100, 26)), area(840, 976, 120, 28));
        assert_eq!(says(area(800, 16, 300, 52), (100, 26)), area(840, 76, 120, 28));
        assert_eq!(says(area(0, 1012, 300, 52), (20, 26)).x, 0);
    }

    #[test]
    fn it_slides_to_its_place_and_stays_there() {
        let slide = Slide { since: Instant::now(), from: (100, 900), to: (16, 400) };
        assert_eq!(slide.at(Duration::ZERO), ((100, 900), false));
        let (half, _) = slide.at(SLIDE / 2);
        assert!(half.0 < 58 && half.1 < 650, "fast at first: {half:?}");
        assert_eq!(slide.at(SLIDE), ((16, 400), true));
        assert_eq!(slide.at(SLIDE * 9), ((16, 400), true));
    }

    #[test]
    fn it_is_as_large_as_the_desktops_own() {
        assert_eq!(scale("", None), 1.0);
        assert_eq!(scale("Xcursor.size:\t24\nXft.dpi:\t192\n", None), 2.0);
        assert_eq!(scale("Xft.dpi: 144", Some(1.25)), 1.875);
        assert_eq!((scale("Xft.dpi: 0", None), scale("Xft.dpi: NaN", None)), (0.75, 1.0));
    }

    #[test]
    fn a_picture_that_is_not_whole_is_never_shown() {
        let image = |width, height, bytes| Image { width, height, pixels: vec![0; bytes] };
        assert!(image(2, 3, 24).is_whole());
        for broken in [image(2, 3, 23), image(0, 3, 0), image(5000, 1, 20_000), Image::default()] {
            assert!(!broken.is_whole());
        }
    }
}
