// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads the X11 screen, or one window on it, as often as it's asked: through
//! shared memory where the server is on this computer, with the pointer as it
//! really looks, and a window also where others are in front of it.

use std::{
    ffi::{CStr, CString, c_int, c_ulong, c_void},
    ptr,
};

mod api;
mod clicks;

use api::{Composite, Display, Fixes, Randr, Shm, ShmInfo, Xid, Xlib};
use clicks::{Canvas, Clicks};

use super::{
    picture::{Area, Order, Picture},
    x11_layout::{XImage, XWindowAttributes},
};

/// The largest side a screen may have.
const MAX_SIDE: c_int = 16_384;
/// After so many looks at a window that stands still its pixmap is asked for
/// again.
const ASK_AGAIN: u32 = 30;

/// What came of looking at the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// Something changed, and it was looked at.
    New,
    /// Nothing changed, or the window is minimised.
    Same,
    /// It can't be read. The window may be gone.
    Failed,
}

/// A window the user could mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) id: u64,
    pub(crate) title: String,
    /// Where it is on the screen.
    pub(crate) area: Area,
}

/// One of the monitors that together are the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Monitor {
    pub(crate) name: String,
    pub(crate) area: Area,
}

/// What to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// All monitors.
    Everything,
    Part(Area),
    /// The window with this number.
    Window(u64),
}

/// How the pointer is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pointer {
    Hidden,
    Shown,
    /// With a ring where it clicks.
    Clicking,
}

/// A connection to the server.
struct Connection {
    xlib: &'static Xlib,
    display: *mut Display,
    root: Xid,
}

impl Connection {
    fn open() -> Option<Self> {
        let xlib = Xlib::get()?;
        api::ignore_errors(xlib);
        // SAFETY: a null name is `DISPLAY`, and what comes back is checked.
        unsafe {
            let display = (xlib.open_display)(ptr::null());
            (!display.is_null()).then(|| Self { xlib, display, root: (xlib.root)(display) })
        }
    }

    fn attributes(&self, window: Xid) -> Option<XWindowAttributes> {
        // SAFETY: plain numbers and pointers, filled in if it says so.
        unsafe {
            let mut attributes: XWindowAttributes = std::mem::zeroed();
            ((self.xlib.attributes)(self.display, window, &raw mut attributes) != 0
                && (1..=MAX_SIDE).contains(&attributes.width)
                && (1..=MAX_SIDE).contains(&attributes.height))
            .then_some(attributes)
        }
    }

    /// A property's numbers, at most `most` of them.
    fn numbers(&self, window: Xid, name: &CStr, most: usize) -> Vec<c_ulong> {
        self.property(window, name, most, 32, |data, count| {
            // SAFETY: Xlib gives 32-bit properties as longs.
            unsafe { std::slice::from_raw_parts(data.cast::<c_ulong>(), count) }.to_vec()
        })
        .unwrap_or_default()
    }

    fn text(&self, window: Xid, name: &CStr) -> Option<String> {
        self.property(window, name, 256, 8, |data, count| {
            // SAFETY: `count` bytes are there.
            let bytes = unsafe { std::slice::from_raw_parts(data, count) };
            String::from_utf8_lossy(bytes).into_owned()
        })
        .filter(|text| !text.is_empty())
    }

    fn property<T>(
        &self,
        window: Xid,
        name: &CStr,
        most: usize,
        format: c_int,
        read: impl FnOnce(*const u8, usize) -> T,
    ) -> Option<T> {
        let (mut kind, mut found, mut count, mut left) = (0, 0, 0, 0);
        let mut data = ptr::null_mut();
        // SAFETY: Xlib fills in where the property is, and it's freed after.
        unsafe {
            let name = (self.xlib.atom)(self.display, name.as_ptr(), 0);
            let failed = (self.xlib.property)(
                self.display,
                window,
                name,
                0,
                most as _,
                0,
                0,
                &raw mut kind,
                &raw mut found,
                &raw mut count,
                &raw mut left,
                &raw mut data,
            );
            if failed != 0 || data.is_null() {
                return None;
            }
            let value = (found == format && count > 0).then(|| read(data, count as usize));
            (self.xlib.free)(data.cast());
            value
        }
    }

