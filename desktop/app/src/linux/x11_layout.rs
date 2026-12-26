// SPDX-License-Identifier: GPL-3.0-or-later
//! How Xlib lays out what it hands over, and the one thing all of its users
//! share.

use std::sync::Mutex;

/// Held while the process-wide error handler is changed: whoever puts another
/// one back must find what it found.
pub(super) static ERROR_HANDLER: Mutex<()> = Mutex::new(());

#[repr(C)]
pub(super) struct XWindowAttributes {
    pub(super) x: std::ffi::c_int,
    pub(super) y: std::ffi::c_int,
    pub(super) width: std::ffi::c_int,
    pub(super) height: std::ffi::c_int,
    pub(super) border_width: std::ffi::c_int,
    pub(super) depth: std::ffi::c_int,
    pub(super) visual: *mut std::ffi::c_void,
    root: std::ffi::c_ulong,
    class: std::ffi::c_int,
    bit_gravity: std::ffi::c_int,
    win_gravity: std::ffi::c_int,
    backing_store: std::ffi::c_int,
    backing_planes: std::ffi::c_ulong,
    backing_pixel: std::ffi::c_ulong,
    save_under: std::ffi::c_int,
    colormap: std::ffi::c_ulong,
    map_installed: std::ffi::c_int,
    pub(super) map_state: std::ffi::c_int,
    all_event_masks: std::ffi::c_long,
    your_event_mask: std::ffi::c_long,
    do_not_propagate_mask: std::ffi::c_long,
    override_redirect: std::ffi::c_int,
    screen: *mut std::ffi::c_void,
}

#[repr(C)]
pub(super) struct XImageFuncs {
    create_image: *mut std::ffi::c_void,
    pub(super) destroy_image: Option<unsafe extern "C" fn(*mut XImage) -> std::ffi::c_int>,
    get_pixel: *mut std::ffi::c_void,
    put_pixel: *mut std::ffi::c_void,
    sub_image: *mut std::ffi::c_void,
    add_pixel: *mut std::ffi::c_void,
}

#[repr(C)]
pub(super) struct XImage {
    pub(super) width: std::ffi::c_int,
    pub(super) height: std::ffi::c_int,
    xoffset: std::ffi::c_int,
    format: std::ffi::c_int,
    pub(super) data: *mut u8,
    pub(super) byte_order: std::ffi::c_int,
    bitmap_unit: std::ffi::c_int,
    bitmap_bit_order: std::ffi::c_int,
    bitmap_pad: std::ffi::c_int,
    pub(super) depth: std::ffi::c_int,
    pub(super) bytes_per_line: std::ffi::c_int,
    pub(super) bits_per_pixel: std::ffi::c_int,
    pub(super) red_mask: std::ffi::c_ulong,
    green_mask: std::ffi::c_ulong,
    blue_mask: std::ffi::c_ulong,
    obdata: *mut std::ffi::c_void,
    pub(super) f: XImageFuncs,
}
