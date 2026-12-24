// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, c_int, c_uchar, c_void};
use std::io::{Error, ErrorKind, Result};
use std::ptr;
use std::sync::OnceLock;

mod backend;
mod convert;
mod stream;
#[cfg(test)]
mod tests;

use backend::{Backend, OpenH264BufferInfo, avcodec_api, openh264_api};
pub use convert::to_bgrx;
use convert::{extract_avframe_picture, i420_to_nv12_picture};
use stream::{parse_h264_sps_colors, split_annexb_nals};

#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub plane_rows: usize,
    pub nv12: Vec<u8>,
    pub colors: Colors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Colors {
    pub bt601: bool,
    pub full_range: bool,
}

impl Colors {
    fn coefficients(self) -> (i32, i32, i32, i32, i32) {
        match (self.bt601, self.full_range) {
            (false, false) => (298, 459, -55, -136, 541), // BT.709 limited
            (false, true) => (256, 403, -48, -120, 475),  // BT.709 full
            (true, false) => (298, 409, -100, -208, 516), // BT.601 limited
            (true, true) => (256, 359, -88, -183, 454),   // BT.601 full
        }
    }
}

#[derive(Debug)]
pub struct Decoder {
    codec_name: &'static str,
    backend: Backend,
    stream_colors: Option<Colors>,
}

pub(crate) fn ensure_mf_started() -> Result<()> {
    Ok(())
}

impl Decoder {
    pub fn new_for_codec(codec: &str) -> Result<Decoder> {
        ensure_mf_started()?;
        let (codec_name, c_name) = if codec.eq_ignore_ascii_case("hevc") || codec.eq_ignore_ascii_case("h265")
        {
            ("hevc", c"hevc")
        } else if codec.eq_ignore_ascii_case("av1") {
            ("av1", c"av1")
        } else {
            ("h264", c"h264")
        };

        if let Some(backend) = Self::try_new_avcodec(c_name) {
            return Ok(Decoder { codec_name, backend, stream_colors: None });
        }

        if codec_name == "h264"
            && let Some(backend) = Self::try_new_openh264()
        {
            return Ok(Decoder { codec_name, backend, stream_colors: None });
        }

        Err(Error::new(
            ErrorKind::Unsupported,
            format!("no native Linux video decoder available for {codec_name}"),
        ))
    }

    fn try_new_openh264() -> Option<Backend> {
        let api = openh264_api()?;
        unsafe {
            let mut dec: *mut c_void = ptr::null_mut();
            if (api.create_decoder)(&mut dec) != 0 || dec.is_null() {
                return None;
            }
            let vtable = *(dec as *const *const usize);
            let initialize: unsafe extern "C" fn(*mut c_void, *const u8) -> c_int =
                std::mem::transmute(*vtable.add(0));
            let param = [0u8; 64];
            if initialize(dec, param.as_ptr()) != 0 {
                (api.destroy_decoder)(dec);
                return None;
            }
            Some(Backend::OpenH264 { dec })
        }
    }

    fn try_new_avcodec(c_name: &CStr) -> Option<Backend> {
        let api = avcodec_api()?;
        unsafe {
            let codec = (api.avcodec_find_decoder_by_name)(c_name.as_ptr());
            if codec.is_null() {
                return None;
            }
            let mut ctx = (api.avcodec_alloc_context3)(codec);
            if ctx.is_null() {
                return None;
            }
            if let Some(opt_set_int) = api.av_opt_set_int {
                // AV_CODEC_FLAG_LOW_DELAY = 1 << 19; threads = 1 avoids multi-frame buffering delay.
                let _ = opt_set_int(ctx, c"flags".as_ptr(), 1 << 19, 0);
                let _ = opt_set_int(ctx, c"threads".as_ptr(), 1, 0);
            }
            if (api.avcodec_open2)(ctx, codec, ptr::null_mut()) < 0 {
                (api.avcodec_free_context)(&mut ctx);
                return None;
            }
            let mut pkt = (api.av_packet_alloc)();
            let mut frame = (api.av_frame_alloc)();
            if pkt.is_null() || frame.is_null() {
                if !frame.is_null() {
                    (api.av_frame_free)(&mut frame);
                }
                if !pkt.is_null() {
                    (api.av_packet_free)(&mut pkt);
                }
                (api.avcodec_free_context)(&mut ctx);
                return None;
            }
            Some(Backend::AvCodec { ctx, pkt, frame })
        }
    }