    /// The window around `window` that's on the screen itself: its frame, if
    /// the window manager gave it one.
    fn outermost(&self, mut window: Xid) -> Option<Xid> {
        for _ in 0..32 {
            let (mut root, mut parent, mut children, mut count) = (0, 0, ptr::null_mut(), 0);
            // SAFETY: Xlib fills these in, and the list is freed after.
            unsafe {
                let answered = (self.xlib.query_tree)(
                    self.display,
                    window,
                    &raw mut root,
                    &raw mut parent,
                    &raw mut children,
                    &raw mut count,
                );
                if !children.is_null() {
                    (self.xlib.free)(children.cast());
                }
                if answered == 0 || parent == 0 {
                    return None;
                }
            }
            if parent == root {
                return Some(window);
            }
            window = parent;
        }
        None
    }

    /// Where `window` is in `outer`, which it's in.
    fn within(&self, window: Xid, outer: Xid) -> Option<Area> {
        let at = self.attributes(window)?;
        let (mut x, mut y, mut child) = (0, 0, 0);
        // SAFETY: Xlib fills these in if it says so.
        let found = unsafe {
            let xlib = self.xlib;
            (xlib.translate)(self.display, window, outer, 0, 0, &raw mut x, &raw mut y, &raw mut child)
        };
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        (found != 0).then_some(Area { x, y, width: at.width as u32, height: at.height as u32 })
    }

    /// The visible part of `outer`, which `window` is in: apps that draw their
    /// own frame have a shadow around it.
    fn visible(&self, window: Xid, outer: Xid, (width, height): (u32, u32)) -> Area {
        let whole = Area::whole(width, height);
        let shadow = self.numbers(window, c"_GTK_FRAME_EXTENTS", 4);
        let Ok(shadow) = <[c_ulong; 4]>::try_from(shadow) else { return whole };
        let own = if window == outer { Some(whole) } else { self.within(window, outer) };
        own.and_then(|own| without(own, shadow)?.within(whole)).unwrap_or(whole)
    }

    fn monitors(&self) -> Vec<Monitor> {
        let Some(randr) = Randr::get() else { return Vec::new() };
        let Some(screen) = self.attributes(self.root) else { return Vec::new() };
        let screen = Area::whole(screen.width as u32, screen.height as u32);
        let (mut count, mut first, mut second) = (0, 0, 0);
        // SAFETY: Xlib gives `count` monitors or null, and names to free.
        unsafe {
            if (randr.here)(self.display, &raw mut first, &raw mut second) == 0 {
                return Vec::new();
            }
            let list = (randr.monitors)(self.display, self.root, 1, &raw mut count);
            if list.is_null() {
                return Vec::new();
            }
            let all = std::slice::from_raw_parts(list, count.max(0) as usize);
            let read = |m: &api::Monitor| {
                let area = [m.x, m.y, m.width, m.height].map(|n| n.max(0) as u32);
                let area = Area { x: area[0], y: area[1], width: area[2], height: area[3] }.within(screen)?;
                let name = (self.xlib.atom_name)(self.display, m.name);
                let text = if name.is_null() {
                    String::new()
                } else {
                    let text = CStr::from_ptr(name).to_string_lossy().into_owned();
                    (self.xlib.free)(name.cast());
                    text
                };
                Some(Monitor { name: text, area })
            };
            let monitors = all.iter().filter_map(read).collect();
            (randr.free_monitors)(list);
            monitors
        }
    }

