// SPDX-License-Identifier: GPL-3.0-or-later
//! The decoders found on this PC, loaded at run time: FFmpeg's libavcodec and Cisco's
//! OpenH264.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;
use std::sync::OnceLock;

pub(super) struct AvCodecApi {
    pub(super) avcodec_find_decoder_by_name: unsafe extern "C" fn(*const c_char) -> *const c_void,
    pub(super) avcodec_alloc_context3: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub(super) avcodec_open2: unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> c_int,
    pub(super) avcodec_send_packet: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
    pub(super) avcodec_receive_frame: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    pub(super) avcodec_flush_buffers: unsafe extern "C" fn(*mut c_void),
    pub(super) avcodec_free_context: unsafe extern "C" fn(*mut *mut c_void),
    pub(super) av_packet_alloc: unsafe extern "C" fn() -> *mut c_void,
    pub(super) av_packet_free: unsafe extern "C" fn(*mut *mut c_void),
    pub(super) av_new_packet: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    pub(super) av_packet_unref: unsafe extern "C" fn(*mut c_void),
    pub(super) av_frame_alloc: unsafe extern "C" fn() -> *mut c_void,
    pub(super) av_frame_free: unsafe extern "C" fn(*mut *mut c_void),
    pub(super) av_frame_unref: unsafe extern "C" fn(*mut c_void),
    pub(super) av_opt_set_int: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i64, c_int) -> c_int>,
}

pub(super) struct OpenH264Api {
    pub(super) create_decoder: unsafe extern "C" fn(*mut *mut c_void) -> c_int,
    pub(super) destroy_decoder: unsafe extern "C" fn(*mut c_void),
}

#[repr(C)]
pub(super) struct OpenH264BufferInfo {
    pub(super) buffer_status: c_int,
    in_bs_time_stamp: u64,
    out_yuv_time_stamp: u64,
    pub(super) width: c_int,
    pub(super) height: c_int,
    format: c_int,
    pub(super) y_stride: c_int,
    pub(super) uv_stride: c_int,
    _reserved: [u8; 24],
}

#[repr(C)]
struct OpenH264Version {
    u_major: u32,
    u_minor: u32,
    u_revision: u32,
    u_reserved: u32,
}

unsafe fn load_sym<T: Copy>(lib: *mut c_void, name: &CStr) -> Option<T> {
    let raw = unsafe { libc::dlsym(lib, name.as_ptr()) };
    if raw.is_null() { None } else { Some(unsafe { std::mem::transmute_copy(&raw) }) }
}

pub(super) fn avcodec_api() -> Option<&'static AvCodecApi> {
    static API: OnceLock<Option<AvCodecApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let avutil_candidates =
            [c"libavutil.so.60", c"libavutil.so.59", c"libavutil.so.58", c"libavutil.so.57", c"libavutil.so"];
        let mut avutil = ptr::null_mut();
        for name in avutil_candidates {
            avutil = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
            if !avutil.is_null() {
                break;
            }
        }
        if avutil.is_null() {
            return None;
        }

        let avcodec_candidates = [
            c"libavcodec.so.62",
            c"libavcodec.so.61",
            c"libavcodec.so.60",
            c"libavcodec.so.59",
            c"libavcodec.so",
        ];
        let mut avcodec = ptr::null_mut();
        for name in avcodec_candidates {
            avcodec = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !avcodec.is_null() {
                break;
            }
        }
        if avcodec.is_null() {
            return None;
        }

        let avutil_version: unsafe extern "C" fn() -> std::ffi::c_uint = load_sym(avutil, c"avutil_version")?;
        let avcodec_version: unsafe extern "C" fn() -> std::ffi::c_uint =
            load_sym(avcodec, c"avcodec_version")?;
        let avutil_major = avutil_version() >> 16;
        let avcodec_major = avcodec_version() >> 16;
        if !(56..=60).contains(&avutil_major) || !(58..=62).contains(&avcodec_major) {
            tracing::warn!(
                avcodec_major,
                avutil_major,
                "unsupported FFmpeg ABI version; skipping avcodec decoder"
            );
            return None;
        }

        Some(AvCodecApi {
            avcodec_find_decoder_by_name: load_sym(avcodec, c"avcodec_find_decoder_by_name")?,
            avcodec_alloc_context3: load_sym(avcodec, c"avcodec_alloc_context3")?,
            avcodec_open2: load_sym(avcodec, c"avcodec_open2")?,
            avcodec_send_packet: load_sym(avcodec, c"avcodec_send_packet")?,
            avcodec_receive_frame: load_sym(avcodec, c"avcodec_receive_frame")?,
            avcodec_flush_buffers: load_sym(avcodec, c"avcodec_flush_buffers")?,
            avcodec_free_context: load_sym(avcodec, c"avcodec_free_context")?,
            av_packet_alloc: load_sym(avcodec, c"av_packet_alloc")?,
            av_packet_free: load_sym(avcodec, c"av_packet_free")?,
            av_new_packet: load_sym(avcodec, c"av_new_packet")?,
            av_packet_unref: load_sym(avcodec, c"av_packet_unref")?,
            av_frame_alloc: load_sym(avutil, c"av_frame_alloc")?,
            av_frame_free: load_sym(avutil, c"av_frame_free")?,
            av_frame_unref: load_sym(avutil, c"av_frame_unref")?,
            av_opt_set_int: load_sym(avutil, c"av_opt_set_int"),
        })
    })
    .as_ref()
}

