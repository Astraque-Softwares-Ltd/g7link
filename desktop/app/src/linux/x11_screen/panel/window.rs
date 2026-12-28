// SPDX-License-Identifier: GPL-3.0-or-later
//! What of Xlib a window needs that nobody but the app itself looks after.

use std::{
    ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::sys::x11_layout::XImage;

use super::super::api::{Display, Xid, library, symbol};

/// `XSetWindowAttributes`
#[repr(C)]
pub(super) struct Wanted {
    pub(super) background_pixmap: Xid,
    pub(super) background: c_ulong,
    pub(super) border_pixmap: Xid,
    pub(super) border: c_ulong,
    pub(super) bit_gravity: c_int,
    pub(super) window_gravity: c_int,
    pub(super) backing_store: c_int,
    pub(super) backing_planes: c_ulong,
    pub(super) backing_pixel: c_ulong,
    pub(super) save_under: c_int,
    pub(super) events: c_long,
    pub(super) not_propagated: c_long,
    pub(super) unmanaged: c_int,
    pub(super) colors: Xid,
    pub(super) cursor: Xid,
}

/// Its background, border, events, colours, and that the desktop leaves it
/// alone.
pub(super) const WANTED: c_ulong = 1 << 1 | 1 << 3 | 1 << 9 | 1 << 11 | 1 << 13;
/// Being seen, and being covered.
pub(super) const EVENTS: c_long = 1 << 15 | 1 << 16;
pub(super) const INPUT_OUTPUT: c_uint = 1;
/// The events of a window that nobody sees: buttons down and up, the pointer
/// coming, going and moving.
pub(super) const WANTED_OVER: c_ulong = 1 << 11;
pub(super) const EVENTS_OVER: c_long = 1 << 2 | 1 << 3 | 1 << 4 | 1 << 5 | 1 << 6;
pub(super) const INPUT_ONLY: c_uint = 2;
pub(super) const TRUE_COLOR: c_int = 4;
pub(super) const ATOM: c_ulong = 4;

pub(super) const PRESS: c_int = 4;
pub(super) const RELEASE: c_int = 5;
pub(super) const MOVE: c_int = 6;
pub(super) const ENTER: c_int = 7;
pub(super) const LEAVE: c_int = 8;
pub(super) const EXPOSE: c_int = 12;
pub(super) const SEEN: c_int = 15;
pub(super) const LEFT: c_uint = 1;

/// `XVisualInfo`
#[repr(C)]
pub(super) struct VisualInfo {
    pub(super) visual: *mut c_void,
    pub(super) id: c_ulong,
    pub(super) screen: c_int,
    pub(super) depth: c_int,
    pub(super) class: c_int,
    pub(super) red: c_ulong,
    pub(super) green: c_ulong,
    pub(super) blue: c_ulong,
    pub(super) colors: c_int,
    pub(super) bits: c_int,
}

/// The beginning of every event about a window.
#[repr(C)]
pub(super) struct AnyEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) sent: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Xid,
}

/// `XVisibilityEvent`
#[repr(C)]
pub(super) struct SeenEvent {
    pub(super) any: AnyEvent,
    /// 0 if all of it is seen.
    pub(super) state: c_int,
}

/// `XButtonEvent`, and the beginning of the others about the pointer.
#[repr(C)]
pub(super) struct PointerEvent {
    pub(super) any: AnyEvent,
    pub(super) root: Xid,
    pub(super) child: Xid,
    pub(super) time: c_ulong,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) root_x: c_int,
    pub(super) root_y: c_int,
    pub(super) state: c_uint,
    pub(super) button: c_uint,
}

library! { Windows from c"libX11.so.6":
    create = c"XCreateWindow": fn(
        *mut Display, Xid, c_int, c_int, c_uint, c_uint, c_uint, c_int, c_uint, *mut c_void, c_ulong, *mut Wanted
    ) -> Xid;
    destroy = c"XDestroyWindow": fn(*mut Display, Xid) -> c_int;
    show = c"XMapRaised": fn(*mut Display, Xid) -> c_int;
    raise = c"XRaiseWindow": fn(*mut Display, Xid) -> c_int;
    place = c"XMoveResizeWindow": fn(*mut Display, Xid, c_int, c_int, c_uint, c_uint) -> c_int;
    visual = c"XMatchVisualInfo": fn(*mut Display, c_int, c_int, c_int, *mut VisualInfo) -> c_int;
    colors = c"XCreateColormap": fn(*mut Display, Xid, *mut c_void, c_int) -> Xid;
    free_colors = c"XFreeColormap": fn(*mut Display, Xid) -> c_int;
    pen = c"XCreateGC": fn(*mut Display, Xid, c_ulong, *mut c_void) -> *mut c_void;
    free_pen = c"XFreeGC": fn(*mut Display, *mut c_void) -> c_int;
    image = c"XCreateImage": fn(
        *mut Display, *mut c_void, c_uint, c_int, c_int, *mut c_char, c_uint, c_uint, c_int, c_int
    ) -> *mut XImage;
    put_image = c"XPutImage": fn(
        *mut Display, Xid, *mut c_void, *mut XImage, c_int, c_int, c_int, c_int, c_uint, c_uint
    ) -> c_int;
    page = c"XCreatePixmap": fn(*mut Display, Xid, c_uint, c_uint, c_uint) -> Xid;
    free_page = c"XFreePixmap": fn(*mut Display, Xid) -> c_int;
    copy = c"XCopyArea": fn(
        *mut Display, Xid, Xid, *mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_int
    ) -> c_int;
    name = c"XStoreName": fn(*mut Display, Xid, *const c_char) -> c_int;
    change = c"XChangeProperty": fn(
        *mut Display, Xid, c_ulong, c_ulong, c_int, c_int, *const c_void, c_int
    ) -> c_int;
    socket = c"XConnectionNumber": fn(*mut Display) -> c_int;
    resources = c"XResourceManagerString": fn(*mut Display) -> *const c_char;
}

type OnLost = unsafe extern "C" fn(*mut Display, *mut c_void);

library! { Lost from c"libX11.so.6":
    tell = c"XSetIOErrorExitHandler": fn(*mut Display, Option<OnLost>, *mut c_void);
}

/// The server is gone. Without this the whole app would go with it.
pub(super) unsafe extern "C" fn lost(_: *mut Display, gone: *mut c_void) {
    // SAFETY: it's what `Shown::open` gave, which outlives the connection.
    unsafe { &*gone.cast::<AtomicBool>() }.store(true, Ordering::Release);
}
