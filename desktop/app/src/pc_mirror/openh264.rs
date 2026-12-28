// SPDX-License-Identifier: GPL-3.0-or-later
//! OpenH264, loaded at runtime: encoding in software where FFmpeg has no hardware
//! encoder.

use std::sync::atomic::{AtomicBool, Ordering};

use super::dl_sym;
use super::encoder::{has_h264_idr, has_h264_sps};

#[repr(C)]
struct SEncParamBase {
    i_usage_type: std::ffi::c_int, // 0 = CAMERA_VIDEO_REAL_TIME, 1 = SCREEN_CONTENT_REAL_TIME
    i_pic_width: std::ffi::c_int,
    i_pic_height: std::ffi::c_int,
    i_target_bitrate: std::ffi::c_int,
    i_rc_mode: std::ffi::c_int, // 1 = RC_BITRATE_MODE
    f_max_frame_rate: f32,
}

#[repr(C)]
struct SSourcePicture {
    i_color_format: std::ffi::c_int, // 23 = videoFormatI420
    i_stride: [std::ffi::c_int; 4],
    p_data: [*mut u8; 4],
    i_pic_width: std::ffi::c_int,
    i_pic_height: std::ffi::c_int,
    ui_time_stamp: i64,
    b_psnr_y: bool,
    b_psnr_u: bool,
    b_psnr_v: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SLayerBSInfoV20 {
    ui_temporal_id: u8,
    ui_spatial_id: u8,
    ui_quality_id: u8,
    e_frame_type: std::ffi::c_int,
    ui_layer_type: u8,
    i_sub_seq_id: std::ffi::c_int,
    i_nal_count: std::ffi::c_int,
    p_nal_length_in_byte: *mut std::ffi::c_int,
    p_bs_buf: *mut u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SLayerBSInfo {
    ui_temporal_id: u8,
    ui_spatial_id: u8,
    ui_quality_id: u8,
    e_frame_type: std::ffi::c_int,
    ui_layer_type: u8,
    i_sub_seq_id: std::ffi::c_int,
    i_nal_count: std::ffi::c_int,
    p_nal_length_in_byte: *mut std::ffi::c_int,
    p_bs_buf: *mut u8,
    r_psnr: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SFrameBSInfoV20 {
    i_layer_num: std::ffi::c_int,
    s_layer_info: [SLayerBSInfoV20; 128],
    e_frame_type: std::ffi::c_int, // 1 = IDR, 2 = I, 3 = P, 4 = Skip
    i_frame_size_in_bytes: std::ffi::c_int,
    ui_time_stamp: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SFrameBSInfo {
    i_layer_num: std::ffi::c_int,
    s_layer_info: [SLayerBSInfo; 128],
    e_frame_type: std::ffi::c_int, // 1 = IDR, 2 = I, 3 = P, 4 = Skip
    i_frame_size_in_bytes: std::ffi::c_int,
    ui_time_stamp: i64,
}

/// Upstream OpenH264 2.3+ adds `r_psnr: [f32; 3]` to `SLayerBSInfo`, whereas
/// Debian/Ubuntu's `libopenh264.so.7` (2.4.1) preserves the 40-byte `so.7`
/// `SLayerBSInfoV20` layout despite reporting `u_minor == 4`. Zero-initializing
/// this union before `EncodeFrame` lets us inspect whether `v23.e_frame_type`
/// (at byte 7176, past the end of `SFrameBSInfoV20`) was populated.
#[repr(C)]
union FrameBSInfo {
    v20: SFrameBSInfoV20,
    v23: SFrameBSInfo,
}

#[repr(C)]
struct SBitrateInfo {
    i_layer: std::ffi::c_int, // 4 = SPATIAL_LAYER_ALL, 0 = SPATIAL_LAYER_0
    i_bitrate: std::ffi::c_int,
}

#[repr(C)]
struct OpenH264Version {
    u_major: u32,
    u_minor: u32,
    u_revision: u32,
    u_reserved: u32,
}

pub(super) struct OpenH264EncApi {
    minor: u32,
    create_encoder: unsafe extern "C" fn(*mut *mut std::ffi::c_void) -> std::ffi::c_int,
    destroy_encoder: unsafe extern "C" fn(*mut std::ffi::c_void),
}

pub(super) fn openh264_enc_api() -> Option<&'static OpenH264EncApi> {
    static API: std::sync::OnceLock<Option<OpenH264EncApi>> = std::sync::OnceLock::new();
    API.get_or_init(|| unsafe {
        let candidates = [c"libopenh264.so.8", c"libopenh264.so.7", c"libopenh264.so.6", c"libopenh264.so"];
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
        let get_version: unsafe extern "C" fn() -> OpenH264Version = dl_sym(lib, c"WelsGetCodecVersion")?;
        let ver = get_version();
        if ver.u_major != 2 {
            tracing::warn!(
                major = ver.u_major,
                minor = ver.u_minor,
                "unsupported OpenH264 ABI version; skipping OpenH264 encoder"
            );
            return None;
        }
        Some(OpenH264EncApi {
            minor: ver.u_minor,
            create_encoder: dl_sym(lib, c"WelsCreateSVCEncoder")?,
            destroy_encoder: dl_sym(lib, c"WelsDestroySVCEncoder")?,
        })
    })
    .as_ref()
}

pub(crate) struct OpenH264Encoder {
    encoder: *mut std::ffi::c_void,
    width: u32,
    height: u32,
    i420_buf: Vec<u8>,
    seq_header: Vec<u8>,
    sent_first_frame: bool,
}

impl Drop for OpenH264Encoder {
    fn drop(&mut self) {
        if !self.encoder.is_null() {
            unsafe {
                let vtable = *(self.encoder as *const *const usize);
                let uninitialize: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int =
                    std::mem::transmute(*vtable.add(3));
                let _ = uninitialize(self.encoder);
                if let Some(api) = openh264_enc_api() {
                    (api.destroy_encoder)(self.encoder);
                }
            }
        }
    }
}

impl OpenH264Encoder {
    pub(crate) fn new(width: u32, height: u32, fps: u32, bitrate: u32) -> Result<Self, String> {
        let api = openh264_enc_api().ok_or_else(|| "libopenh264 encoder unavailable".to_owned())?;
        unsafe {
            let mut encoder: *mut std::ffi::c_void = std::ptr::null_mut();
            if (api.create_encoder)(&mut encoder) != 0 || encoder.is_null() {
                return Err("WelsCreateSVCEncoder failed".to_owned());
            }
            let vtable = *(encoder as *const *const usize);
            let initialize: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                *const SEncParamBase,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(0));
            let set_option: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                std::ffi::c_int,
                *mut std::ffi::c_void,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(7));

            let mut trace_level: std::ffi::c_int = 0;
            let _ = set_option(
                encoder,
                25, // ENCODER_OPTION_TRACE_LEVEL
                (&mut trace_level as *mut std::ffi::c_int).cast(),
            );

            let param = SEncParamBase {
                // Desktops, not camera pictures: sharp edges and text, and
                // most of the picture unchanged from one to the next.
                i_usage_type: 1, // SCREEN_CONTENT_REAL_TIME
                i_pic_width: width as std::ffi::c_int,
                i_pic_height: height as std::ffi::c_int,
                i_target_bitrate: bitrate.clamp(500_000, 20_000_000) as std::ffi::c_int,
                i_rc_mode: 1, // RC_BITRATE_MODE
                f_max_frame_rate: fps.max(1) as f32,
            };
            let rc = initialize(encoder, &param);
            if rc != 0 {
                (api.destroy_encoder)(encoder);
                return Err(format!("OpenH264 Initialize failed with code {rc}"));
            }

            // A keyframe at the start and when asked for; between those, only
            // the safety one (`SAFETY_KEYFRAME`).
            let mut idr_interval = (fps.max(1) * 30) as std::ffi::c_int;
            let _ = set_option(
                encoder,
                1, // ENCODER_OPTION_IDR_INTERVAL
                (&mut idr_interval as *mut std::ffi::c_int).cast(),
            );

            Ok(Self {
                encoder,
                width,
                height,
                i420_buf: Vec::new(),
                seq_header: Vec::new(),
                sent_first_frame: false,
            })
        }
    }

    pub(crate) fn request_keyframe(&self) -> bool {
        if self.encoder.is_null() {
            return false;
        }
        unsafe {
            let vtable = *(self.encoder as *const *const usize);
            let force_intra_frame: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                bool,
                std::ffi::c_int,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(6));
            force_intra_frame(self.encoder, true, -1) == 0
        }
    }

