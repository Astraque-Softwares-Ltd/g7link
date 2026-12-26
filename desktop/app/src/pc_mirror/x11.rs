// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen on X11: its size, its pictures, and the pointer drawn into them.

use g7link_core::PcCaptureError;

use super::dl_sym;

#[repr(C)]
struct XWindowAttributes {
    x: std::ffi::c_int,
    y: std::ffi::c_int,
    width: std::ffi::c_int,
    height: std::ffi::c_int,
    border_width: std::ffi::c_int,
    depth: std::ffi::c_int,
    visual: *mut std::ffi::c_void,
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
    map_state: std::ffi::c_int,
    all_event_masks: std::ffi::c_long,
    your_event_mask: std::ffi::c_long,
    do_not_propagate_mask: std::ffi::c_long,
    override_redirect: std::ffi::c_int,
    screen: *mut std::ffi::c_void,
}

#[repr(C)]
struct XImageFuncs {
    create_image: *mut std::ffi::c_void,
    destroy_image: Option<unsafe extern "C" fn(*mut XImage) -> std::ffi::c_int>,
    get_pixel: *mut std::ffi::c_void,
    put_pixel: *mut std::ffi::c_void,
    sub_image: *mut std::ffi::c_void,
    add_pixel: *mut std::ffi::c_void,
}

#[repr(C)]
struct XImage {
    width: std::ffi::c_int,
    height: std::ffi::c_int,
    xoffset: std::ffi::c_int,
    format: std::ffi::c_int,
    data: *mut u8,
    byte_order: std::ffi::c_int,
    bitmap_unit: std::ffi::c_int,
    bitmap_bit_order: std::ffi::c_int,
    bitmap_pad: std::ffi::c_int,
    depth: std::ffi::c_int,
    bytes_per_line: std::ffi::c_int,
    bits_per_pixel: std::ffi::c_int,
    red_mask: std::ffi::c_ulong,
    green_mask: std::ffi::c_ulong,
    blue_mask: std::ffi::c_ulong,
    obdata: *mut std::ffi::c_void,
    f: XImageFuncs,
}

pub(super) struct X11Api {
    open_display: unsafe extern "C" fn(*const std::ffi::c_char) -> *mut std::ffi::c_void,
    default_root_window: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_ulong,
    get_window_attributes: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        std::ffi::c_ulong,
        *mut XWindowAttributes,
    ) -> std::ffi::c_int,
    get_image: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        std::ffi::c_ulong,
        std::ffi::c_int,
        std::ffi::c_int,
        std::ffi::c_uint,
        std::ffi::c_uint,
        std::ffi::c_ulong,
        std::ffi::c_int,
    ) -> *mut XImage,
    query_pointer: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        std::ffi::c_ulong,
        *mut std::ffi::c_ulong,
        *mut std::ffi::c_ulong,
        *mut std::ffi::c_int,
        *mut std::ffi::c_int,
        *mut std::ffi::c_int,
        *mut std::ffi::c_int,
        *mut std::ffi::c_uint,
    ) -> std::ffi::c_int,
    close_display: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int,
    free: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int,
}

pub(super) fn x11_api() -> Option<&'static X11Api> {
    static API: std::sync::OnceLock<Option<X11Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| unsafe {
        let candidates = [c"libX11.so.6", c"libX11.so"];
        let mut lib = std::ptr::null_mut();
        for name in candidates {
            lib = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !lib.is_null() {
                break;
            }
        }
        if lib.is_null() {
            return None;
        }
        Some(X11Api {
            open_display: dl_sym(lib, c"XOpenDisplay")?,
            default_root_window: dl_sym(lib, c"XDefaultRootWindow")?,
            get_window_attributes: dl_sym(lib, c"XGetWindowAttributes")?,
            get_image: dl_sym(lib, c"XGetImage")?,
            query_pointer: dl_sym(lib, c"XQueryPointer")?,
            close_display: dl_sym(lib, c"XCloseDisplay")?,
            free: dl_sym(lib, c"XFree")?,
        })
    })
    .as_ref()
}

struct ThreadX11Display(*mut std::ffi::c_void);

impl Drop for ThreadX11Display {
    fn drop(&mut self) {
        if !self.0.is_null()
            && let Some(api) = x11_api()
        {
            unsafe {
                let _ = (api.close_display)(self.0);
            }
        }
    }
}