    fn windows(&self) -> Vec<Window> {
        let Some(screen) = self.attributes(self.root) else { return Vec::new() };
        let screen = Area::whole(screen.width as u32, screen.height as u32);
        // SAFETY: asks for the number of a name.
        let atom = |name: &CStr| unsafe { (self.xlib.atom)(self.display, name.as_ptr(), 0) };
        let never = [c"_NET_WM_WINDOW_TYPE_DESKTOP", c"_NET_WM_WINDOW_TYPE_DOCK"].map(atom);
        let find = |window: Xid| {
            let outer = self.outermost(window)?;
            let at = self.attributes(outer).filter(|a| a.map_state == api::IS_VIEWABLE)?;
            if self.numbers(window, c"_NET_WM_PID", 1) == [c_ulong::from(std::process::id())]
                || self.numbers(window, c"_NET_WM_WINDOW_TYPE", 8).iter().any(|kind| never.contains(kind))
            {
                return None;
            }
            let seen = self.visible(window, outer, (at.width as u32, at.height as u32));
            let (x, y) = (at.x + seen.x as i32, at.y + seen.y as i32);
            let on_screen = |from: i32, length: u32| {
                let end = (from + length as i32).max(0);
                (from.max(0) as u32, end as u32 - from.clamp(0, end) as u32)
            };
            let ((x, width), (y, height)) = (on_screen(x, seen.width), on_screen(y, seen.height));
            let area = Area { x, y, width, height }.within(screen)?;
            let title = self
                .text(window, c"_NET_WM_NAME")
                .or_else(|| self.text(window, c"WM_NAME"))
                .unwrap_or_default();
            Some(Window { id: window, title, area })
        };
        // The one in front first.
        self.numbers(self.root, c"_NET_CLIENT_LIST_STACKING", 1024)
            .into_iter()
            .rev()
            .filter_map(find)
            .collect()
    }
}

/// What's left of a window without its shadow: so much at its left, right,
/// top and bottom. Nothing if there's no shadow, or nothing would be left.
fn without(window: Area, shadow: [c_ulong; 4]) -> Option<Area> {
    let [left, right, top, bottom] = shadow.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let width = window.width.checked_sub(left.checked_add(right)?).filter(|width| *width > 0)?;
    let height = window.height.checked_sub(top.checked_add(bottom)?).filter(|height| *height > 0)?;
    let part = Area { x: left, y: top, width, height };
    (part != Area::whole(window.width, window.height)).then_some(window.part(part))
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: everything made with it is gone.
        unsafe { (self.xlib.close_display)(self.display) };
    }
}

/// Whether there's an X11 screen that can be read.
pub(crate) fn available() -> bool {
    Connection::open().is_some_and(|c| c.attributes(c.root).is_some())
}

/// Whether windows can be seen through here: another program puts them
/// together then.
pub(crate) fn is_composited() -> bool {
    let Some(Connection { xlib, display, .. }) = &Connection::open() else { return false };
    // SAFETY: the display is open, and the name lives through the call.
    unsafe {
        let name = format!("_NET_WM_CM_S{}", (xlib.default_screen)(*display));
        let Ok(name) = CString::new(name) else { return false };
        (xlib.selection_owner)(*display, (xlib.atom)(*display, name.as_ptr(), 0)) != 0
    }
}

/// The windows on the screen, the one in front first.
pub(crate) fn windows() -> Vec<Window> {
    Connection::open().map(|c| c.windows()).unwrap_or_default()
}

/// The monitors, none if that can't be found out.
pub(crate) fn monitors() -> Vec<Monitor> {
    Connection::open().map(|c| c.monitors()).unwrap_or_default()
}

/// Memory the server draws a picture into.
struct Shared {
    image: *mut XImage,
    /// The server knows it by its address.
    info: Box<ShmInfo>,
}

/// A window and the pixmap it's drawn into, also where it's covered.
struct Covered {
    composite: &'static Composite,
    pixmap: Xid,
}

/// What to read: how large it is, where on the screen, and which part of it is
/// shown.
struct Place {
    at: XWindowAttributes,
    origin: (c_int, c_int),
    shown: Area,
}

