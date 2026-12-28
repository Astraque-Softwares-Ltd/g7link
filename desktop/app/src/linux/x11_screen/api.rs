// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of Xlib and its extensions that reading the screen needs, found
//! when they're needed. Only Xlib itself has to be there.

use std::ffi::{CStr, c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};

use crate::sys::x11_layout::{self, XImage, XWindowAttributes};

pub(super) enum Display {}
pub(super) type Xid = c_ulong;

/// The left, middle and right button, among the keys that are down.
pub(super) const BUTTONS: c_uint = 0b111 << 8;
pub(super) const ALL_PLANES: c_ulong = !0;
pub(super) const Z_PIXMAP: c_int = 2;
pub(super) const IS_VIEWABLE: c_int = 2;

/// `XShmSegmentInfo`
#[repr(C)]
pub(super) struct ShmInfo {
    pub(super) segment: c_ulong,
    pub(super) id: c_int,
    pub(super) address: *mut c_char,
    pub(super) read_only: c_int,
}

/// `XFixesCursorImage`: a pixel is the low half of a long, its colours
/// already multiplied by how solid it is.
#[repr(C)]
pub(super) struct CursorImage {
    pub(super) x: i16,
    pub(super) y: i16,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) hot_x: u16,
    pub(super) hot_y: u16,
    pub(super) serial: c_ulong,
    pub(super) pixels: *const c_ulong,
    pub(super) atom: c_ulong,
    pub(super) name: *const c_char,
}

/// `XRRMonitorInfo`
#[repr(C)]
pub(super) struct Monitor {
    pub(super) name: c_ulong,
    pub(super) primary: c_int,
    pub(super) automatic: c_int,
    pub(super) outputs: c_int,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) width: c_int,
    pub(super) height: c_int,
    pub(super) width_mm: c_int,
    pub(super) height_mm: c_int,
    pub(super) output: *mut c_ulong,
}

/// `XEvent`, whichever it is.
#[repr(C)]
pub(super) struct Event([c_ulong; 24]);

/// `XGenericEventCookie`
#[repr(C)]
pub(super) struct EventCookie {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) sent: c_int,
    pub(super) display: *mut Display,
    pub(super) extension: c_int,
    pub(super) what: c_int,
    pub(super) cookie: c_uint,
    pub(super) data: *mut c_void,
}

/// The beginning of `XIRawEvent`.
#[repr(C)]
pub(super) struct RawEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) sent: c_int,
    pub(super) display: *mut Display,
    pub(super) extension: c_int,
    pub(super) what: c_int,
    pub(super) time: c_ulong,
    pub(super) device: c_int,
    pub(super) source: c_int,
    /// Which button.
    pub(super) detail: c_int,
}

/// `XIEventMask`
#[repr(C)]
pub(super) struct EventMask {
    pub(super) device: c_int,
    pub(super) length: c_int,
    pub(super) bits: *mut c_uchar,
}

pub(super) const GENERIC_EVENT: c_int = 35;
/// `XI_RawButtonPress`
pub(super) const RAW_BUTTON_PRESS: c_int = 15;
/// `XIAllMasterDevices`: each press counts once.
pub(super) const ALL_MASTERS: c_int = 1;

type OnError = unsafe extern "C" fn(*mut Display, *mut c_void) -> c_int;

