// SPDX-License-Identifier: GPL-3.0-or-later
//! X11's XTest extension, and its keysyms.

use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_ulong, c_void},
    sync::{Mutex, OnceLock},
};

/// Converts a Unicode character to its X11 keysym (`XK_*` or `0x0100_0000 | codepoint`).
pub(crate) fn char_to_x11_keysym(ch: char) -> u32 {
    match ch {
        '\n' => 0xff0d,     // XK_Return
        '\t' => 0xff09,     // XK_Tab
        '\u{08}' => 0xff08, // XK_BackSpace
        '\u{1b}' => 0xff1b, // XK_Escape
        ' '..='~' | '\u{a0}'..='\u{ff}' => ch as u32,
        c => 0x0100_0000 | (c as u32),
    }
}

// ---- X11 `libX11.so.6` + `libXtst.so.6` (`XTest`) backend ----
pub(super) struct X11TestApi {
    _x11_lib: *mut c_void,
    _xtst_lib: *mut c_void,
    open_display: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    flush: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) string_to_keysym: unsafe extern "C" fn(*const c_char) -> c_ulong,
    pub(super) keysym_to_keycode: unsafe extern "C" fn(*mut c_void, c_ulong) -> u8,
    pub(super) keycode_to_keysym: Option<unsafe extern "C" fn(*mut c_void, u8, c_int) -> c_ulong>,
    query_extension:
        unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int, *mut c_int, *mut c_int) -> c_int,
    pub(super) fake_motion: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_ulong) -> c_int,
    pub(super) fake_relative_motion: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_ulong) -> c_int,
    pub(super) fake_button: unsafe extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int,
    pub(super) fake_key: unsafe extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int,
}

// SAFETY: Function pointers loaded from libX11.so.6 and libXtst.so.6 are process-wide.
unsafe impl Send for X11TestApi {}
unsafe impl Sync for X11TestApi {}

struct X11Display(*mut c_void);

// SAFETY: Access to the Display pointer is serialized through a Mutex.
unsafe impl Send for X11Display {}

unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let raw = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if raw.is_null() {
        return None;
    }
    Some(unsafe { std::mem::transmute_copy(&raw) })
}

pub(super) fn x11_test_api() -> Option<&'static X11TestApi> {
    static API: OnceLock<Option<X11TestApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let x11_lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if x11_lib.is_null() {
            return None;
        }
        let xtst_lib = libc::dlopen(c"libXtst.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if xtst_lib.is_null() {
            let _ = libc::dlclose(x11_lib);
            return None;
        }
        let api = X11TestApi {
            _x11_lib: x11_lib,
            _xtst_lib: xtst_lib,
            open_display: load_sym(x11_lib, c"XOpenDisplay")?,
            flush: load_sym(x11_lib, c"XFlush")?,
            string_to_keysym: load_sym(x11_lib, c"XStringToKeysym")?,
            keysym_to_keycode: load_sym(x11_lib, c"XKeysymToKeycode")?,
            keycode_to_keysym: load_sym(x11_lib, c"XKeycodeToKeysym"),
            query_extension: load_sym(xtst_lib, c"XTestQueryExtension")?,
            fake_motion: load_sym(xtst_lib, c"XTestFakeMotionEvent")?,
            fake_relative_motion: load_sym(xtst_lib, c"XTestFakeRelativeMotionEvent")?,
            fake_button: load_sym(xtst_lib, c"XTestFakeButtonEvent")?,
            fake_key: load_sym(xtst_lib, c"XTestFakeKeyEvent")?,
        };
        Some(api)
    })
    .as_ref()
}

pub(super) fn with_xtest<F: FnOnce(&X11TestApi, *mut c_void)>(f: F) -> bool {
    if std::env::var_os("DISPLAY").is_none() {
        return false;
    }
    let Some(api) = x11_test_api() else {
        return false;
    };
    static DISPLAY_CONN: OnceLock<Mutex<Option<X11Display>>> = OnceLock::new();
    let mutex = DISPLAY_CONN.get_or_init(|| Mutex::new(None));
    let mut guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        // SAFETY: XOpenDisplay(NULL) connects to $DISPLAY; XTestQueryExtension checks XTEST support.
        let dpy = unsafe { (api.open_display)(std::ptr::null()) };
        if dpy.is_null() {
            return false;
        }
        let mut ev = 0;
        let mut err = 0;
        let mut maj = 0;
        let mut min = 0;
        let ok = unsafe { (api.query_extension)(dpy, &mut ev, &mut err, &mut maj, &mut min) };
        if ok == 0 {
            return false;
        }
        *guard = Some(X11Display(dpy));
    }
    if let Some(X11Display(dpy)) = *guard {
        f(api, dpy);
        // SAFETY: dpy is a valid open X11 Display pointer protected by DISPLAY_CONN mutex.
        unsafe {
            let _ = (api.flush)(dpy);
        }
        true
    } else {
        false
    }
}