pub(crate) struct X11Screen {
    connection: Connection,
    /// The window to read: the outermost one, and the app's own in it.
    window: Option<(Xid, Xid)>,
    /// The part of the screen to read, if it isn't all of it.
    part: Option<Area>,
    pointer: Option<&'static Fixes>,
    clicks: Option<Clicks>,
    covered: Option<Covered>,
    shm: Option<&'static Shm>,
    /// Shared memory gave a picture before.
    shm_works: bool,
    /// So many looks in a row showed nothing new.
    unchanged: u32,
    /// What's being read into, and what was there before.
    images: [Option<Shared>; 2],
    /// Without shared memory: a picture copied by Xlib.
    copied: [Option<*mut XImage>; 2],
    /// What the images were made for.
    made_for: (c_int, c_int, c_int),
}

// SAFETY: the connection and all that hangs on it are used by one thread at a
// time, the one that has this.
unsafe impl Send for X11Screen {}

impl X11Screen {
    pub(crate) fn open(target: Target, shown: Pointer) -> Result<Self, String> {
        let connection = Connection::open().ok_or("there's no X11 screen")?;
        let (window, part) = match target {
            Target::Everything => (None, None),
            Target::Part(area) => (None, Some(area)),
            Target::Window(id) => (Some(id), None),
        };
        let display = connection.display;
        let (mut first, mut second) = (0, 0);
        // SAFETY: these only ask what the server can do.
        let (pointer, shm, composite) = unsafe {
            let fixes = Fixes::get().filter(|f| {
                shown != Pointer::Hidden && (f.here)(display, &raw mut first, &raw mut second) != 0
            });
            if let Some(fixes) = fixes {
                // It answers nothing before it knows which version is meant.
                (first, second) = (4, 0);
                (fixes.version)(display, &raw mut first, &raw mut second);
            }
            let shm = Shm::get().filter(|s| (s.here)(display) != 0);
            let here = |c: &&Composite| (c.here)(display, &raw mut first, &raw mut second) != 0;
            (fixes, shm, window.and_then(|_| Composite::get()).filter(here))
        };
        let window = match window {
            Some(own) => Some((connection.outermost(own).ok_or("the window is gone")?, own)),
            None => None,
        };
        let covered = composite.zip(window).map(|(composite, (outer, _))| {
            // SAFETY: has the server draw the window into memory of its own,
            // as it does anyway where there's a compositor.
            unsafe { (composite.redirect)(display, outer, 0) };
            Covered { composite, pixmap: 0 }
        });
        let images = [const { None }; 2];
        Ok(Self {
            connection,
            window,
            part,
            pointer,
            clicks: (shown == Pointer::Clicking).then(Clicks::default),
            covered,
            shm,
            shm_works: false,
            unchanged: 0,
            images,
            copied: [None; 2],
            made_for: (0, 0, 0),
        })
    }

    /// The size of what's read.
    pub(crate) fn size(&self) -> Option<(u32, u32)> {
        let shown = self.place()?.shown;
        Some((shown.width, shown.height))
    }

    /// Where it is on the desktop, unless it's a window.
    pub(crate) fn ground(&self) -> Option<Area> {
        let Place { origin: (x, y), shown, .. } = self.window.is_none().then(|| self.place())??;
        Some(Area { x: x.try_into().ok()?, y: y.try_into().ok()?, ..shown })
    }

    /// What to read now.
    fn place(&self) -> Option<Place> {
        let Some((outer, own)) = self.window else {
            let mut at = self.connection.attributes(self.connection.root)?;
            let screen = Area::whole(at.width as u32, at.height as u32);
            let area = self.part.map_or(Some(screen), |part| part.within(screen))?;
            (at.width, at.height) = (area.width as c_int, area.height as c_int);
            let origin = (area.x as c_int, area.y as c_int);
            return Some(Place { at, origin, shown: Area::whole(area.width, area.height) });
        };
        let at = self.connection.attributes(outer)?;
        let shown = self.connection.visible(own, outer, (at.width as u32, at.height as u32));
        let origin = (at.x + at.border_width, at.y + at.border_width);
        Some(Place { at, origin, shown })
    }