fn with_x11_display<R>(f: impl FnOnce(&X11Api, *mut std::ffi::c_void) -> Option<R>) -> Option<R> {
    std::thread_local! {
        static DISPLAY: std::cell::RefCell<Option<ThreadX11Display>> = const { std::cell::RefCell::new(None) };
    }
    let api = x11_api()?;
    DISPLAY.with(|cell| {
        let mut borrow = cell.borrow_mut();
        if borrow.is_none() {
            let dpy = unsafe { (api.open_display)(std::ptr::null()) };
            if !dpy.is_null() {
                *borrow = Some(ThreadX11Display(dpy));
            }
        }
        let dpy = borrow.as_ref()?.0;
        f(api, dpy)
    })
}

pub(crate) fn primary_screen_dimensions() -> (u32, u32) {
    with_x11_display(|api, dpy| unsafe {
        let root = (api.default_root_window)(dpy);
        let mut attrs: XWindowAttributes = std::mem::zeroed();
        if (api.get_window_attributes)(dpy, root, &mut attrs) != 0 && attrs.width > 0 && attrs.height > 0 {
            Some((attrs.width as u32, attrs.height as u32))
        } else {
            None
        }
    })
    .unwrap_or((1920, 1080))
}

/// Whether there's an X11 screen to read.
pub(crate) fn x11_available() -> bool {
    std::env::var_os("DISPLAY").is_some() && x11_api().is_some()
}

/// The whole X11 screen at `width` x `height`, with or without the pointer.
pub(crate) fn capture_x11(pointer: bool, width: u32, height: u32, bgra: &mut Vec<u8>) -> bool {
    let side = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
    let whole = (!pointer).then(|| {
        let (width, height) = primary_screen_dimensions();
        crate::sys::browser::Rect { left: 0, top: 0, right: side(width), bottom: side(height) }
    });
    capture_screen(whole, width, height, bgra).is_some()
}