pub(super) fn openh264_api() -> Option<&'static OpenH264Api> {
    static API: OnceLock<Option<OpenH264Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let candidates = [c"libopenh264.so.8", c"libopenh264.so.7", c"libopenh264.so.6", c"libopenh264.so"];
        let mut lib = ptr::null_mut();
        for name in candidates {
            lib = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !lib.is_null() {
                break;
            }
        }
        if lib.is_null() {
            return None;
        }
        let get_version: unsafe extern "C" fn() -> OpenH264Version = load_sym(lib, c"WelsGetCodecVersion")?;
        let ver = get_version();
        if ver.u_major != 2 {
            tracing::warn!(
                major = ver.u_major,
                minor = ver.u_minor,
                "unsupported OpenH264 ABI version; skipping OpenH264 decoder"
            );
            return None;
        }
        Some(OpenH264Api {
            create_decoder: load_sym(lib, c"WelsCreateDecoder")?,
            destroy_decoder: load_sym(lib, c"WelsDestroyDecoder")?,
        })
    })
    .as_ref()
}

pub(super) enum Backend {
    #[cfg(linux_ffmpeg_video)]
    Native(super::super::video_decoder::Decoder),
    AvCodec {
        ctx: *mut c_void,
        pkt: *mut c_void,
        frame: *mut c_void,
    },
    OpenH264 {
        dec: *mut c_void,
    },
}

// SAFETY: Decoder is owned and used exclusively by a single decode worker thread at a time.
unsafe impl Send for Backend {}

impl std::fmt::Debug for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            #[cfg(linux_ffmpeg_video)]
            Backend::Native(_) => f.write_str("Backend::Native"),
            Backend::AvCodec { .. } => f.write_str("Backend::AvCodec"),
            Backend::OpenH264 { .. } => f.write_str("Backend::OpenH264"),
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        match self {
            #[cfg(linux_ffmpeg_video)]
            Backend::Native(_) => {}
            Backend::AvCodec { ctx, pkt, frame } => {
                if let Some(api) = avcodec_api() {
                    unsafe {
                        if !frame.is_null() {
                            (api.av_frame_free)(frame);
                        }
                        if !pkt.is_null() {
                            (api.av_packet_free)(pkt);
                        }
                        if !ctx.is_null() {
                            (api.avcodec_free_context)(ctx);
                        }
                    }
                }
            }
            Backend::OpenH264 { dec } => {
                if let Some(api) = openh264_api()
                    && !dec.is_null()
                {
                    unsafe {
                        let vtable = *(*dec as *const *const usize);
                        let uninitialize: unsafe extern "C" fn(*mut c_void) -> c_int =
                            std::mem::transmute(*vtable.add(1));
                        let _ = uninitialize(*dec);
                        (api.destroy_decoder)(*dec);
                    }
                }
            }
        }
    }
}
