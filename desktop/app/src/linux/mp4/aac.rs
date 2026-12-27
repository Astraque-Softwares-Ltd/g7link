// SPDX-License-Identifier: GPL-3.0-or-later
//! A recording's sound as an AAC track, encoded in-process through the FFmpeg ABI
//! adapter.

use std::io::Read;

pub(super) struct EncodedAacTrack {
    pub(super) sample_rate: u32,
    pub(super) channels: u8,
    pub(super) frame_sizes: Vec<u32>,
    pub(super) payload: Vec<u8>,
}

#[cfg(linux_ffmpeg_video)]
unsafe extern "C" {
    fn g7link_video_aac_encoder_create(
        sample_rate: std::ffi::c_int,
        channels: std::ffi::c_int,
        bitrate: std::ffi::c_int,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> *mut std::ffi::c_void;
    fn g7link_video_aac_encoder_destroy(encoder: *mut std::ffi::c_void);
    fn g7link_video_aac_encoder_send(
        encoder: *mut std::ffi::c_void,
        pcm: *const i16,
        frames: usize,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> std::ffi::c_int;
    fn g7link_video_aac_encoder_receive(
        encoder: *mut std::ffi::c_void,
        bytes: *mut *const u8,
        length: *mut usize,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> std::ffi::c_int;
}

/// PCM frames read from the recording's sound file per call into the encoder.
#[cfg(linux_ffmpeg_video)]
const PCM_SLICE_FRAMES: usize = 4096;

/// Encodes 16-bit signed little-endian interleaved PCM (`pcm_s16le`) into raw AAC-LC packets
/// in-process using the FFmpeg ABI adapter (`linux_video_codec.cpp`). The PCM is read and
/// encoded a slice at a time; a trailing partial frame is dropped.
#[cfg(linux_ffmpeg_video)]
pub(super) fn encode_pcm_to_aac(
    rate: u32,
    channels: u8,
    mut pcm_s16le: impl Read,
) -> Option<EncodedAacTrack> {
    let ch = channels.clamp(1, 2) as usize;
    if rate == 0 {
        return None;
    }
    let slice_bytes = PCM_SLICE_FRAMES * ch * 2;
    let mut bytes = Vec::with_capacity(slice_bytes);
    let mut samples: Vec<i16> = Vec::with_capacity(PCM_SLICE_FRAMES * ch);
    let mut sent_frames = 0usize;

    unsafe {
        let mut error = [0 as std::ffi::c_char; 256];
        let enc = g7link_video_aac_encoder_create(
            rate as std::ffi::c_int,
            ch as std::ffi::c_int,
            128_000,
            error.as_mut_ptr(),
            error.len(),
        );
        if enc.is_null() {
            return None;
        }
        struct Guard(*mut std::ffi::c_void);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe { g7link_video_aac_encoder_destroy(self.0) };
            }
        }
        let guard = Guard(enc);

        let mut frame_sizes = Vec::new();
        let mut payload = Vec::new();
        // Takes every packet the encoder has ready; `false` on an error.
        let mut drain = |error: &mut [std::ffi::c_char; 256]| -> bool {
            loop {
                let mut ptr: *const u8 = std::ptr::null();
                let mut len = 0usize;
                let status = g7link_video_aac_encoder_receive(
                    guard.0,
                    &mut ptr,
                    &mut len,
                    error.as_mut_ptr(),
                    error.len(),
                );
                if status < 0 {
                    return false;
                }
                if status == 0 {
                    return true;
                }
                if !ptr.is_null() && len > 0 {
                    frame_sizes.push(len as u32);
                    payload.extend_from_slice(std::slice::from_raw_parts(ptr, len));
                }
            }
        };

        loop {
            bytes.clear();
            let filled = pcm_s16le.by_ref().take(slice_bytes as u64).read_to_end(&mut bytes).ok()?;
            let frames = filled / (ch * 2);
            if frames > 0 {
                let whole = &bytes[..frames * ch * 2];
                samples.clear();
                samples.extend(whole.as_chunks::<2>().0.iter().copied().map(i16::from_le_bytes));
                let sent = g7link_video_aac_encoder_send(
                    guard.0,
                    samples.as_ptr(),
                    frames,
                    error.as_mut_ptr(),
                    error.len(),
                );
                if sent < 0 || !drain(&mut error) {
                    return None;
                }
                sent_frames += frames;
            }
            if filled < slice_bytes {
                break;
            }
        }
        if sent_frames == 0 {
            return None;
        }
        let flushed =
            g7link_video_aac_encoder_send(guard.0, std::ptr::null(), 0, error.as_mut_ptr(), error.len());
        if flushed < 0 || !drain(&mut error) {
            return None;
        }
        if frame_sizes.is_empty() || payload.is_empty() {
            return None;
        }
        Some(EncodedAacTrack { sample_rate: rate, channels: ch as u8, frame_sizes, payload })
    }
}

#[cfg(not(linux_ffmpeg_video))]
pub(super) fn encode_pcm_to_aac(_rate: u32, _channels: u8, _pcm_s16le: impl Read) -> Option<EncodedAacTrack> {
    None
}

/// Sound encoded as it is recorded: 16-bit stereo in, AAC-LC frames of 1024
/// samples out.
#[derive(Debug)]
pub(crate) struct LiveAac {
    #[cfg(linux_ffmpeg_video)]
    encoder: std::ptr::NonNull<std::ffi::c_void>,
}

// SAFETY: the encoder keeps no thread-local state, and `&mut self` keeps its
// use to one thread at a time.
#[cfg(linux_ffmpeg_video)]
unsafe impl Send for LiveAac {}

impl LiveAac {
    /// Samples the encoder puts before the first real one.
    pub(crate) const PRIMING: u32 = 1024;

    #[cfg(linux_ffmpeg_video)]
    pub(crate) fn new(rate: u32, bitrate: u32) -> Result<Self, String> {
        let number = |value: u32| i32::try_from(value).map_err(|_| "Sound setting is too large".to_owned());
        let mut error = [0 as std::ffi::c_char; 256];
        // SAFETY: the settings are copied, and only the error buffer is written.
        let encoder = unsafe {
            g7link_video_aac_encoder_create(
                number(rate)?,
                2,
                number(bitrate)?,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        let encoder = std::ptr::NonNull::new(encoder).ok_or_else(|| said(&error))?;
        Ok(Self { encoder })
    }

    #[cfg(not(linux_ffmpeg_video))]
    pub(crate) fn new(_rate: u32, _bitrate: u32) -> Result<Self, String> {
        Err("sound needs FFmpeg's development libraries at build time".into())
    }

    /// Encodes `pcm` (left and right in turn), giving each frame that's ready
    /// to `frame`. An empty `pcm` ends the sound: what's left comes out.
    #[cfg(linux_ffmpeg_video)]
    pub(crate) fn encode(&mut self, pcm: &[i16], mut frame: impl FnMut(&[u8])) -> Result<(), String> {
        let mut error = [0 as std::ffi::c_char; 256];
        let samples = if pcm.is_empty() { std::ptr::null() } else { pcm.as_ptr() };
        // SAFETY: `pcm` holds that many pairs and is copied during the call.
        let sent = unsafe {
            g7link_video_aac_encoder_send(
                self.encoder.as_ptr(),
                samples,
                pcm.len() / 2,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if sent < 0 {
            return Err(said(&error));
        }
        loop {
            let (mut bytes, mut length) = (std::ptr::null(), 0);
            // SAFETY: the pointers are to locals, and the encoder is live.
            let got = unsafe {
                g7link_video_aac_encoder_receive(
                    self.encoder.as_ptr(),
                    &mut bytes,
                    &mut length,
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            match got {
                0 => return Ok(()),
                // SAFETY: the packet stays valid until the next receive.
                1.. if !bytes.is_null() => frame(unsafe { std::slice::from_raw_parts(bytes, length) }),
                1.. => {}
                _ => return Err(said(&error)),
            }
        }
    }

    #[cfg(not(linux_ffmpeg_video))]
    pub(crate) fn encode(&mut self, _pcm: &[i16], _frame: impl FnMut(&[u8])) -> Result<(), String> {
        Err("no sound encoder".into())
    }
}

#[cfg(linux_ffmpeg_video)]
impl Drop for LiveAac {
    fn drop(&mut self) {
        // SAFETY: this is its only owner.
        unsafe { g7link_video_aac_encoder_destroy(self.encoder.as_ptr()) };
    }
}

#[cfg(linux_ffmpeg_video)]
pub(super) fn said(error: &[std::ffi::c_char]) -> String {
    // SAFETY: the buffer starts as zeros and the native side ends what it writes.
    unsafe { std::ffi::CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()
}

pub(super) fn aac_lc_audio_specific_config(sample_rate: u32, channels: u8) -> [u8; 2] {
    let freq_idx: u8 = match sample_rate {
        96_000 => 0,
        88_200 => 1,
        64_000 => 2,
        48_000 => 3,
        44_100 => 4,
        32_000 => 5,
        24_000 => 6,
        22_050 => 7,
        16_000 => 8,
        12_000 => 9,
        11_025 => 10,
        8_000 => 11,
        7_350 => 12,
        _ => 3,
    };
    let ch = channels.clamp(1, 2);
    let b0 = (2u8 << 3) | ((freq_idx >> 1) & 0x07);
    let b1 = ((freq_idx & 0x01) << 7) | ((ch & 0x0F) << 3);
    [b0, b1]
}
