// SPDX-License-Identifier: GPL-3.0-or-later
//! The encoder a screen goes through: in hardware through FFmpeg, or OpenH264.

use std::sync::atomic::AtomicBool;

use super::openh264::OpenH264Encoder;

pub(super) fn has_h264_idr(data: &[u8]) -> bool {
    data.windows(4).any(|w| w[..3] == [0, 0, 1] && (w[3] & 0x1f) == 5)
}

pub(super) fn has_h264_sps(data: &[u8]) -> bool {
    data.windows(4).any(|w| w[..3] == [0, 0, 1] && (w[3] & 0x1f) == 7)
}

#[cfg(test)]
fn hevc_nal_types(data: &[u8]) -> impl Iterator<Item = u8> + '_ {
    data.windows(4).filter_map(|w| (w[..3] == [0, 0, 1]).then_some((w[3] >> 1) & 0x3f))
}

#[cfg(test)]
pub(super) fn has_h265_irap(data: &[u8]) -> bool {
    hevc_nal_types(data).any(|kind| (16..=21).contains(&kind))
}

#[cfg(test)]
pub(super) fn has_h265_parameters(data: &[u8]) -> bool {
    let mut vps = false;
    let mut sps = false;
    let mut pps = false;
    for kind in hevc_nal_types(data) {
        match kind {
            32 => vps = true,
            33 => sps = true,
            34 => pps = true,
            _ => {}
        }
    }
    vps && sps && pps
}

/// The encoder a screen goes through: in hardware through FFmpeg when it
/// opens, else OpenH264.
pub(crate) enum Codec {
    OpenH264(OpenH264Encoder),
    #[cfg(linux_ffmpeg_video)]
    Hardware(crate::sys::video_encoder::Encoder),
}

/// Encodes a screen. A recording gets a keyframe every two seconds, to
/// seek in; the stream to a phone only at its start and when asked
/// (`new_for_stream`).
pub(crate) struct ScreenEncoder {
    codec: Codec,
    /// A keyframe at least this often, in 100 ns units.
    keyframe_every: Option<i64>,
    last_keyframe_hns: Option<i64>,
}

/// A recording's keyframes, in 100 ns units.
const RECORDING_KEYFRAME_EVERY: i64 = 2 * 10_000_000;

impl From<Codec> for ScreenEncoder {
    fn from(codec: Codec) -> Self {
        Self { codec, keyframe_every: None, last_keyframe_hns: None }
    }
}

impl Codec {
    fn new(codec: &str, width: u32, height: u32, fps: u32, bitrate: u32) -> Result<Self, String> {
        #[cfg(linux_ffmpeg_video)]
        match crate::sys::video_encoder::Encoder::new(codec, width, height, fps, bitrate) {
            Ok(encoder) => return Ok(Self::Hardware(encoder)),
            Err(error) if codec != "h264" => return Err(error),
            // Why, at info: hardware that never runs costs heat and frames.
            Err(error) => tracing::info!(%error, "Hardware H.264 unavailable; using OpenH264"),
        }
        if codec != "h264" {
            return Err("HEVC hardware encoding requires FFmpeg development libraries at build time".into());
        }
        OpenH264Encoder::new(width, height, fps, bitrate).map(Self::OpenH264)
    }
}

impl ScreenEncoder {
    /// An encoder for a recording: a keyframe every two seconds.
    pub(crate) fn new_for_codec(
        codec: &str,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
    ) -> Result<Self, String> {
        let codec = Codec::new(codec, width, height, fps, bitrate)?;
        Ok(Self { keyframe_every: Some(RECORDING_KEYFRAME_EVERY), ..Self::from(codec) })
    }

    /// An encoder for the stream to a phone: a keyframe at the start and
    /// when asked for, and none in between.
    pub(crate) fn new_for_stream(
        codec: &str,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
    ) -> Result<Self, String> {
        Codec::new(codec, width, height, fps, bitrate).map(Self::from)
    }

