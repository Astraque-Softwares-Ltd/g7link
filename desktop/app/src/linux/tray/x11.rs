// SPDX-License-Identifier: GPL-3.0-or-later
//! X11 calls about windows: which one is active, its title, and bringing one to the
//! front.

use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use super::windows::{is_g7link_title, is_numeric_window_id, window_id_map};

pub(super) type XErrorHandler =
    Option<unsafe extern "C" fn(*mut libc::c_void, *mut libc::c_void) -> libc::c_int>;

static X11_ERROR_LOCK: Mutex<()> = Mutex::new(());
static X11_HAD_ERROR: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn x11_ignore_bad_access(_dpy: *mut libc::c_void, _err: *mut libc::c_void) -> libc::c_int {
    X11_HAD_ERROR.store(true, Ordering::Release);
    0
}

#[repr(C)]
struct XWindowAttributes {
    x: libc::c_int,
    y: libc::c_int,
    width: libc::c_int,
    height: libc::c_int,
    border_width: libc::c_int,
    depth: libc::c_int,
    visual: *mut libc::c_void,
    root: libc::c_ulong,
    class: libc::c_int,
    bit_gravity: libc::c_int,
    win_gravity: libc::c_int,
    backing_store: libc::c_int,
    backing_planes: libc::c_ulong,
    backing_pixel: libc::c_ulong,
    save_under: libc::c_int,
    colormap: libc::c_ulong,
    map_installed: libc::c_int,
    map_state: libc::c_int,
    all_event_masks: libc::c_long,
    your_event_mask: libc::c_long,
    do_not_propagate_mask: libc::c_long,
    override_redirect: libc::c_int,
    screen: *mut libc::c_void,
    _pad: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    event_type: libc::c_int,
    serial: libc::c_ulong,
    send_event: libc::c_int,
    display: *mut libc::c_void,
    window: libc::c_ulong,
    message_type: libc::c_ulong,
    format: libc::c_int,
    data_l: [libc::c_long; 5],
}

struct X11Lib {
    x_open_display: unsafe extern "C" fn(*const libc::c_char) -> *mut libc::c_void,
    x_close_display: unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int,
    x_default_root_window: unsafe extern "C" fn(*mut libc::c_void) -> libc::c_ulong,
    x_intern_atom: unsafe extern "C" fn(*mut libc::c_void, *const libc::c_char, libc::c_int) -> libc::c_ulong,
    x_get_window_property: unsafe extern "C" fn(
        *mut libc::c_void,
        libc::c_ulong,
        libc::c_ulong,
        libc::c_long,
        libc::c_long,
        libc::c_int,
        libc::c_ulong,
        *mut libc::c_ulong,
        *mut libc::c_int,
        *mut libc::c_ulong,
        *mut libc::c_ulong,
        *mut *mut libc::c_uchar,
    ) -> libc::c_int,
    x_free: unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int,
    x_fetch_name:
        unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong, *mut *mut libc::c_char) -> libc::c_int,
    x_get_window_attributes:
        unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong, *mut XWindowAttributes) -> libc::c_int,
    x_send_event: unsafe extern "C" fn(
        *mut libc::c_void,
        libc::c_ulong,
        libc::c_int,
        libc::c_long,
        *mut XEvent,
    ) -> libc::c_int,
    x_set_input_focus:
        unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong, libc::c_int, libc::c_ulong) -> libc::c_int,
    x_raise_window: unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong) -> libc::c_int,
    x_sync: unsafe extern "C" fn(*mut libc::c_void, libc::c_int) -> libc::c_int,
    x_set_error_handler: unsafe extern "C" fn(XErrorHandler) -> XErrorHandler,
}

static X11_LIB: OnceLock<Option<X11Lib>> = OnceLock::new();

unsafe fn load_x11_sym<T>(lib: *mut libc::c_void, name: &std::ffi::CStr) -> Option<T> {
    let ptr = unsafe { libc::dlsym(lib, name.as_ptr()) };
    if ptr.is_null() { None } else { Some(unsafe { std::mem::transmute_copy(&ptr) }) }
}