fn draw_cursor_pointer(bgra: &mut [u8], dst_w: u32, dst_h: u32, cx: i32, cy: i32) {
    // 12x16 arrow cursor bitmap (1 = black border, 2 = white fill).
    const CURSOR: [[u8; 10]; 14] = [
        [1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [1, 1, 0, 0, 0, 0, 0, 0, 0, 0],
        [1, 2, 1, 0, 0, 0, 0, 0, 0, 0],
        [1, 2, 2, 1, 0, 0, 0, 0, 0, 0],
        [1, 2, 2, 2, 1, 0, 0, 0, 0, 0],
        [1, 2, 2, 2, 2, 1, 0, 0, 0, 0],
        [1, 2, 2, 2, 2, 2, 1, 0, 0, 0],
        [1, 2, 2, 2, 2, 2, 2, 1, 0, 0],
        [1, 2, 2, 2, 2, 2, 2, 2, 1, 0],
        [1, 2, 2, 2, 2, 1, 1, 1, 1, 1],
        [1, 2, 2, 1, 2, 1, 0, 0, 0, 0],
        [1, 2, 1, 0, 1, 2, 1, 0, 0, 0],
        [1, 1, 0, 0, 1, 2, 1, 0, 0, 0],
        [0, 0, 0, 0, 0, 1, 1, 0, 0, 0],
    ];
    for (dy, row) in CURSOR.iter().enumerate() {
        let py = cy + dy as i32;
        if py < 0 || py >= dst_h as i32 {
            continue;
        }
        for (dx, &cell) in row.iter().enumerate() {
            if cell == 0 {
                continue;
            }
            let px = cx + dx as i32;
            if px < 0 || px >= dst_w as i32 {
                continue;
            }
            let idx = ((py as usize) * (dst_w as usize) + (px as usize)) * 4;
            let val = if cell == 2 { 0xFF } else { 0x00 };
            bgra[idx] = val;
            bgra[idx + 1] = val;
            bgra[idx + 2] = val;
            bgra[idx + 3] = 0xFF;
        }
    }
}

pub(super) fn grab_still_x11() -> Result<crate::sys::image::Bitmap, PcCaptureError> {
    if std::env::var_os("DISPLAY").is_none() || x11_api().is_none() {
        return Err(PcCaptureError::Unsupported);
    }
    let (width, height) = primary_screen_dimensions();
    let whole = crate::sys::browser::Rect { left: 0, top: 0, right: width as i32, bottom: height as i32 };
    let mut bgra = Vec::new();
    // A region of the screen comes without the pointer.
    if capture_screen(Some(whole), width, height, &mut bgra).is_none() {
        return Err(PcCaptureError::Failed("can't read the screen".into()));
    }
    Ok(crate::sys::image::Bitmap { width, height, bgra })
}

/// The X11 screen (all of it, pointer drawn in, or `region` without it)
/// at `dst_w` x `dst_h`, nearest pixel. Returns the size it was read at.
pub(super) fn capture_screen(
    region: Option<crate::sys::browser::Rect>,
    dst_w: u32,
    dst_h: u32,
    bgra: &mut Vec<u8>,
) -> Option<(u32, u32)> {
    with_x11_display(|api, dpy| unsafe {
        let root = (api.default_root_window)(dpy);
        let mut attrs: XWindowAttributes = std::mem::zeroed();
        if (api.get_window_attributes)(dpy, root, &mut attrs) == 0 || attrs.width <= 0 || attrs.height <= 0 {
            return None;
        }
        let full_w = attrs.width;
        let full_h = attrs.height;
        let (src_x, src_y, src_w, src_h) = match region {
            Some(r) => {
                let x0 = r.left.clamp(0, full_w - 1);
                let y0 = r.top.clamp(0, full_h - 1);
                let x1 = r.right.clamp(x0 + 1, full_w);
                let y1 = r.bottom.clamp(y0 + 1, full_h);
                (x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
            }
            None => (0, 0, full_w as u32, full_h as u32),
        };

        let img = (api.get_image)(
            dpy,
            root,
            src_x,
            src_y,
            src_w,
            src_h,
            !0 as std::ffi::c_ulong, // AllPlanes
            2,                       // ZPixmap
        );
        if img.is_null() {
            return None;
        }
        if (*img).data.is_null() {
            if let Some(destroy) = (*img).f.destroy_image {
                let _ = destroy(img);
            } else {
                let _ = (api.free)(img.cast());
            }
            return None;
        }

        let bytes_per_line = (*img).bytes_per_line.max(0) as usize;
        let bpp = ((*img).bits_per_pixel.max(24) as usize) / 8;
        let needed = (dst_w as usize) * (dst_h as usize) * 4;
        bgra.resize(needed, 0);

        for y in 0..dst_h {
            let sy =
                ((u64::from(y) * u64::from(src_h)) / u64::from(dst_h)).min(u64::from(src_h - 1)) as usize;
            let src_row = (*img).data.add(sy * bytes_per_line);
            let dst_row_offset = (y as usize) * (dst_w as usize) * 4;
            for x in 0..dst_w {
                let sx =
                    ((u64::from(x) * u64::from(src_w)) / u64::from(dst_w)).min(u64::from(src_w - 1)) as usize;
                let px = src_row.add(sx * bpp);
                let dst_idx = dst_row_offset + (x as usize) * 4;
                bgra[dst_idx] = *px;
                bgra[dst_idx + 1] = *px.add(1);
                bgra[dst_idx + 2] = *px.add(2);
                bgra[dst_idx + 3] = 0xFF;
            }
        }

        let mut root_ret: std::ffi::c_ulong = 0;
        let mut child_ret: std::ffi::c_ulong = 0;
        let mut root_x: std::ffi::c_int = 0;
        let mut root_y: std::ffi::c_int = 0;
        let mut win_x: std::ffi::c_int = 0;
        let mut win_y: std::ffi::c_int = 0;
        let mut mask_ret: std::ffi::c_uint = 0;
        if region.is_none()
            && (api.query_pointer)(
                dpy,
                root,
                &mut root_ret,
                &mut child_ret,
                &mut root_x,
                &mut root_y,
                &mut win_x,
                &mut win_y,
                &mut mask_ret,
            ) != 0
            && root_x >= 0
            && root_y >= 0
        {
            let cx = ((root_x as i64) * (dst_w as i64) / (src_w as i64)) as i32;
            let cy = ((root_y as i64) * (dst_h as i64) / (src_h as i64)) as i32;
            draw_cursor_pointer(bgra, dst_w, dst_h, cx, cy);
        }

        if let Some(destroy) = (*img).f.destroy_image {
            let _ = destroy(img);
        } else {
            libc::free((*img).data.cast());
            let _ = (api.free)(img.cast());
        }

        Some((src_w, src_h))
    })
}
