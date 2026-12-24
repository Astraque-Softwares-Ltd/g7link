// SPDX-License-Identifier: GPL-3.0-or-later
//! The virtual keyboard and mouse made through the kernel's `/dev/uinput`, and the
//! kernel's codes for keys and buttons.

use std::{
    ffi::{c_int, c_ulong, c_void},
    sync::{Mutex, OnceLock},
    time::Duration,
};

use g7link_core::{KeyMod, MouseButton};

// ---- Linux `/dev/uinput` kernel ABI constants ----
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
pub(super) const EV_REL: u16 = 0x02;

const SYN_REPORT: u16 = 0x00;

const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
pub(super) const REL_HWHEEL: u16 = 0x06;
pub(super) const REL_WHEEL: u16 = 0x08;
pub(super) const REL_WHEEL_HI_RES: u16 = 0x0b;
pub(super) const REL_HWHEEL_HI_RES: u16 = 0x0c;

/// Hi-res wheel units in one wheel click (`REL_WHEEL_HI_RES`).
pub(super) const HI_RES_PER_CLICK: i32 = 120;

pub(super) const BTN_LEFT: u16 = 0x110;
pub(super) const BTN_RIGHT: u16 = 0x111;
pub(super) const BTN_MIDDLE: u16 = 0x112;

const BUS_USB: u16 = 0x03;

const UI_DEV_CREATE: c_ulong = 0x5501;
const UI_DEV_DESTROY: c_ulong = 0x5502;
const UI_DEV_SETUP: c_ulong = 0x405c_5503;
const UI_SET_EVBIT: c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: c_ulong = 0x4004_5565;
const UI_SET_RELBIT: c_ulong = 0x4004_5566;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    tv_sec: libc::time_t,
    tv_usec: libc::suseconds_t,
    type_: u16,
    code: u16,
    value: i32,
}

pub(super) struct UinputDevice {
    fd: c_int,
}

impl UinputDevice {
    fn open() -> Option<Self> {
        let paths = [c"/dev/uinput", c"/dev/input/uinput"];
        let mut fd = -1;
        for path in paths {
            // SAFETY: `path` is a valid null-terminated C string.
            let opened =
                unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if opened >= 0 {
                fd = opened;
                break;
            }
        }
        if fd < 0 {
            return None;
        }

        // SAFETY: `fd` is an open `/dev/uinput` descriptor; ioctl configures supported event bits.
        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, c_int::from(EV_SYN)) < 0
                || libc::ioctl(fd, UI_SET_EVBIT, c_int::from(EV_KEY)) < 0
                || libc::ioctl(fd, UI_SET_EVBIT, c_int::from(EV_REL)) < 0
            {
                let _ = libc::close(fd);
                return None;
            }

            for rel in [REL_X, REL_Y, REL_WHEEL, REL_HWHEEL] {
                if libc::ioctl(fd, UI_SET_RELBIT, c_int::from(rel)) < 0 {
                    let _ = libc::close(fd);
                    return None;
                }
            }
            // Smooth scrolling; without it the device still scrolls in whole clicks.
            for rel in [REL_WHEEL_HI_RES, REL_HWHEEL_HI_RES] {
                let _ = libc::ioctl(fd, UI_SET_RELBIT, c_int::from(rel));
            }

            for btn in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
                if libc::ioctl(fd, UI_SET_KEYBIT, c_int::from(btn)) < 0 {
                    let _ = libc::close(fd);
                    return None;
                }
            }

            for key in 1..=248 {
                let _ = libc::ioctl(fd, UI_SET_KEYBIT, key as c_int);
            }

            let mut setup = UinputSetup {
                id: InputId { bustype: BUS_USB, vendor: 0x1d6b, product: 0x0104, version: 1 },
                name: [0u8; 80],
                ff_effects_max: 0,
            };
            let dev_name = b"G7 Link Virtual Input";
            setup.name[..dev_name.len()].copy_from_slice(dev_name);

            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 || libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                let _ = libc::close(fd);
                return None;
            }
        }
        // What's written before the desktop has opened the new device is lost.
        std::thread::sleep(DEVICE_SETTLE);

        Some(Self { fd })
    }

    fn emit(&self, type_: u16, code: u16, value: i32) -> bool {
        let ev = InputEvent { tv_sec: 0, tv_usec: 0, type_, code, value };
        let size = std::mem::size_of::<InputEvent>();
        // SAFETY: `ev` is a repr(C) `input_event` struct written atomically to `self.fd`.
        let written = unsafe { libc::write(self.fd, (&raw const ev).cast::<c_void>(), size) };
        written == size as isize
    }

    fn syn(&self) -> bool {
        self.emit(EV_SYN, SYN_REPORT, 0)
    }

    pub(super) fn move_relative(&self, dx: i32, dy: i32) -> bool {
        let mut ok = true;
        if dx != 0 {
            ok &= self.emit(EV_REL, REL_X, dx);
        }
        if dy != 0 {
            ok &= self.emit(EV_REL, REL_Y, dy);
        }
        ok && self.syn()
    }

    pub(super) fn button(&self, btn: u16, down: bool) -> bool {
        self.emit(EV_KEY, btn, i32::from(down)) && self.syn()
    }

    /// Writes one frame of [`scroll_events`] and ends it with a report.
    pub(super) fn scroll(&self, events: &[(u16, u16, i32)]) -> bool {
        let mut ok = true;
        for &(type_, code, value) in events {
            ok &= self.emit(type_, code, value);
        }
        ok && self.syn()
    }

    pub(super) fn key_combo(&self, keycode: u16, mods: &[u16]) -> bool {
        let mut ok = true;
        for &m in mods {
            ok &= self.emit(EV_KEY, m, 1);
        }
        ok &= self.emit(EV_KEY, keycode, 1);
        ok &= self.syn();
        ok &= self.emit(EV_KEY, keycode, 0);
        for &m in mods.iter().rev() {
            ok &= self.emit(EV_KEY, m, 0);
        }
        ok && self.syn()
    }
}