    pub fn new_gpu(codec: &str) -> Result<Decoder> {
        #[cfg(linux_ffmpeg_video)]
        match super::video_decoder::Decoder::new(codec) {
            Ok(decoder) => {
                return Ok(Self {
                    codec_name: if codec == "h265" || codec == "hevc" { "hevc" } else { "h264" },
                    backend: Backend::Native(decoder),
                    stream_colors: None,
                });
            }
            Err(error) => tracing::debug!(%error, codec, "Linux hardware decoder unavailable"),
        }
        Self::new_for_codec(codec)
    }

    pub fn on_gpu(&self) -> bool {
        #[cfg(linux_ffmpeg_video)]
        if let Backend::Native(decoder) = &self.backend {
            return decoder.on_gpu();
        }
        false
    }

    pub fn codec(&self) -> &str {
        self.codec_name
    }

    pub fn decode(&mut self, data: &[u8], _time_us: u64) -> Result<Vec<Picture>> {
        if data.is_empty() {
            return Ok(Vec::new());
        }
        if self.codec_name == "h264"
            && let Some(colors) = parse_h264_sps_colors(data)
        {
            self.stream_colors = Some(colors);
        }
        let stream_colors = self.stream_colors;
        #[cfg(linux_ffmpeg_video)]
        if let Backend::Native(decoder) = &mut self.backend {
            match decoder.decode(data) {
                Ok(pictures) => return Ok(pictures),
                Err(error) => {
                    if decoder.next_device() {
                        return Err(error);
                    }
                    tracing::warn!(%error, codec = self.codec_name, "Video decoder failed; trying another software decoder");
                    if let Ok(mut software) = Self::new_for_codec(self.codec_name) {
                        software.stream_colors = stream_colors;
                        *self = software;
                    }
                    return Err(error);
                }
            }
        }
        match &mut self.backend {
            #[cfg(linux_ffmpeg_video)]
            Backend::Native(_) => unreachable!("native decoding handled above"),
            Backend::OpenH264 { dec } => Self::decode_openh264(*dec, data, stream_colors),
            Backend::AvCodec { ctx, pkt, frame } => {
                Self::decode_avcodec(*ctx, *pkt, *frame, data, stream_colors)
            }
        }
    }

