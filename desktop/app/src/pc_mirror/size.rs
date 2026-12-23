// SPDX-License-Identifier: GPL-3.0-or-later
//! How large a stream's picture is, and the bitrate it's given.

/// The lowest bitrate the stream backs off to on a slow link (encoders
/// go no lower), when the phone asked for the data saver's rate or less.
pub(super) const MIN_BITRATE: u32 = 500_000;
/// The most any stream is given.
pub(super) const MAX_BITRATE: u32 = 20_000_000;
/// The data saver's rate (the phone's 1280 setting), and the least a sharp
/// picture is given before backing off.
pub(super) const SAVER_BITRATE: u32 = 4_000_000;
/// The sharp picture's floor: the link measure misjudges a quiet stream
/// (it times the phone's reports, not the link), and backing off below this
/// on its word blurred every keyframe.
const SHARP_MIN_BITRATE: u32 = 2_000_000;
/// The most a sharp picture is given: 1440p at 30 frames a second.
pub(super) const SHARP_MAX_BITRATE: u32 = 16_000_000;
/// The longest side the phone gets. Larger screens are scaled down to it;
/// 1440p and 2560 x 1600 come whole, which H.264 level 5.1 covers at up to 60
/// frames a second.
pub(crate) const MAX_EDGE: u32 = 2560;
/// The longest side when OpenH264 encodes, in software. It can't hold 30
/// frames a second at 1440p on a laptop: on an i5-10210U it takes 24 to 28
/// ms a frame there (over 100 ms for a keyframe), before capture and colour
/// conversion, against 12 to 15 ms at 1080p.
pub(super) const SOFTWARE_MAX_EDGE: u32 = 1920;

/// The size a `src_w` x `src_h` picture is encoded at, its longer side at
/// most `max_size` (and [`MAX_EDGE`]). A picture that fits keeps its own
/// size, an odd side padded by one to even (4:2:0 needs it); the encoder
/// crops its own block padding. Never rounded down to a block size and
/// never scaled up: either would resample every pixel and soften the text.
/// A larger picture is scaled to fit, to the nearest even size.
pub(crate) fn target_dimensions(src_w: u32, src_h: u32, max_size: u32) -> (u32, u32) {
    let max_edge = u64::from(max_size.clamp(320, MAX_EDGE));
    let sw = u64::from(src_w.max(64));
    let sh = u64::from(src_h.max(64));
    let longest = sw.max(sh);
    let (w, h) = if longest <= max_edge {
        ((sw + 1) & !1, (sh + 1) & !1)
    } else {
        let fit = |side: u64| ((side * max_edge + longest / 2) / longest) & !1;
        (fit(sw), fit(sh))
    };
    // At most MAX_EDGE + 1 on a side, so these always fit.
    (u32::try_from(w.max(64)).unwrap_or(MAX_EDGE), u32::try_from(h.max(64)).unwrap_or(MAX_EDGE))
}

/// What's captured for a picture encoded at `encoded` (from
/// [`target_dimensions`]): the picture itself when it fits, at its own size,
/// else the scaled size. Where it is smaller, the encoded frame repeats its
/// last column and row.
pub(crate) fn picture_dimensions(src_w: u32, src_h: u32, encoded: (u32, u32)) -> (u32, u32) {
    (src_w.clamp(1, encoded.0), src_h.clamp(1, encoded.1))
}

/// The bitrate a sharp `width` x `height` picture at `fps` needs: 8 Mbit/s
/// for 1080p at 30 frames a second and in proportion to the pixels sent,
/// so about 14 for 1440p; never under the data saver's rate (small screens
/// still need their text sharp) nor over [`SHARP_MAX_BITRATE`].
pub(crate) fn bitrate_for(width: u32, height: u32, fps: u32) -> u32 {
    const AT_1080P30: u64 = 8_000_000;
    let pixels = u64::from(width) * u64::from(height) * u64::from(fps.max(1));
    let rate = pixels * AT_1080P30 / (1920 * 1080 * 30);
    u32::try_from(rate.clamp(u64::from(SAVER_BITRATE), u64::from(SHARP_MAX_BITRATE)))
        .unwrap_or(SHARP_MAX_BITRATE)
}

/// The most a stream encoded at `width` x `height` is given when the phone
/// asked for `asked`: what its size needs, up to what was asked. The data
/// saver asks for its own rate, and gets exactly that.
pub(crate) fn stream_bitrate(asked: u32, width: u32, height: u32, fps: u32) -> u32 {
    asked.clamp(MIN_BITRATE, MAX_BITRATE).min(bitrate_for(width, height, fps))
}

/// The least a stream backs off to on a slow link: the sharp picture's
/// floor, or the old one when the phone asked for the data saver's rate.
pub(crate) fn bitrate_floor(asked: u32) -> u32 {
    if asked > SAVER_BITRATE { SHARP_MIN_BITRATE } else { MIN_BITRATE }
}

/// A stream's size: what's captured, and what's encoded (even, and at
/// least as large; see [`picture_dimensions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamSize {
    pub(crate) picture: (u32, u32),
    pub(crate) encoded: (u32, u32),
}

impl StreamSize {
    pub(crate) fn new(src_w: u32, src_h: u32, max_size: u32) -> Self {
        let encoded = target_dimensions(src_w, src_h, max_size);
        Self { picture: picture_dimensions(src_w, src_h, encoded), encoded }
    }
}