impl Drop for UinputDevice {
    fn drop(&mut self) {
        if self.fd >= 0 {
            // SAFETY: `self.fd` is a valid uinput descriptor owned by `self`.
            unsafe {
                let _ = libc::ioctl(self.fd, UI_DEV_DESTROY);
                let _ = libc::close(self.fd);
            }
        }
    }
}

/// How long the desktop takes to pick up a new virtual device.
const DEVICE_SETTLE: Duration = Duration::from_millis(250);

/// Creates the virtual input device ahead of the first key, off the
/// caller's thread, so a phone about to type doesn't wait for it.
pub fn prepare() {
    let _ = std::thread::Builder::new().name("uinput-prepare".into()).spawn(|| with_uinput(|_| true));
}

pub(super) fn with_uinput<F: FnOnce(&UinputDevice) -> bool>(f: F) -> bool {
    static UINPUT: OnceLock<Mutex<Option<UinputDevice>>> = OnceLock::new();
    let mutex = UINPUT.get_or_init(|| Mutex::new(UinputDevice::open()));
    let guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().is_some_and(f)
}

pub(super) fn evdev_button_code(button: MouseButton) -> u16 {
    match button {
        MouseButton::Left => BTN_LEFT,
        MouseButton::Right => BTN_RIGHT,
        MouseButton::Middle => BTN_MIDDLE,
    }
}

pub(crate) fn evdev_key_for_mod(m: KeyMod) -> u16 {
    match m {
        KeyMod::Ctrl => 29,  // KEY_LEFTCTRL
        KeyMod::Shift => 42, // KEY_LEFTSHIFT
        KeyMod::Alt => 56,   // KEY_LEFTALT
        KeyMod::Win => 125,  // KEY_LEFTMETA
    }
}

/// Maps a named X11 keysym (as returned by [`resolve_key`]) to a Linux evdev `KEY_*` code.
/// Letters and digits aren't here: where they are depends on the layout ([`key_code_for_sym`]).
pub(crate) fn evdev_key_for_sym(sym: &str) -> Option<u16> {
    let code = match sym {
        "Escape" => 1,
        "BackSpace" => 14,
        "Tab" => 15,
        "Return" => 28,
        "space" => 57,
        "F1" => 59,
        "F2" => 60,
        "F3" => 61,
        "F4" => 62,
        "F5" => 63,
        "F6" => 64,
        "F7" => 65,
        "F8" => 66,
        "F9" => 67,
        "F10" => 68,
        "F11" => 87,
        "F12" => 88,
        "Print" => 99,
        "Home" => 102,
        "Up" => 103,
        "Prior" => 104,
        "Left" => 105,
        "Right" => 106,
        "End" => 107,
        "Down" => 108,
        "Next" => 109,
        "Insert" => 110,
        "Delete" => 111,
        "XF86AudioMute" => 113,
        "XF86AudioLowerVolume" => 114,
        "XF86AudioRaiseVolume" => 115,
        "XF86AudioNext" => 163,
        "XF86AudioPlay" => 164,
        "XF86AudioPrev" => 165,
        _ => return None,
    };
    Some(code)
}

/// The modifier keys a [`KeyPress`](super::keymap::KeyPress) needs held.
pub(super) fn press_mods(press: &super::super::keymap::KeyPress) -> Vec<u16> {
    let mut mods = Vec::with_capacity(2);
    if press.shift {
        mods.push(evdev_key_for_mod(KeyMod::Shift));
    }
    if press.altgr {
        mods.push(super::super::keymap::KEY_RIGHTALT);
    }
    mods
}

/// The evdev key for a shortcut's key name. Named keys (arrows, F-keys,
/// Enter) are in the same place on every layout; a letter isn't (Z is
/// where Y is on a German keyboard), so letters go through the user's
/// layout, and without a known layout there is no key code to send.
pub(super) fn key_code_for_sym(sym: &str) -> Option<u16> {
    let mut chars = sym.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => {
            super::super::keymap::current()?.press_for(ch).filter(|p| !p.shift && !p.altgr).map(|p| p.code)
        }
        _ => evdev_key_for_sym(sym),
    }
}

pub(super) fn uinput_writable() -> bool {
    std::fs::OpenOptions::new().write(true).open("/dev/uinput").is_ok()
        || std::fs::OpenOptions::new().write(true).open("/dev/input/uinput").is_ok()
}