fn x11_lib() -> Option<&'static X11Lib> {
    X11_LIB
        .get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if lib.is_null() {
                return None;
            }
            Some(X11Lib {
                x_open_display: load_x11_sym(lib, c"XOpenDisplay")?,
                x_close_display: load_x11_sym(lib, c"XCloseDisplay")?,
                x_default_root_window: load_x11_sym(lib, c"XDefaultRootWindow")?,
                x_intern_atom: load_x11_sym(lib, c"XInternAtom")?,
                x_get_window_property: load_x11_sym(lib, c"XGetWindowProperty")?,
                x_free: load_x11_sym(lib, c"XFree")?,
                x_fetch_name: load_x11_sym(lib, c"XFetchName")?,
                x_get_window_attributes: load_x11_sym(lib, c"XGetWindowAttributes")?,
                x_send_event: load_x11_sym(lib, c"XSendEvent")?,
                x_set_input_focus: load_x11_sym(lib, c"XSetInputFocus")?,
                x_raise_window: load_x11_sym(lib, c"XRaiseWindow")?,
                x_sync: load_x11_sym(lib, c"XSync")?,
                x_set_error_handler: load_x11_sym(lib, c"XSetErrorHandler")?,
            })
        })
        .as_ref()
}

/// Temporarily installs `x11_ignore_bad_access` around an X11 operation, flushes
/// errors with `XSync`, and immediately restores the previous error handler so
/// Qt's process-wide X11 error handler is never clobbered.
pub(super) unsafe fn with_x11_error_guard<R>(
    x_set_error_handler: unsafe extern "C" fn(XErrorHandler) -> XErrorHandler,
    x_sync: unsafe extern "C" fn(*mut libc::c_void, libc::c_int) -> libc::c_int,
    dpy: *mut libc::c_void,
    op: impl FnOnce() -> R,
) -> (R, bool) {
    let _guard = X11_ERROR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    X11_HAD_ERROR.store(false, Ordering::Release);
    let prev = unsafe { x_set_error_handler(Some(x11_ignore_bad_access)) };
    let out = op();
    let _ = unsafe { x_sync(dpy, 0) };
    let _ = unsafe { x_set_error_handler(prev) };
    let had_err = X11_HAD_ERROR.load(Ordering::Acquire);
    (out, had_err)
}

fn x11_window_title(x11: &X11Lib, dpy: *mut libc::c_void, win: libc::c_ulong) -> Option<String> {
    unsafe {
        let net_wm_name = (x11.x_intern_atom)(dpy, c"_NET_WM_NAME".as_ptr(), 0);
        if net_wm_name != 0 {
            let mut actual_type: libc::c_ulong = 0;
            let mut actual_format: libc::c_int = 0;
            let mut nitems: libc::c_ulong = 0;
            let mut bytes_after: libc::c_ulong = 0;
            let mut prop: *mut libc::c_uchar = std::ptr::null_mut();
            let status = (x11.x_get_window_property)(
                dpy,
                win,
                net_wm_name,
                0,
                1024,
                0,
                0, // AnyPropertyType
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut prop,
            );
            if status == 0 && !prop.is_null() {
                let text = if actual_format == 8 && nitems > 0 {
                    let slice = std::slice::from_raw_parts(prop, nitems as usize);
                    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                    Some(String::from_utf8_lossy(&slice[..end]).trim().to_owned())
                } else {
                    None
                };
                let _ = (x11.x_free)(prop.cast());
                if let Some(t) = text.filter(|s| !s.is_empty()) {
                    return Some(t);
                }
            }
        }

        let mut name_ptr: *mut libc::c_char = std::ptr::null_mut();
        if (x11.x_fetch_name)(dpy, win, &mut name_ptr) != 0 && !name_ptr.is_null() {
            let title = std::ffi::CStr::from_ptr(name_ptr).to_string_lossy().trim().to_owned();
            let _ = (x11.x_free)(name_ptr.cast());
            if !title.is_empty() {
                return Some(title);
            }
        }
        None
    }
}

pub(super) fn x11_query_active_window() -> Option<(isize, String)> {
    let x11 = x11_lib()?;
    unsafe {
        let dpy = (x11.x_open_display)(std::ptr::null());
        if dpy.is_null() {
            return None;
        }
        let root = (x11.x_default_root_window)(dpy);
        let net_active = (x11.x_intern_atom)(dpy, c"_NET_ACTIVE_WINDOW".as_ptr(), 0);
        let (res, had_err) = with_x11_error_guard(x11.x_set_error_handler, x11.x_sync, dpy, || {
            if net_active == 0 {
                return None;
            }
            let mut actual_type: libc::c_ulong = 0;
            let mut actual_format: libc::c_int = 0;
            let mut nitems: libc::c_ulong = 0;
            let mut bytes_after: libc::c_ulong = 0;
            let mut prop: *mut libc::c_uchar = std::ptr::null_mut();
            let status = (x11.x_get_window_property)(
                dpy,
                root,
                net_active,
                0,
                1,
                0,
                0, // AnyPropertyType
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut prop,
            );
            if status != 0 || prop.is_null() {
                return None;
            }
            let win = if actual_format == 32 && nitems >= 1 { *(prop as *const libc::c_ulong) } else { 0 };
            let _ = (x11.x_free)(prop.cast());
            if win == 0 {
                return None;
            }
            let title = x11_window_title(x11, dpy, win)?;
            Some((win, title))
        });
        let _ = (x11.x_close_display)(dpy);
        if had_err {
            return None;
        }
        let (win, title) = res?;
        if is_g7link_title(&title) {
            return None;
        }
        let xwin = win as isize;
        if xwin == 0 {
            return None;
        }
        if let Ok(mut map) = window_id_map().lock() {
            map.insert(xwin, format!("0x{win:x}"));
        }
        Some((xwin, title))
    }
}