    /// Looks at the screen, and lets `see` have the picture if it changed.
    pub(crate) fn look(&mut self, at_us: u64, see: impl FnOnce(Picture<'_>)) -> Look {
        let Some(Place { at, origin, shown }) = self.place() else { return Look::Failed };
        if self.window.is_some() && at.map_state != api::IS_VIEWABLE {
            // It gets another pixmap when it's shown again.
            self.forget_pixmap();
            return Look::Same;
        }
        let made_for = (at.width, at.height, at.depth);
        if self.made_for != made_for {
            self.let_go();
            self.made_for = made_for;
        }
        let Some((drawable, from)) = self.drawable(&at, origin) else { return Look::Same };
        let Some(image) = self.read(drawable, from, &at) else {
            // The window may just have changed its size.
            self.let_go();
            return Look::Failed;
        };
        // SAFETY: Xlib made the image, and only this has it.
        let Some(Layout { order, stride, deep }) = (unsafe { layout(&*image) }) else {
            return Look::Failed;
        };
        // SAFETY: an image has `height` rows of `stride` bytes.
        let bytes =
            unsafe { std::slice::from_raw_parts_mut((*image).data, stride * (*image).height as usize) };
        if deep {
            eight_bits(bytes);
        }
        self.draw_pointer(Canvas { bytes, stride, order, across: at.width as usize }, origin, at_us);
        let before = self.before(stride, (at.width, at.height));
        if before.is_some_and(|before| before == &*bytes) {
            self.unchanged += 1;
            // It may have been away for a moment nobody saw.
            if self.unchanged.is_multiple_of(ASK_AGAIN) {
                self.forget_pixmap();
            }
            return Look::Same;
        }
        self.unchanged = 0;
        see(Picture { bytes, stride, order, shown, at_us });
        self.images.swap(0, 1);
        self.copied.swap(0, 1);
        Look::New
    }

    /// The picture before this one, if it's of the same size.
    fn before(&self, stride: usize, (width, height): (c_int, c_int)) -> Option<&[u8]> {
        let image = self.images[1].as_ref().map(|s| s.image).or(self.copied[1])?;
        // SAFETY: as for the picture after it, and nothing draws into it now.
        unsafe {
            let same = (*image).width == width
                && (*image).height == height
                && (*image).bytes_per_line == stride as c_int;
            same.then(|| std::slice::from_raw_parts((*image).data, stride * height as usize))
        }
    }

    /// Whether it's a window that's read, also where others cover it.
    pub(crate) fn sees_covered(&self) -> bool {
        self.covered.is_some()
    }

    /// Where the pixels are: the window's own pixmap, or its place on the
    /// screen, whatever may be in front of it there. Nothing while a part of
    /// it is outside.
    fn drawable(&mut self, at: &XWindowAttributes, origin: (c_int, c_int)) -> Option<(Xid, (c_int, c_int))> {
        let root = self.connection.root;
        let Some((window, _)) = self.window else { return Some((root, origin)) };
        if let Some(covered) = &mut self.covered {
            if covered.pixmap == 0 {
                // SAFETY: a number, which is no pixmap if that didn't work.
                covered.pixmap = unsafe { (covered.composite.pixmap)(self.connection.display, window) };
            }
            return Some((covered.pixmap, (at.border_width, at.border_width)));
        }
        let screen = self.connection.attributes(root)?;
        let (x, y) = origin;
        let inside = x >= 0 && y >= 0 && x + at.width <= screen.width && y + at.height <= screen.height;
        inside.then_some((root, origin))
    }

    fn read(&mut self, drawable: Xid, (x, y): (c_int, c_int), at: &XWindowAttributes) -> Option<*mut XImage> {
        let Connection { xlib, display, .. } = self.connection;
        if let Some(shm) = self.shm {
            if self.images[0].is_none() {
                self.images[0] = Shared::new(xlib, shm, display, at);
            }
            if let Some(shared) = &self.images[0] {
                // SAFETY: the image is as large as what's read into it, or
                // the server refuses.
                if unsafe { (shm.get)(display, drawable, shared.image, x, y, api::ALL_PLANES) } != 0 {
                    self.shm_works = true;
                    return Some(shared.image);
                }
            }
            if self.shm_works {
                return None;
            }
            // It never worked: the server may be on another computer.
            self.forget(0);
            self.shm = None;
        }
        self.forget(0);
        // SAFETY: Xlib makes the image, or gives null.
        let image = unsafe {
            let size = (at.width as u32, at.height as u32);
            (xlib.get_image)(display, drawable, x, y, size.0, size.1, api::ALL_PLANES, api::Z_PIXMAP)
        };
        if image.is_null() {
            return None;
        }
        self.copied[0] = Some(image);
        Some(image)
    }

    /// Whether a button of the mouse is down.
    fn is_clicking(&self) -> bool {
        let Connection { xlib, display, root } = self.connection;
        let ((mut on, mut under), mut at, mut keys) = ((0, 0), [0; 4], 0);
        let [x, y, own_x, own_y] = &mut at;
        // SAFETY: Xlib fills these in.
        unsafe {
            (xlib.pointer)(display, root, &raw mut on, &raw mut under, x, y, own_x, own_y, &raw mut keys)
        };
        keys & api::BUTTONS != 0
    }

    fn draw_pointer(&mut self, canvas: Canvas<'_>, origin: (c_int, c_int), at_us: u64) {
        let Some(fixes) = self.pointer else { return };
        let down = self.clicks.is_some() && self.is_clicking();
        // SAFETY: Xlib gives an image with all its pixels, or null.
        unsafe {
            let cursor = (fixes.cursor)(self.connection.display);
            if cursor.is_null() {
                return;
            }
            {
                let cursor = &*cursor;
                let size = (usize::from(cursor.width), usize::from(cursor.height));
                let pixels = std::slice::from_raw_parts(cursor.pixels, size.0 * size.1);
                let x = i32::from(cursor.x) - i32::from(cursor.hot_x) - origin.0;
                let y = i32::from(cursor.y) - i32::from(cursor.hot_y) - origin.1;
                let Canvas { bytes, stride, order, across } = canvas;
                if let Some(clicks) = &mut self.clicks {
                    clicks.seen((i32::from(cursor.x), i32::from(cursor.y)), down, at_us);
                    // The desktop's own idea of what can be seen well.
                    let radius = size.0.max(size.1).clamp(24, 128) as f32 * 0.75;
                    clicks.draw(Canvas { bytes: &mut *bytes, stride, order, across }, origin, radius, at_us);
                }
                blend(bytes, stride, order, pixels, size, (x, y), across);
            }
            (self.connection.xlib.free)(cursor.cast());
        }
    }

    fn forget(&mut self, i: usize) {
        let Connection { xlib, display, .. } = self.connection;
        if let (Some(shared), Some(shm)) = (self.images[i].take(), self.shm) {
            shared.let_go(xlib, shm, display);
        }
        if let Some(image) = self.copied[i].take() {
            destroy(image);
        }
    }

    /// Everything made for one size.
    fn let_go(&mut self) {
        self.forget(0);
        self.forget(1);
        self.forget_pixmap();
        self.made_for = (0, 0, 0);
    }

    fn forget_pixmap(&mut self) {
        if let Some(covered) = &mut self.covered
            && covered.pixmap != 0
        {
            // SAFETY: it's ours, and not used again.
            unsafe { (self.connection.xlib.free_pixmap)(self.connection.display, covered.pixmap) };
            covered.pixmap = 0;
        }
    }
}

impl Drop for X11Screen {
    fn drop(&mut self) {
        self.let_go();
        if let (Some(covered), Some((outer, _))) = (&self.covered, self.window) {
            // SAFETY: undoes what `open` did.
            unsafe { (covered.composite.unredirect)(self.connection.display, outer, 0) };
        }
    }
}

impl Shared {
    fn new(xlib: &Xlib, shm: &Shm, display: *mut Display, at: &XWindowAttributes) -> Option<Self> {
        let mut info = Box::new(ShmInfo { segment: 0, id: -1, address: ptr::null_mut(), read_only: 0 });
        // SAFETY: an image without memory, then a piece of shared memory as
        // large as it wants, which goes away with the last who has it.
        unsafe {
            let size = (at.width as u32, at.height as u32);
            let image = (shm.create)(
                display,
                at.visual,
                at.depth as u32,
                api::Z_PIXMAP,
                ptr::null_mut(),
                &raw mut *info,
                size.0,
                size.1,
            );
            if image.is_null() {
                return None;
            }
            let length = (*image).bytes_per_line.max(0) as usize * size.1 as usize;
            info.id = libc::shmget(libc::IPC_PRIVATE, length, libc::IPC_CREAT | 0o600);
            let address = if info.id < 0 { libc::MAP_FAILED } else { libc::shmat(info.id, ptr::null(), 0) };
            if address == libc::MAP_FAILED {
                if info.id >= 0 {
                    libc::shmctl(info.id, libc::IPC_RMID, ptr::null_mut());
                }
                destroy(image);
                return None;
            }
            info.address = address.cast();
            (*image).data = address.cast();
            (shm.attach)(display, &raw mut *info);
            (xlib.sync)(display, 0);
            libc::shmctl(info.id, libc::IPC_RMID, ptr::null_mut());
            Some(Self { image, info })
        }
    }

