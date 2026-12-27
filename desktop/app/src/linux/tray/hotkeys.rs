// SPDX-License-Identifier: GPL-3.0-or-later
//! The global hotkeys: read from Settings, and grabbed on X11.

use std::{
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use super::{
    SharedHandler, TrayEvent, has_x11_display, shortcuts,
    windows::record_foreground_window,
    x11::{XErrorHandler, XEvent, with_x11_error_guard},
};

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// The shortcuts that work anywhere, as the user wrote them. An empty one is off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hotkeys {
    pub photo: String,
    pub scan: String,
    pub palette: String,
    pub shelf: String,
    /// Records the screen, or stops recording it.
    pub record: String,
    /// Pauses the recording, or goes on with it.
    pub record_pause: String,
    /// Switches its microphone off or on.
    pub record_mute: String,
    /// Shows its camera in the next way.
    pub record_camera: String,
    /// Draws on the screen, or no longer.
    pub record_draw: String,
}

pub(super) static HOTKEY_SPECS: Mutex<Hotkeys> = Mutex::new(Hotkeys {
    photo: String::new(),
    scan: String::new(),
    palette: String::new(),
    shelf: String::new(),
    record: String::new(),
    record_pause: String::new(),
    record_mute: String::new(),
    record_camera: String::new(),
    record_draw: String::new(),
});
pub(super) static HOTKEY_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Parses a hotkey string such as `"Ctrl+Alt+C"`, `"Ctrl+Alt+Space"` or `"Ctrl+Shift+F9"` into
/// `(HOT_KEY_MODIFIERS bits including MOD_NOREPEAT, virtual_key_code)`.
pub fn parse_hotkey(spec: &str) -> Option<(u32, u32)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    let mut mods: u32 = 0;
    let mut key_vk: Option<u32> = None;

    for raw_part in trimmed.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            return None;
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            _ => {
                if key_vk.is_some() {
                    return None;
                }
                let vk = match lower.as_str() {
                    "space" | "spacebar" => 0x20,
                    "tab" => 0x09,
                    "enter" | "return" => 0x0D,
                    "esc" | "escape" => 0x1B,
                    "insert" | "ins" => 0x2D,
                    "delete" | "del" => 0x2E,
                    "home" => 0x24,
                    "end" => 0x23,
                    "pageup" | "pgup" => 0x21,
                    "pagedown" | "pgdn" => 0x22,
                    "left" => 0x25,
                    "up" => 0x26,
                    "right" => 0x27,
                    "down" => 0x28,
                    "plus" | "=" => 0xBB,
                    "minus" | "-" => 0xBD,
                    "comma" | "," => 0xBC,
                    "period" | "." => 0xBE,
                    _ if part.len() == 1 => {
                        let b = part.as_bytes()[0];
                        if b.is_ascii_alphabetic() {
                            u32::from(b.to_ascii_uppercase())
                        } else if b.is_ascii_digit() {
                            u32::from(b)
                        } else {
                            return None;
                        }
                    }
                    _ => {
                        let num_str = lower.strip_prefix('f')?;
                        let n: u32 = num_str.parse().ok()?;
                        if (1..=12).contains(&n) {
                            0x70 + (n - 1)
                        } else {
                            return None;
                        }
                    }
                };
                key_vk = Some(vk);
            }
        }
    }

    let vk = key_vk?;
    if mods == 0 {
        return None;
    }
    Some((mods | MOD_NOREPEAT, vk))
}