pub(super) fn x11_is_window_alive_and_visible(xwin: isize) -> bool {
    if !is_numeric_window_id(xwin) {
        return false;
    }
    let Some(x11) = x11_lib() else {
        return false;
    };
    unsafe {
        let dpy = (x11.x_open_display)(std::ptr::null());
        if dpy.is_null() {
            return false;
        }
        const IS_VIEWABLE: libc::c_int = 2;
        let (viewable, had_err) = with_x11_error_guard(x11.x_set_error_handler, x11.x_sync, dpy, || {
            let mut attrs: XWindowAttributes = std::mem::zeroed();
            let status = (x11.x_get_window_attributes)(dpy, xwin as libc::c_ulong, &mut attrs);
            status != 0 && attrs.map_state == IS_VIEWABLE
        });
        let _ = (x11.x_close_display)(dpy);
        viewable && !had_err
    }
}

pub(super) fn x11_focus_window(xwin: isize) -> bool {
    if !is_numeric_window_id(xwin) {
        return false;
    }
    let Some(x11) = x11_lib() else {
        return false;
    };
    unsafe {
        let dpy = (x11.x_open_display)(std::ptr::null());
        if dpy.is_null() {
            return false;
        }
        let root = (x11.x_default_root_window)(dpy);
        let net_active = (x11.x_intern_atom)(dpy, c"_NET_ACTIVE_WINDOW".as_ptr(), 0);
        const IS_VIEWABLE: libc::c_int = 2;
        const CLIENT_MESSAGE: libc::c_int = 33;
        const REVERT_TO_POINTER_ROOT: libc::c_int = 1;
        const SUBSTRUCTURE_REDIRECT_MASK: libc::c_long = 1 << 20;
        const SUBSTRUCTURE_NOTIFY_MASK: libc::c_long = 1 << 19;

        let (ok, had_err) = with_x11_error_guard(x11.x_set_error_handler, x11.x_sync, dpy, || {
            let win = xwin as libc::c_ulong;
            let mut attrs: XWindowAttributes = std::mem::zeroed();
            if (x11.x_get_window_attributes)(dpy, win, &mut attrs) == 0 || attrs.map_state != IS_VIEWABLE {
                return false;
            }
            if net_active != 0 {
                let mut ev: XEvent = std::mem::zeroed();
                ev.xclient = XClientMessageEvent {
                    event_type: CLIENT_MESSAGE,
                    serial: 0,
                    send_event: 1,
                    display: dpy,
                    window: win,
                    message_type: net_active,
                    format: 32,
                    data_l: [2, 0, 0, 0, 0],
                };
                let _ = (x11.x_send_event)(
                    dpy,
                    root,
                    0,
                    SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
                    &mut ev,
                );
            }
            let _ = (x11.x_raise_window)(dpy, win);
            let _ = (x11.x_set_input_focus)(dpy, win, REVERT_TO_POINTER_ROOT, 0);
            true
        });
        let _ = (x11.x_close_display)(dpy);
        ok && !had_err
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XKeyEvent {
    pub(super) event_type: libc::c_int,
    serial: libc::c_ulong,
    send_event: libc::c_int,
    display: *mut libc::c_void,
    window: libc::c_ulong,
    root: libc::c_ulong,
    subwindow: libc::c_ulong,
    time: libc::c_ulong,
    x: libc::c_int,
    y: libc::c_int,
    x_root: libc::c_int,
    y_root: libc::c_int,
    pub(super) state: libc::c_uint,
    pub(super) keycode: libc::c_uint,
    same_screen: libc::c_int,
}

#[repr(C)]
pub(super) union XEvent {
    pub(super) event_type: libc::c_int,
    pub(super) xkey: XKeyEvent,
    xclient: XClientMessageEvent,
    pad: [libc::c_long; 24],
}