    fn let_go(mut self, xlib: &Xlib, shm: &Shm, display: *mut Display) {
        // SAFETY: the server lets go before the memory does.
        unsafe {
            (shm.detach)(display, &raw mut *self.info);
            (xlib.sync)(display, 0);
            (*self.image).data = ptr::null_mut();
            destroy(self.image);
            libc::shmdt(self.info.address.cast::<c_void>());
        }
    }
}

/// Puts an image away as Xlib says it's to be done.
fn destroy(image: *mut XImage) {
    // SAFETY: Xlib made it, and nobody uses it again.
    unsafe {
        if let Some(destroy) = (*image).f.destroy_image {
            destroy(image);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Layout {
    order: Order,
    /// Bytes from one row to the next.
    stride: usize,
    /// Ten bits a colour, for [`eight_bits`].
    deep: bool,
}

/// How a picture's four bytes a pixel are laid out, if it has them.
fn layout(image: &XImage) -> Option<Layout> {
    let stride = usize::try_from(image.bytes_per_line).ok()?;
    let sound = image.bits_per_pixel == 32
        && !image.data.is_null()
        && image.width > 0
        && image.height > 0
        && stride >= image.width as usize * 4;
    // A copied window doesn't say where red is: it's where it always is.
    let deep = image.depth == 30;
    let red_first = match image.red_mask {
        0 => false,
        0xff_0000 if !deep => false,
        0xff if !deep => true,
        0x3ff0_0000 if deep => false,
        0x3ff if deep => true,
        _ => return None,
    };
    if deep && image.byte_order != 0 {
        return None;
    }
    let order = match (image.byte_order == 0, red_first) {
        (true, false) => Order::Bgrx,
        (true, true) => Order::Rgbx,
        (false, false) => Order::Xrgb,
        (false, true) => Order::Xbgr,
    };
    sound.then_some(Layout { order, stride, deep })
}

/// Makes eight bits of each colour's ten, in the same order.
fn eight_bits(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        let all = u32::from_le_bytes(*pixel);
        *pixel = [all >> 2, all >> 12, all >> 22, 255].map(|colour| colour as u8);
    }
}

/// Draws the pointer, whose colours are already multiplied by its alpha.
fn blend(
    bytes: &mut [u8],
    stride: usize,
    order: Order,
    pixels: &[c_ulong],
    (width, height): (usize, usize),
    (x, y): (i32, i32),
    across: usize,
) {
    let [red, green, blue] = order.places();
    let rows = bytes.len() / stride;
    for (row, pixels) in pixels.chunks_exact(width.max(1)).take(height).enumerate() {
        let Some(row) = usize::try_from(y + row as i32).ok().filter(|row| *row < rows) else { continue };
        for (column, pixel) in pixels.iter().enumerate() {
            let Some(column) = usize::try_from(x + column as i32).ok().filter(|c| *c < across) else {
                continue;
            };
            let [b, g, r, alpha, ..] = pixel.to_le_bytes();
            let at = row * stride + column * 4;
            for (place, colour) in [(red, r), (green, g), (blue, b)] {
                let below = u32::from(bytes[at + place]) * (255 - u32::from(alpha));
                bytes[at + place] = colour.saturating_add(((below + 127) / 255) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shadow_isnt_part_of_the_window() {
        let area = |x, y, width, height| Area { x, y, width, height };
        assert_eq!(without(area(0, 0, 100, 80), [10, 20, 5, 15]), Some(area(10, 5, 70, 60)));
        assert_eq!(without(area(4, 30, 100, 80), [10, 20, 5, 15]), Some(area(14, 35, 70, 60)), "in a frame");
        assert_eq!(without(area(0, 0, 100, 80), [0; 4]), None, "no shadow");
        assert_eq!(without(area(0, 0, 100, 80), [50, 50, 0, 0]), None, "nothing would be left");
        assert_eq!(without(area(0, 0, 100, 80), [c_ulong::MAX, 1, 0, 0]), None);
    }

    #[test]
    fn ten_bits_a_colour_become_eight() {
        // SAFETY: numbers and pointers, all of which may be zero.
        let mut image: XImage = unsafe { std::mem::zeroed() };
        let mut pixels = (0x3ff << 20 | 0x200 << 10 | 0x3_u32).to_le_bytes();
        (image.width, image.height, image.depth) = (1, 1, 30);
        (image.bits_per_pixel, image.bytes_per_line, image.data) = (32, 4, pixels.as_mut_ptr());
        for (mask, order) in [(0x3ff0_0000, Order::Bgrx), (0, Order::Bgrx), (0x3ff, Order::Rgbx)] {
            image.red_mask = mask;
            assert_eq!(layout(&image), Some(Layout { order, stride: 4, deep: true }));
        }
        image.red_mask = 0xff_0000;
        assert_eq!(layout(&image), None);
        image.depth = 24;
        assert_eq!(layout(&image), Some(Layout { order: Order::Bgrx, stride: 4, deep: false }));
        eight_bits(&mut pixels);
        assert_eq!(pixels, [0, 0x80, 0xff, 255]);
    }

    #[test]
    fn the_pointer_is_drawn_where_it_is() {
        // 3 x 2: solid red, half black, nothing; then solid white.
        let pixels = [0xffff_0000, 0x8000_0000, 0, 0xffff_ffff, 0xffff_ffff, 0xffff_ffff];
        let mut picture = vec![200; 4 * 4 * 3];
        blend(&mut picture, 16, Order::Bgrx, &pixels, (3, 2), (1, 1), 4);
        let pixel = |x: usize, y: usize| [0, 1, 2].map(|c| picture[y * 16 + x * 4 + c]);
        assert_eq!(pixel(1, 1), [0, 0, 255]);
        assert_eq!(pixel(2, 1), [100, 100, 100]);
        assert_eq!(pixel(3, 1), [200, 200, 200]);
        assert_eq!(pixel(1, 2), [255, 255, 255]);
        assert_eq!(pixel(0, 1), [200, 200, 200]);
        // Half outside, on every side.
        for at in [(-2, -1), (3, 2), (-50, 0), (0, 50), (i32::from(i16::MAX), 0)] {
            blend(&mut picture, 16, Order::Rgbx, &pixels, (3, 2), at, 4);
        }
        blend(&mut picture, 16, Order::Rgbx, &[], (0, 0), (0, 0), 4);
    }
}
