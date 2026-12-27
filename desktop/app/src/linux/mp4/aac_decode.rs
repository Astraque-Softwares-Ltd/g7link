// SPDX-License-Identifier: GPL-3.0-or-later
//! AAC-LC frames back to 16-bit sound, through the FFmpeg ABI adapter.

#[cfg(any(linux_ffmpeg_video, test))]
use super::aac::aac_lc_audio_specific_config;

#[cfg(linux_ffmpeg_video)]
unsafe extern "C" {
    fn g7link_video_aac_decoder_create(
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> *mut std::ffi::c_void;
    fn g7link_video_aac_decoder_destroy(decoder: *mut std::ffi::c_void);
    fn g7link_video_aac_decoder_send(
        decoder: *mut std::ffi::c_void,
        bytes: *const u8,
        length: usize,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> std::ffi::c_int;
    fn g7link_video_aac_decoder_receive(
        decoder: *mut std::ffi::c_void,
        pcm: *mut *const i16,
        frames: *mut usize,
        sample_rate: *mut std::ffi::c_int,
        channels: *mut std::ffi::c_int,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> std::ffi::c_int;
}

/// Decodes a track frame by frame. Each frame needs the one before it, so the
/// first after a jump only prepares the next.
#[derive(Debug)]
pub(crate) struct AacDecoder {
    #[cfg(linux_ffmpeg_video)]
    decoder: std::ptr::NonNull<std::ffi::c_void>,
    #[cfg(linux_ffmpeg_video)]
    channels: u8,
    /// The two bytes that describe the track.
    #[cfg(linux_ffmpeg_video)]
    config: [u8; 2],
    #[cfg(linux_ffmpeg_video)]
    frame: Vec<u8>,
}

// SAFETY: the decoder keeps no thread-local state, and `&mut self` keeps its
// use to one thread at a time.
#[cfg(linux_ffmpeg_video)]
unsafe impl Send for AacDecoder {}

impl AacDecoder {
    #[cfg(linux_ffmpeg_video)]
    pub(crate) fn new(rate: u32, channels: u8) -> Result<Self, String> {
        let mut error = [0 as std::ffi::c_char; 256];
        // SAFETY: only the error buffer is written.
        let decoder = unsafe { g7link_video_aac_decoder_create(error.as_mut_ptr(), error.len()) };
        let decoder = std::ptr::NonNull::new(decoder).ok_or_else(|| super::aac::said(&error))?;
        let config = aac_lc_audio_specific_config(rate, channels);
        Ok(Self { decoder, channels: channels.clamp(1, 2), config, frame: Vec::new() })
    }

    #[cfg(not(linux_ffmpeg_video))]
    pub(crate) fn new(_rate: u32, _channels: u8) -> Result<Self, String> {
        Err("sound needs FFmpeg's development libraries at build time".into())
    }

    /// The samples a frame gives, the channels in turn.
    #[cfg(linux_ffmpeg_video)]
    pub(crate) fn decode(&mut self, frame: &[u8]) -> Result<Vec<i16>, String> {
        let header = adts(self.config, frame.len()).ok_or("a sound frame is too long")?;
        self.frame.clear();
        self.frame.extend_from_slice(&header);
        self.frame.extend_from_slice(frame);
        let mut error = [0 as std::ffi::c_char; 256];
        // SAFETY: the frame is copied during the call.
        let sent = unsafe {
            g7link_video_aac_decoder_send(
                self.decoder.as_ptr(),
                self.frame.as_ptr(),
                self.frame.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if sent < 0 {
            return Err(super::aac::said(&error));
        }
        let mut samples = Vec::with_capacity(2048);
        loop {
            let (mut pcm, mut count, mut rate, mut channels) = (std::ptr::null(), 0, 0, 0);
            // SAFETY: the pointers are to locals, and the decoder is live.
            let got = unsafe {
                g7link_video_aac_decoder_receive(
                    self.decoder.as_ptr(),
                    &mut pcm,
                    &mut count,
                    &mut rate,
                    &mut channels,
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            match got {
                0 => return Ok(samples),
                1.. if !pcm.is_null() && channels == i32::from(self.channels) => {
                    // SAFETY: that many samples stay valid until the next receive.
                    let pcm = unsafe { std::slice::from_raw_parts(pcm, count * usize::from(self.channels)) };
                    samples.extend_from_slice(pcm);
                }
                1.. => {}
                _ => return Err(super::aac::said(&error)),
            }
        }
    }

    #[cfg(not(linux_ffmpeg_video))]
    pub(crate) fn decode(&mut self, _frame: &[u8]) -> Result<Vec<i16>, String> {
        Err("no sound decoder".into())
    }
}

#[cfg(linux_ffmpeg_video)]
impl Drop for AacDecoder {
    fn drop(&mut self) {
        // SAFETY: this is its only owner.
        unsafe { g7link_video_aac_decoder_destroy(self.decoder.as_ptr()) };
    }
}

/// The header that makes a frame of `length` bytes stand for itself.
#[cfg(any(linux_ffmpeg_video, test))]
fn adts(config: [u8; 2], length: usize) -> Option<[u8; 7]> {
    let whole = u16::try_from(length + 7).ok().filter(|whole| *whole < 1 << 13)?;
    let kind = (config[0] >> 3).wrapping_sub(1) & 3;
    let rate = (config[0] & 7) << 1 | config[1] >> 7;
    let channels = config[1] >> 3 & 0x0F;
    Some([
        0xFF,
        0xF1,
        kind << 6 | (rate & 0x0F) << 2 | channels >> 2 & 1,
        (channels & 3) << 6 | (whole >> 11) as u8,
        (whole >> 3) as u8,
        (whole << 5) as u8 | 0x1F,
        0xFC,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::mp4::LiveAac;

    #[test]
    fn a_frame_says_what_it_is_and_how_long() {
        let header = adts(aac_lc_audio_specific_config(48_000, 2), 0x155).expect("it fits");
        assert_eq!(header[..3], [0xFF, 0xF1, 0x4C], "AAC-LC at 48 kHz");
        let length =
            usize::from(header[3] & 3) << 11 | usize::from(header[4]) << 3 | usize::from(header[5]) >> 5;
        assert_eq!((header[3] >> 6, length), (2, 0x155 + 7));
        assert!(adts([0x11, 0x90], 8192).is_none());
    }

    /// Nothing to check on a computer without FFmpeg.
    #[test]
    fn what_was_encoded_is_heard_again() {
        let (Ok(mut encoder), Ok(mut decoder)) = (LiveAac::new(48_000, 160_000), AacDecoder::new(48_000, 2))
        else {
            return;
        };
        let wave = |n: usize| ((n as f32 * 0.05).sin() * 9000.0) as i16;
        let pcm: Vec<i16> = (0..48_000).flat_map(|n| [wave(n), -wave(n)]).collect();
        let mut frames = Vec::new();
        encoder.encode(&pcm, |frame| frames.push(frame.to_vec())).expect("encoded");
        encoder.encode(&[], |frame| frames.push(frame.to_vec())).expect("ended");
        let mut heard = Vec::new();
        for frame in &frames {
            heard.extend(decoder.decode(frame).expect("decoded"));
        }
        assert_eq!(heard.len(), frames.len() * 2048, "every frame gives its samples at once");
        let after = LiveAac::PRIMING as usize * 2;
        let off =
            heard[after..after + 80_000].iter().zip(&pcm).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs());
        assert!(off.max().unwrap_or(0) < 1500, "it's the same sound");
    }
}