macro_rules! library {
    ($api:ident from $library:literal: $($name:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub(super) struct $api { $(pub(super) $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }

        impl $api {
            pub(super) fn get() -> Option<&'static Self> {
                static API: std::sync::OnceLock<Option<$api>> = std::sync::OnceLock::new();
                API.get_or_init(|| {
                    // SAFETY: opening a library by name and looking its symbols
                    // up; each has the type its header gives it.
                    unsafe {
                        let library = libc::dlopen($library.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                        if library.is_null() {
                            return None;
                        }
                        Some(Self { $($name: symbol(library, $symbol)?,)* })
                    }
                })
                .as_ref()
            }
        }
    };
}

pub(super) use library;

/// # Safety
/// `T` must be a pointer to a function of the type `name` has.
pub(super) unsafe fn symbol<T: Copy>(library: *mut c_void, name: &CStr) -> Option<T> {
    const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
    // SAFETY: the library stays open, and `T` is as large as a pointer.
    unsafe {
        let found = libc::dlsym(library, name.as_ptr());
        (!found.is_null()).then(|| std::mem::transmute_copy(&found))
    }
}

library! { Xlib from c"libX11.so.6":
    open_display = c"XOpenDisplay": fn(*const c_char) -> *mut Display;
    close_display = c"XCloseDisplay": fn(*mut Display) -> c_int;
    root = c"XDefaultRootWindow": fn(*mut Display) -> Xid;
    attributes = c"XGetWindowAttributes": fn(*mut Display, Xid, *mut XWindowAttributes) -> c_int;
    get_image = c"XGetImage": fn(*mut Display, Xid, c_int, c_int, c_uint, c_uint, c_ulong, c_int) -> *mut XImage;
    translate = c"XTranslateCoordinates": fn(
        *mut Display, Xid, Xid, c_int, c_int, *mut c_int, *mut c_int, *mut Xid
    ) -> c_int;
    pointer = c"XQueryPointer": fn(
        *mut Display, Xid, *mut Xid, *mut Xid, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint
    ) -> c_int;
    query_tree = c"XQueryTree": fn(*mut Display, Xid, *mut Xid, *mut Xid, *mut *mut Xid, *mut c_uint) -> c_int;
    atom = c"XInternAtom": fn(*mut Display, *const c_char, c_int) -> c_ulong;
    property = c"XGetWindowProperty": fn(
        *mut Display, Xid, c_ulong, c_long, c_long, c_int, c_ulong,
        *mut c_ulong, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar
    ) -> c_int;
    atom_name = c"XGetAtomName": fn(*mut Display, c_ulong) -> *mut c_char;
    free_pixmap = c"XFreePixmap": fn(*mut Display, Xid) -> c_int;
    free = c"XFree": fn(*mut c_void) -> c_int;
    default_screen = c"XDefaultScreen": fn(*mut Display) -> c_int;
    selection_owner = c"XGetSelectionOwner": fn(*mut Display, c_ulong) -> Xid;
    sync = c"XSync": fn(*mut Display, c_int) -> c_int;
    extension = c"XQueryExtension": fn(*mut Display, *const c_char, *mut c_int, *mut c_int, *mut c_int) -> c_int;
    pending = c"XPending": fn(*mut Display) -> c_int;
    next_event = c"XNextEvent": fn(*mut Display, *mut Event) -> c_int;
    event_data = c"XGetEventData": fn(*mut Display, *mut EventCookie) -> c_int;
    free_event_data = c"XFreeEventData": fn(*mut Display, *mut EventCookie);
    set_error_handler = c"XSetErrorHandler": fn(Option<OnError>) -> Option<OnError>;
}

library! { Shm from c"libXext.so.6":
    here = c"XShmQueryExtension": fn(*mut Display) -> c_int;
    create = c"XShmCreateImage": fn(
        *mut Display, *mut c_void, c_uint, c_int, *mut c_char, *mut ShmInfo, c_uint, c_uint
    ) -> *mut XImage;
    attach = c"XShmAttach": fn(*mut Display, *mut ShmInfo) -> c_int;
    detach = c"XShmDetach": fn(*mut Display, *mut ShmInfo) -> c_int;
    get = c"XShmGetImage": fn(*mut Display, Xid, *mut XImage, c_int, c_int, c_ulong) -> c_int;
}

library! { Fixes from c"libXfixes.so.3":
    here = c"XFixesQueryExtension": fn(*mut Display, *mut c_int, *mut c_int) -> c_int;
    version = c"XFixesQueryVersion": fn(*mut Display, *mut c_int, *mut c_int) -> c_int;
    cursor = c"XFixesGetCursorImage": fn(*mut Display) -> *mut CursorImage;
}

library! { Input from c"libXi.so.6":
    version = c"XIQueryVersion": fn(*mut Display, *mut c_int, *mut c_int) -> c_int;
    select = c"XISelectEvents": fn(*mut Display, Xid, *mut EventMask, c_int) -> c_int;
}

library! { Composite from c"libXcomposite.so.1":
    here = c"XCompositeQueryExtension": fn(*mut Display, *mut c_int, *mut c_int) -> c_int;
    redirect = c"XCompositeRedirectWindow": fn(*mut Display, Xid, c_int);
    unredirect = c"XCompositeUnredirectWindow": fn(*mut Display, Xid, c_int);
    pixmap = c"XCompositeNameWindowPixmap": fn(*mut Display, Xid) -> Xid;
}

library! { Randr from c"libXrandr.so.2":
    here = c"XRRQueryExtension": fn(*mut Display, *mut c_int, *mut c_int) -> c_int;
    monitors = c"XRRGetMonitors": fn(*mut Display, Xid, c_int, *mut c_int) -> *mut Monitor;
    free_monitors = c"XRRFreeMonitors": fn(*mut Monitor);
}

unsafe extern "C" fn ignore(_: *mut Display, _: *mut c_void) -> c_int {
    0
}

/// Windows go away at any moment. Xlib would end the whole app over it.
pub(super) fn ignore_errors(xlib: &Xlib) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let _changing = x11_layout::ERROR_HANDLER.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: it's for the whole process, and does nothing.
    ONCE.call_once(|| unsafe {
        (xlib.set_error_handler)(Some(ignore));
    });
}