    #[cfg(linux_ffmpeg_video)]
    pub(super) fn next_encoder(
        &mut self,
        codec: &str,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
    ) -> bool {
        if let Codec::Hardware(encoder) = &mut self.codec {
            if encoder.next_device() {
                return true;
            }
            if codec == "h264"
                && let Ok(software) = OpenH264Encoder::new(width, height, fps, bitrate)
            {
                self.codec = Codec::OpenH264(software);
                return true;
            }
        }
        false
    }

    /// Whether this is OpenH264, in software.
    pub(crate) fn is_software(&self) -> bool {
        matches!(self.codec, Codec::OpenH264(_))
    }

    /// Which encoder this is, for the stats line: `OpenH264`, or the
    /// FFmpeg encoder and how it sets its rate.
    pub(crate) fn name(&self) -> String {
        match &self.codec {
            Codec::OpenH264(_) => "OpenH264".to_owned(),
            #[cfg(linux_ffmpeg_video)]
            Codec::Hardware(encoder) => encoder.backend(),
        }
    }

    pub(crate) fn request_keyframe(&self) -> bool {
        match &self.codec {
            Codec::OpenH264(encoder) => encoder.request_keyframe(),
            #[cfg(linux_ffmpeg_video)]
            Codec::Hardware(encoder) => encoder.request_keyframe(),
        }
    }

    /// Has every keyframe carry the same parameter sets, for a file that keeps
    /// them once. FFmpeg's encoders do so by themselves.
    pub(crate) fn keep_parameter_sets(&self) -> bool {
        match &self.codec {
            Codec::OpenH264(encoder) => encoder.keep_parameter_sets(),
            #[cfg(linux_ffmpeg_video)]
            Codec::Hardware(_) => true,
        }
    }

    /// Has every picture come out, for a video that's made at leisure. FFmpeg's
    /// encoders leave none out.
    pub(crate) fn keep_every_picture(&self) -> bool {
        match &self.codec {
            Codec::OpenH264(encoder) => encoder.keep_every_picture(),
            #[cfg(linux_ffmpeg_video)]
            Codec::Hardware(_) => true,
        }
    }

    pub(crate) fn set_bitrate(&self, bitrate: u32) -> bool {
        match &self.codec {
            Codec::OpenH264(encoder) => encoder.set_bitrate(bitrate),
            #[cfg(linux_ffmpeg_video)]
            Codec::Hardware(encoder) => encoder.set_bitrate(bitrate),
        }
    }

    pub(crate) fn encode(
        &mut self,
        nv12: &[u8],
        hns: i64,
        dur_hns: i64,
        stop: &AtomicBool,
    ) -> Result<Vec<(bool, Vec<u8>)>, String> {
        if let (Some(every), Some(last)) = (self.keyframe_every, self.last_keyframe_hns)
            && hns.saturating_sub(last) >= every
        {
            self.request_keyframe();
        }
        let packets = match &mut self.codec {
            Codec::OpenH264(encoder) => encoder.encode(nv12, hns, dur_hns, stop),
            #[cfg(linux_ffmpeg_video)]
            Codec::Hardware(encoder) => encoder.encode(nv12, hns, stop),
        }?;
        if packets.iter().any(|(keyframe, _)| *keyframe) {
            self.last_keyframe_hns = Some(hns);
        }
        Ok(packets)
    }
}

pub(super) fn new_pc_encoder(
    codec: &str,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
) -> Result<ScreenEncoder, String> {
    ScreenEncoder::new_for_stream(codec, width, height, fps, bitrate)
}

pub(super) fn new_pc_encoder_with_fallback(
    codec: &mut String,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
) -> Result<ScreenEncoder, String> {
    match new_pc_encoder(codec, width, height, fps, bitrate) {
        Ok(encoder) => Ok(encoder),
        Err(error) if codec == "h265" => {
            tracing::info!(%error, "HEVC screen encoder unavailable; using H.264");
            *codec = "h264".into();
            new_pc_encoder(codec, width, height, fps, bitrate)
        }
        Err(error) => Err(error),
    }
}