    /// Has every keyframe carry the same parameter sets, numbered alike. By
    /// itself OpenH264 numbers them anew each time.
    pub(crate) fn keep_parameter_sets(&self) -> bool {
        if self.encoder.is_null() {
            return false;
        }
        // SAFETY: the encoder is live, and the eighth entry of its table is
        // `SetOption`, which reads one int for this option.
        unsafe {
            let vtable = *(self.encoder as *const *const usize);
            let set_option: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                std::ffi::c_int,
                *mut std::ffi::c_void,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(7));
            let mut constant: std::ffi::c_int = 0; // CONSTANT_ID
            set_option(
                self.encoder,
                22, // ENCODER_OPTION_SPS_PPS_ID_STRATEGY
                (&mut constant as *mut std::ffi::c_int).cast(),
            ) == 0
        }
    }

    /// Leaves no picture out when much changes, which by itself OpenH264 does to
    /// keep to its bitrate.
    pub(crate) fn keep_every_picture(&self) -> bool {
        if self.encoder.is_null() {
            return false;
        }
        // SAFETY: the encoder is live, and the eighth entry of its table is
        // `SetOption`, which reads one bool for this option.
        unsafe {
            let vtable = *(self.encoder as *const *const usize);
            let set_option: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                std::ffi::c_int,
                *mut std::ffi::c_void,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(7));
            let mut skips = false;
            set_option(
                self.encoder,
                9, // ENCODER_OPTION_RC_FRAME_SKIP
                (&raw mut skips).cast(),
            ) == 0
        }
    }

    pub(crate) fn set_bitrate(&self, bitrate: u32) -> bool {
        if self.encoder.is_null() {
            return false;
        }
        unsafe {
            let vtable = *(self.encoder as *const *const usize);
            let set_option: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                std::ffi::c_int,
                *mut std::ffi::c_void,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(7));
            let target = bitrate.clamp(500_000, 20_000_000) as std::ffi::c_int;
            let mut info_all = SBitrateInfo {
                i_layer: 4, // SPATIAL_LAYER_ALL
                i_bitrate: target,
            };
            let mut info_0 = SBitrateInfo {
                i_layer: 0, // SPATIAL_LAYER_0
                i_bitrate: target,
            };
            let rc_all = set_option(
                self.encoder,
                5, // ENCODER_OPTION_BITRATE
                (&mut info_all as *mut SBitrateInfo).cast(),
            );
            let rc_0 = set_option(
                self.encoder,
                5, // ENCODER_OPTION_BITRATE
                (&mut info_0 as *mut SBitrateInfo).cast(),
            );
            rc_all == 0 || rc_0 == 0
        }
    }

    pub(crate) fn encode(
        &mut self,
        nv12: &[u8],
        hns: i64,
        _dur_hns: i64,
        stop: &AtomicBool,
    ) -> Result<Vec<(bool, Vec<u8>)>, String> {
        let w = self.width as usize;
        let h = self.height as usize;
        let y_size = w * h;
        let uv_size = y_size / 2;
        let expected = y_size + uv_size;
        if stop.load(Ordering::Relaxed) || nv12.len() < expected || self.encoder.is_null() {
            return Ok(Vec::new());
        }

        let quarter = y_size / 4;
        self.i420_buf.resize(expected, 0);
        self.i420_buf[..y_size].copy_from_slice(&nv12[..y_size]);
        {
            let (y_and_u, v_plane) = self.i420_buf.split_at_mut(y_size + quarter);
            let u_plane = &mut y_and_u[y_size..];
            let src_uv = &nv12[y_size..expected];
            for i in 0..quarter {
                u_plane[i] = src_uv[i * 2];
                v_plane[i] = src_uv[i * 2 + 1];
            }
        }

        unsafe {
            let api = openh264_enc_api().ok_or_else(|| "libopenh264 encoder unavailable".to_owned())?;
            let y_ptr = self.i420_buf.as_mut_ptr();
            let u_ptr = y_ptr.add(y_size);
            let v_ptr = y_ptr.add(y_size + quarter);
            let pic = SSourcePicture {
                i_color_format: 23, // videoFormatI420
                i_stride: [w as std::ffi::c_int, (w / 2) as std::ffi::c_int, (w / 2) as std::ffi::c_int, 0],
                p_data: [y_ptr, u_ptr, v_ptr, std::ptr::null_mut()],
                i_pic_width: w as std::ffi::c_int,
                i_pic_height: h as std::ffi::c_int,
                ui_time_stamp: hns / 10_000,
                b_psnr_y: false,
                b_psnr_u: false,
                b_psnr_v: false,
            };

            let vtable = *(self.encoder as *const *const usize);
            let mut raw = Vec::new();
            let e_frame_type: std::ffi::c_int;

            let mut bs_union: FrameBSInfo = std::mem::zeroed();
            let encode_frame: unsafe extern "C" fn(
                *mut std::ffi::c_void,
                *const SSourcePicture,
                *mut FrameBSInfo,
            ) -> std::ffi::c_int = std::mem::transmute(*vtable.add(4));

            let rc = encode_frame(self.encoder, &pic, &mut bs_union);
            if rc != 0 {
                return Err(format!("OpenH264 EncodeFrame failed: {rc}"));
            }

            if api.minor >= 3 && bs_union.v23.e_frame_type != 0 {
                let bs_info = &bs_union.v23;
                if bs_info.e_frame_type == 4 || bs_info.i_layer_num <= 0 {
                    return Ok(Vec::new());
                }
                e_frame_type = bs_info.e_frame_type;
                let layer_count = (bs_info.i_layer_num as usize).min(bs_info.s_layer_info.len());
                for layer in bs_info.s_layer_info.iter().take(layer_count) {
                    if layer.p_bs_buf.is_null()
                        || layer.p_nal_length_in_byte.is_null()
                        || layer.i_nal_count <= 0
                    {
                        continue;
                    }
                    let nal_lens =
                        std::slice::from_raw_parts(layer.p_nal_length_in_byte, layer.i_nal_count as usize);
                    let total_bytes: usize = nal_lens.iter().map(|&n| n.max(0) as usize).sum();
                    if total_bytes == 0 {
                        continue;
                    }
                    let layer_bytes = std::slice::from_raw_parts(layer.p_bs_buf, total_bytes);
                    if layer.ui_layer_type == 0 {
                        self.seq_header.clear();
                        self.seq_header.extend_from_slice(layer_bytes);
                    }
                    raw.extend_from_slice(layer_bytes);
                }
            } else {
                let bs_info = &bs_union.v20;
                if bs_info.e_frame_type == 4 || bs_info.i_layer_num <= 0 {
                    return Ok(Vec::new());
                }
                e_frame_type = bs_info.e_frame_type;
                let layer_count = (bs_info.i_layer_num as usize).min(bs_info.s_layer_info.len());
                for layer in bs_info.s_layer_info.iter().take(layer_count) {
                    if layer.p_bs_buf.is_null()
                        || layer.p_nal_length_in_byte.is_null()
                        || layer.i_nal_count <= 0
                    {
                        continue;
                    }
                    let nal_lens =
                        std::slice::from_raw_parts(layer.p_nal_length_in_byte, layer.i_nal_count as usize);
                    let total_bytes: usize = nal_lens.iter().map(|&n| n.max(0) as usize).sum();
                    if total_bytes == 0 {
                        continue;
                    }
                    let layer_bytes = std::slice::from_raw_parts(layer.p_bs_buf, total_bytes);
                    if layer.ui_layer_type == 0 {
                        self.seq_header.clear();
                        self.seq_header.extend_from_slice(layer_bytes);
                    }
                    raw.extend_from_slice(layer_bytes);
                }
            }

            if raw.is_empty() {
                return Ok(Vec::new());
            }

            let is_idr = !self.sent_first_frame || e_frame_type == 1 || has_h264_idr(&raw);
            let mut bytes = Vec::new();
            if is_idr && !has_h264_sps(&raw) && !self.seq_header.is_empty() {
                bytes.extend_from_slice(&self.seq_header);
            }
            bytes.extend_from_slice(&raw);
            self.sent_first_frame = true;
            Ok(vec![(is_idr, bytes)])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of 60 pictures come out, all of them noise, for which there are
    /// far too few bits.
    fn encoded(every: bool) -> Option<usize> {
        const SIDE: usize = 320;
        let mut encoder = OpenH264Encoder::new(SIDE as u32, SIDE as u32, 30, 500_000).ok()?;
        assert!(!every || encoder.keep_every_picture());
        let never = AtomicBool::new(false);
        let mut noise = 1u32;
        let mut count = 0;
        for picture in 0..60 {
            let mut next = || {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (noise >> 24) as u8
            };
            let nv12: Vec<u8> = (0..SIDE * SIDE * 3 / 2).map(|_| next()).collect();
            count += encoder.encode(&nv12, picture * 333_333, 0, &never).expect("encoded").len();
        }
        Some(count)
    }

    #[test]
    fn every_picture_comes_out_when_that_is_asked_for() {
        // Without the library there's nothing to try.
        let Some(some) = encoded(false) else { return };
        assert!(some < 60, "by itself it leaves pictures out");
        assert_eq!(encoded(true), Some(60));
    }
}