    fn decode_openh264(dec: *mut c_void, data: &[u8], stream_colors: Option<Colors>) -> Result<Vec<Picture>> {
        let _api =
            openh264_api().ok_or_else(|| Error::new(ErrorKind::Unsupported, "OpenH264 unavailable"))?;
        let mut pictures = Vec::new();
        // OpenH264's DecodeFrameNoDelay processes one NAL or a full access unit; feeding each
        // Annex-B NAL unit in order guarantees SPS, PPS, SEI, and IDR/slice NALs in a single
        // packet are all consumed cleanly.
        for nal in split_annexb_nals(data) {
            unsafe {
                let vtable = *(dec as *const *const usize);
                let decode_frame_no_delay: unsafe extern "C" fn(
                    *mut c_void,
                    *const c_uchar,
                    c_int,
                    *mut *mut c_uchar,
                    *mut OpenH264BufferInfo,
                ) -> c_int = std::mem::transmute(*vtable.add(3));
                let mut dst: [*mut c_uchar; 3] = [ptr::null_mut(); 3];
                let mut info: OpenH264BufferInfo = std::mem::zeroed();
                let rc =
                    decode_frame_no_delay(dec, nal.as_ptr(), nal.len() as c_int, dst.as_mut_ptr(), &mut info);
                if rc != 0 {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        format!("OpenH264 decode error 0x{rc:x}"),
                    ));
                }
                if info.buffer_status == 1
                    && info.width > 0
                    && info.height > 0
                    && !dst[0].is_null()
                    && !dst[1].is_null()
                    && !dst[2].is_null()
                    && let Some(pic) = i420_to_nv12_picture(
                        dst[0],
                        dst[1],
                        dst[2],
                        info.width as u32,
                        info.height as u32,
                        info.y_stride.max(info.width) as usize,
                        info.uv_stride.max(info.width / 2) as usize,
                        stream_colors.unwrap_or_default(),
                    )
                {
                    pictures.push(pic);
                }
            }
        }
        Ok(pictures)
    }

    fn decode_avcodec(
        ctx: *mut c_void,
        pkt: *mut c_void,
        frame: *mut c_void,
        data: &[u8],
        stream_colors: Option<Colors>,
    ) -> Result<Vec<Picture>> {
        let api =
            avcodec_api().ok_or_else(|| Error::new(ErrorKind::Unsupported, "libavcodec unavailable"))?;
        unsafe {
            let alloc_rc = (api.av_new_packet)(pkt, data.len() as c_int);
            if alloc_rc < 0 {
                return Err(Error::new(ErrorKind::OutOfMemory, "av_new_packet failed"));
            }
            // In FFmpeg AVPacket (libavcodec 58..61), `data` pointer is at offset 0x18 and `size` at 0x20.
            let pkt_data_ptr = *(pkt.byte_add(0x18) as *const *mut u8);
            if pkt_data_ptr.is_null() {
                (api.av_packet_unref)(pkt);
                return Err(Error::new(ErrorKind::InvalidData, "null AVPacket buffer"));
            }
            ptr::copy_nonoverlapping(data.as_ptr(), pkt_data_ptr, data.len());
            let send_rc = (api.avcodec_send_packet)(ctx, pkt);
            (api.av_packet_unref)(pkt);
            if send_rc < 0 {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    format!("avcodec_send_packet failed ({send_rc})"),
                ));
            }

            let mut pictures = Vec::new();
            loop {
                let recv_rc = (api.avcodec_receive_frame)(ctx, frame);
                if recv_rc < 0 {
                    break;
                }
                if let Some(pic) = extract_avframe_picture(frame, stream_colors) {
                    pictures.push(pic);
                }
                (api.av_frame_unref)(frame);
            }
            Ok(pictures)
        }
    }

    pub fn flush(&mut self) {
        match &mut self.backend {
            #[cfg(linux_ffmpeg_video)]
            Backend::Native(decoder) => decoder.flush(),
            Backend::AvCodec { ctx, .. } => {
                if let Some(api) = avcodec_api()
                    && !ctx.is_null()
                {
                    unsafe {
                        (api.avcodec_flush_buffers)(*ctx);
                    }
                }
            }
            Backend::OpenH264 { dec } => {
                if openh264_api().is_some() && !dec.is_null() {
                    unsafe {
                        let vtable = *(*dec as *const *const usize);
                        let initialize: unsafe extern "C" fn(*mut c_void, *const u8) -> c_int =
                            std::mem::transmute(*vtable.add(0));
                        let uninitialize: unsafe extern "C" fn(*mut c_void) -> c_int =
                            std::mem::transmute(*vtable.add(1));
                        let _ = uninitialize(*dec);
                        let param = [0u8; 64];
                        let _ = initialize(*dec, param.as_ptr());
                    }
                }
            }
        }
    }
}

pub(crate) fn supports_hevc_hardware() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| Decoder::new_gpu("h265").is_ok_and(|decoder| decoder.on_gpu()))
}