/// `spec` as the settings page writes keys, or `None` where it isn't a shortcut.
pub(super) fn canonical(spec: &str) -> Option<String> {
    let (mods, vk) = parse_hotkey(spec)?;
    let named = [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Super")];
    let mut parts: Vec<String> =
        named.into_iter().filter(|(flag, _)| mods & flag != 0).map(|(_, name)| name.into()).collect();
    parts.push(match vk {
        0x20 => "Space".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x1B => "Escape".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xBB => "=".into(),
        0xBD => "-".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        _ => char::from_u32(vk)?.to_string(),
    });
    Some(parts.join("+"))
}

/// Converts a G7 Link hotkey spec (e.g. `"Ctrl+Alt+C"`) into an XDG GlobalShortcuts
/// `preferred_trigger` string (e.g. `"CTRL+ALT+c"`).
pub(crate) fn hotkey_to_portal_trigger(spec: &str) -> Option<String> {
    let (mods, vk) = parse_hotkey(spec)?;
    let mut parts: Vec<String> = Vec::new();
    if (mods & MOD_CONTROL) != 0 {
        parts.push("CTRL".into());
    }
    if (mods & MOD_ALT) != 0 {
        parts.push("ALT".into());
    }
    if (mods & MOD_SHIFT) != 0 {
        parts.push("SHIFT".into());
    }
    if (mods & MOD_WIN) != 0 {
        parts.push("LOGO".into());
    }
    let key_name: String = match vk {
        0x20 => "space".into(),
        0x09 => "Tab".into(),
        0x0D => "Return".into(),
        0x1B => "Escape".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page_Up".into(),
        0x22 => "Page_Down".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xBB => "equal".into(),
        0xBD => "minus".into(),
        0xBC => "comma".into(),
        0xBE => "period".into(),
        0x30..=0x39 => char::from(vk as u8).to_string(),
        0x41..=0x5A => char::from((vk as u8).to_ascii_lowercase()).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        _ => return None,
    };
    parts.push(key_name);
    Some(parts.join("+"))
}

/// The shortcuts to use now.
pub(super) fn hotkeys() -> Hotkeys {
    HOTKEY_SPECS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Uses these shortcuts from now on.
pub fn update_hotkeys(hotkeys: Hotkeys) {
    *HOTKEY_SPECS.lock().unwrap_or_else(|e| e.into_inner()) = hotkeys;
    HOTKEY_GENERATION.fetch_add(1, Ordering::Release);
    wake_hotkey_loop();
    shortcuts::wake();
}

/// Ends the X11 hotkey loop's wait, which has no timeout. One loop reads it:
/// there is one tray. `None` when the system has no eventfd to give.
fn hotkey_wake() -> Option<&'static OwnedFd> {
    static WAKE: OnceLock<Option<OwnedFd>> = OnceLock::new();
    WAKE.get_or_init(new_eventfd).as_ref()
}

pub(super) fn new_eventfd() -> Option<OwnedFd> {
    // SAFETY: `eventfd` with `EFD_CLOEXEC | EFD_NONBLOCK` has no preconditions.
    let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    // SAFETY: `fd` is a freshly created file descriptor owned by us.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Has the hotkey loop look at the hotkeys and its stop flag again. Called
/// after changing either; a wake before the loop waits is kept until it does.
pub(super) fn wake_hotkey_loop() {
    if let Some(wake) = hotkey_wake() {
        wake_eventfd(wake);
    }
}

pub(super) fn wake_eventfd(wake: &OwnedFd) {
    let one: u64 = 1;
    // SAFETY: writes an 8-byte counter increment to an open eventfd.
    let _ = unsafe { libc::write(wake.as_raw_fd(), (&raw const one).cast(), size_of::<u64>()) };
}

/// Waits until `fd` has something to read or `wake` is written, and takes the
/// wake. Without a `wake`, for 150 ms at most.
pub(super) fn wait_readable_or_woken(fd: libc::c_int, wake: Option<&OwnedFd>) {
    let mut fds = [
        libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
        // poll skips a negative descriptor.
        libc::pollfd { fd: wake.map_or(-1, AsRawFd::as_raw_fd), events: libc::POLLIN, revents: 0 },
    ];
    let timeout = if wake.is_some() { -1 } else { 150 };
    // SAFETY: `fds` is an array of two pollfd structs.
    let _ = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
    if fds[1].revents & libc::POLLIN != 0 {
        let mut count: u64 = 0;
        // SAFETY: reads the 8-byte counter of an open, non-blocking eventfd into a local.
        let _ = unsafe { libc::read(fds[1].fd, (&raw mut count).cast(), size_of::<u64>()) };
    }
}

pub(super) const X11_SHIFT_MASK: u32 = 1 << 0;
const X11_LOCK_MASK: u32 = 1 << 1;
pub(super) const X11_CONTROL_MASK: u32 = 1 << 2;
pub(super) const X11_MOD1_MASK: u32 = 1 << 3;
const X11_MOD2_MASK: u32 = 1 << 4;
pub(super) const X11_MOD4_MASK: u32 = 1 << 6;
const X11_CLEAN_MOD_MASK: u32 = X11_SHIFT_MASK | X11_CONTROL_MASK | X11_MOD1_MASK | X11_MOD4_MASK;

/// Converts `MOD_*` flags from [`parse_hotkey`] into an X11 modifier state mask.
pub(crate) fn mods_to_x11_mask(mods: u32) -> u32 {
    let mut mask = 0u32;
    if (mods & MOD_SHIFT) != 0 {
        mask |= X11_SHIFT_MASK;
    }
    if (mods & MOD_CONTROL) != 0 {
        mask |= X11_CONTROL_MASK;
    }
    if (mods & MOD_ALT) != 0 {
        mask |= X11_MOD1_MASK;
    }
    if (mods & MOD_WIN) != 0 {
        mask |= X11_MOD4_MASK;
    }
    mask
}

/// Converts a virtual key code from [`parse_hotkey`] into an X11 `KeySym` (`<X11/keysymdef.h>`).
pub(crate) fn vk_to_x11_keysym(vk: u32) -> Option<libc::c_ulong> {
    let keysym: u64 = match vk {
        0x20 => 0x0020,                               // XK_space
        0x09 => 0xFF09,                               // XK_Tab
        0x0D => 0xFF0D,                               // XK_Return
        0x1B => 0xFF1B,                               // XK_Escape
        0x2D => 0xFF63,                               // XK_Insert
        0x2E => 0xFFFF,                               // XK_Delete
        0x24 => 0xFF50,                               // XK_Home
        0x23 => 0xFF57,                               // XK_End
        0x21 => 0xFF55,                               // XK_Prior (PageUp)
        0x22 => 0xFF56,                               // XK_Next (PageDown)
        0x25 => 0xFF51,                               // XK_Left
        0x26 => 0xFF52,                               // XK_Up
        0x27 => 0xFF53,                               // XK_Right
        0x28 => 0xFF54,                               // XK_Down
        0xBB => 0x003D,                               // XK_equal ('+'/'=' key)
        0xBD => 0x002D,                               // XK_minus
        0xBC => 0x002C,                               // XK_comma
        0xBE => 0x002E,                               // XK_period
        0x30..=0x39 => u64::from(vk),                 // XK_0..=XK_9
        0x41..=0x5A => u64::from(vk + 32),            // XK_a..=XK_z
        0x70..=0x7B => 0xFFBE + u64::from(vk - 0x70), // XK_F1..=XK_F12
        _ => return None,
    };
    Some(keysym as libc::c_ulong)
}

pub(super) fn run_x11_hotkey_loop(stop: &AtomicBool, handler: &SharedHandler) {
    if !has_x11_display() {
        return;
    }
    // SAFETY: Dynamically loads libX11.so.6 and resolves standard Xlib symbols.
    unsafe {
        let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            tracing::debug!("libX11.so.6 not available for global hotkeys");
            return;
        }

        type FnXOpenDisplay = unsafe extern "C" fn(*const libc::c_char) -> *mut libc::c_void;
        type FnXCloseDisplay = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;
        type FnXDefaultRootWindow = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_ulong;
        type FnXKeysymToKeycode = unsafe extern "C" fn(*mut libc::c_void, libc::c_ulong) -> libc::c_uchar;
        type FnXGrabKey = unsafe extern "C" fn(
            *mut libc::c_void,
            libc::c_int,
            libc::c_uint,
            libc::c_ulong,
            libc::c_int,
            libc::c_int,
            libc::c_int,
        ) -> libc::c_int;
        type FnXUngrabKey =
            unsafe extern "C" fn(*mut libc::c_void, libc::c_int, libc::c_uint, libc::c_ulong) -> libc::c_int;
        type FnXPending = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;
        type FnXNextEvent = unsafe extern "C" fn(*mut libc::c_void, *mut XEvent) -> libc::c_int;
        type FnXSync = unsafe extern "C" fn(*mut libc::c_void, libc::c_int) -> libc::c_int;
        type FnXConnectionNumber = unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int;
        type FnXSetErrorHandler = unsafe extern "C" fn(XErrorHandler) -> XErrorHandler;

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let ptr = libc::dlsym(lib, $name.as_ptr());
                if ptr.is_null() {
                    return;
                }
                std::mem::transmute::<*mut libc::c_void, $ty>(ptr)
            }};
        }

        let x_open_display = sym!(c"XOpenDisplay", FnXOpenDisplay);
        let x_close_display = sym!(c"XCloseDisplay", FnXCloseDisplay);
        let x_default_root_window = sym!(c"XDefaultRootWindow", FnXDefaultRootWindow);
        let x_keysym_to_keycode = sym!(c"XKeysymToKeycode", FnXKeysymToKeycode);
        let x_grab_key = sym!(c"XGrabKey", FnXGrabKey);
        let x_ungrab_key = sym!(c"XUngrabKey", FnXUngrabKey);
        let x_pending = sym!(c"XPending", FnXPending);
        let x_next_event = sym!(c"XNextEvent", FnXNextEvent);
        let x_sync = sym!(c"XSync", FnXSync);
        let x_connection_number = sym!(c"XConnectionNumber", FnXConnectionNumber);
        let x_set_error_handler = sym!(c"XSetErrorHandler", FnXSetErrorHandler);

        let dpy = x_open_display(std::ptr::null());
        if dpy.is_null() {
            tracing::debug!("XOpenDisplay failed for global hotkeys");
            return;
        }
        let root = x_default_root_window(dpy);
        let fd = x_connection_number(dpy);

        const KEY_PRESS: libc::c_int = 2;
        const GRAB_MODE_ASYNC: libc::c_int = 1;
        const LOCK_COMBOS: [u32; 4] = [0, X11_LOCK_MASK, X11_MOD2_MASK, X11_LOCK_MASK | X11_MOD2_MASK];

        let mut applied_gen: u64 = 0;
        // (x11_clean_mods, keycode, TrayEvent)
        let mut grabbed: Vec<(u32, u32, TrayEvent)> = Vec::new();
        let mut last_fired: Option<(TrayEvent, Instant)> = None;

        while !stop.load(Ordering::Acquire) {
            let current_gen = HOTKEY_GENERATION.load(Ordering::Acquire);
            if current_gen != applied_gen {
                let specs = hotkeys();

                let _ = with_x11_error_guard(x_set_error_handler, x_sync, dpy, || {
                    for &(mods, keycode, _) in &grabbed {
                        for extra in LOCK_COMBOS {
                            let _ = x_ungrab_key(dpy, keycode as libc::c_int, mods | extra, root);
                        }
                    }
                    grabbed.clear();

                    for kind in &shortcuts::KINDS {
                        let Some((mods, vk)) = parse_hotkey((kind.keys)(&specs)) else { continue };
                        let Some(keysym) = vk_to_x11_keysym(vk) else { continue };
                        let keycode = u32::from(x_keysym_to_keycode(dpy, keysym));
                        if keycode == 0 {
                            continue;
                        }
                        let x11_mods = mods_to_x11_mask(mods);
                        if x11_mods == 0 {
                            continue;
                        }
                        for extra in LOCK_COMBOS {
                            let _ = x_grab_key(
                                dpy,
                                keycode as libc::c_int,
                                x11_mods | extra,
                                root,
                                1, // owner_events = True
                                GRAB_MODE_ASYNC,
                                GRAB_MODE_ASYNC,
                            );
                        }
                        grabbed.push((x11_mods, keycode, kind.event));
                    }
                });
                applied_gen = current_gen;
            }

            while x_pending(dpy) > 0 {
                let mut event: XEvent = std::mem::zeroed();
                let _ = x_next_event(dpy, &mut event);
                if event.event_type == KEY_PRESS {
                    let clean_mods = event.xkey.state & X11_CLEAN_MOD_MASK;
                    let keycode = event.xkey.keycode;
                    if let Some(&(_, _, tray_ev)) =
                        grabbed.iter().find(|&&(m, kc, _)| m == clean_mods && kc == keycode)
                    {
                        let now = Instant::now();
                        let debounced = last_fired.is_some_and(|(prev_ev, prev_t)| {
                            prev_ev == tray_ev
                                && now.saturating_duration_since(prev_t) < Duration::from_millis(220)
                        });
                        if !debounced {
                            last_fired = Some((tray_ev, now));
                            record_foreground_window();
                            handler.emit(tray_ev);
                        }
                    }
                }
            }

            wait_readable_or_woken(fd, hotkey_wake());
        }

        let _ = with_x11_error_guard(x_set_error_handler, x_sync, dpy, || {
            for &(mods, keycode, _) in &grabbed {
                for extra in LOCK_COMBOS {
                    let _ = x_ungrab_key(dpy, keycode as libc::c_int, mods | extra, root);
                }
            }
        });
        let _ = x_close_display(dpy);
    }
}

pub(super) fn spawn_x11_hotkey_thread(
    stop: Arc<AtomicBool>,
    handler: Arc<SharedHandler>,
) -> Option<JoinHandle<()>> {
    if !has_x11_display() {
        return None;
    }
    std::thread::Builder::new()
        .name("tray-x11-hotkeys".into())
        .spawn(move || run_x11_hotkey_loop(&stop, &handler))
        .ok()
}
