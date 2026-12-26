// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's side of a camera: the structs and requests of
//! `linux/videodev2.h` that are used here, on 64-bit Linux.

use std::ffi::c_ulong;

/// Pictures come from it, one plane each.
pub(super) const CAPTURE: u32 = 1;
/// Its memory is mapped.
pub(super) const MAPPED: u32 = 1;
/// Of sizes and rates: one after the other, not a range.
pub(super) const DISCRETE: u32 = 1;

const CAN_CAPTURE: u32 = 0x1;
const CAN_STREAM: u32 = 0x0400_0000;
/// Only a part of a camera, to be put together by someone who knows it.
const IS_A_PART: u32 = 0x2000_0000;
const HAS_DEVICE_CAPS: u32 = 0x8000_0000;

const BROKEN: u32 = 0x40;
const CLOCK_MASK: u32 = 0xE000;
const CLOCK_MONOTONIC: u32 = 0x2000;

const fn request(direction: c_ulong, number: c_ulong, size: usize) -> c_ulong {
    direction << 30 | (size as c_ulong) << 16 | 0x56 << 8 | number
}
const WRITE: c_ulong = 1;
const READ: c_ulong = 2;

pub(super) const QUERYCAP: c_ulong = request(READ, 0, size_of::<Capability>());
pub(super) const ENUM_FMT: c_ulong = request(READ | WRITE, 2, size_of::<FormatInfo>());
pub(super) const S_FMT: c_ulong = request(READ | WRITE, 5, size_of::<Format>());
pub(super) const REQBUFS: c_ulong = request(READ | WRITE, 8, size_of::<Buffers>());
pub(super) const QUERYBUF: c_ulong = request(READ | WRITE, 9, size_of::<Buffer>());
pub(super) const QBUF: c_ulong = request(READ | WRITE, 15, size_of::<Buffer>());
pub(super) const DQBUF: c_ulong = request(READ | WRITE, 17, size_of::<Buffer>());
pub(super) const STREAMON: c_ulong = request(WRITE, 18, size_of::<i32>());
pub(super) const STREAMOFF: c_ulong = request(WRITE, 19, size_of::<i32>());
pub(super) const S_PARM: c_ulong = request(READ | WRITE, 22, size_of::<Rate>());
pub(super) const ENUM_FRAMESIZES: c_ulong = request(READ | WRITE, 74, size_of::<SizeInfo>());
pub(super) const ENUM_FRAMEINTERVALS: c_ulong = request(READ | WRITE, 75, size_of::<IntervalInfo>());

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Capability {
    driver: [u8; 16],
    pub(super) card: [u8; 32],
    pub(super) bus: [u8; 32],
    version: u32,
    all: u32,
    /// Of this device file alone.
    own: u32,
    rest: [u32; 3],
}

impl Capability {
    pub(super) fn is_camera(&self) -> bool {
        let can = if self.all & HAS_DEVICE_CAPS != 0 { self.own } else { self.all };
        can & CAN_CAPTURE != 0 && can & CAN_STREAM != 0 && can & IS_A_PART == 0
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct FormatInfo {
    pub(super) index: u32,
    pub(super) kind: u32,
    pub(super) flags: u32,
    pub(super) description: [u8; 32],
    pub(super) code: u32,
    pub(super) rest: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SizeInfo {
    pub(super) index: u32,
    pub(super) code: u32,
    pub(super) kind: u32,
    /// One size, or the least, the most and the step of the width and then of
    /// the height.
    pub(super) values: [u32; 6],
    pub(super) rest: [u32; 2],
}

/// The time between two pictures, in seconds.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Interval {
    pub(super) over: u32,
    pub(super) under: u32,
}

impl Interval {
    /// 0 for one that makes no sense.
    pub(super) fn per_second(self) -> u32 {
        let half = self.over / 2;
        self.under.saturating_add(half).checked_div(self.over).unwrap_or(0)
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct IntervalInfo {
    pub(super) index: u32,
    pub(super) code: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) kind: u32,
    /// One, or the shortest, the longest and the step.
    pub(super) values: [Interval; 3],
    pub(super) rest: [u32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PixelFormat {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) code: u32,
    /// Any order of rows; cameras send whole pictures.
    pub(super) field: u32,
    pub(super) stride: u32,
    pub(super) size: u32,
    pub(super) rest: [u32; 6],
}

#[repr(C, align(8))]
#[derive(Debug, Clone, Copy)]
pub(super) struct Format {
    kind: u32,
    gap: u32,
    pub(super) pixels: PixelFormat,
    rest: [u32; 38],
}

impl Format {
    pub(super) fn new(pixels: PixelFormat) -> Self {
        Self { kind: CAPTURE, gap: 0, pixels, rest: [0; 38] }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Rate {
    kind: u32,
    can: u32,
    mode: u32,
    interval: Interval,
    rest: [u32; 46],
}

impl Rate {
    pub(super) fn new(fps: u32) -> Self {
        Self { kind: CAPTURE, can: 0, mode: 0, interval: Interval { over: 1, under: fps }, rest: [0; 46] }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Buffers {
    pub(super) count: u32,
    pub(super) kind: u32,
    pub(super) memory: u32,
    pub(super) rest: [u32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Buffer {
    pub(super) index: u32,
    kind: u32,
    /// The bytes that are the picture's.
    pub(super) used: u32,
    flags: u32,
    field: u32,
    gap: u32,
    seconds: i64,
    micros: i64,
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    /// Where it's mapped from, in the first half.
    place: [u32; 2],
    pub(super) length: u32,
    rest: [u32; 3],
}

impl Buffer {
    pub(super) fn numbered(index: u32) -> Self {
        Self {
            index,
            kind: CAPTURE,
            used: 0,
            flags: 0,
            field: 0,
            gap: 0,
            seconds: 0,
            micros: 0,
            timecode: [0; 4],
            sequence: 0,
            memory: MAPPED,
            place: [0; 2],
            length: 0,
            rest: [0; 3],
        }
    }

    pub(super) fn offset(&self) -> u32 {
        self.place[0]
    }

    pub(super) fn is_broken(&self) -> bool {
        self.flags & BROKEN != 0
    }

    /// When the picture was taken, if that's on the monotonic clock.
    pub(super) fn taken_us(&self) -> Option<u64> {
        let on_the_clock = self.flags & CLOCK_MASK == CLOCK_MONOTONIC;
        let us = self.seconds.checked_mul(1_000_000)?.checked_add(self.micros)?;
        on_the_clock.then_some(us).and_then(|us| u64::try_from(us).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a C program with the kernel's header says.
    #[test]
    fn the_requests_are_the_kernels() {
        assert_eq!(QUERYCAP, 0x8068_5600);
        assert_eq!(ENUM_FMT, 0xC040_5602);
        assert_eq!(ENUM_FRAMESIZES, 0xC02C_564A);
        assert_eq!(ENUM_FRAMEINTERVALS, 0xC034_564B);
        assert_eq!(S_FMT, 0xC0D0_5605);
        assert_eq!(S_PARM, 0xC0CC_5616);
        assert_eq!(REQBUFS, 0xC014_5608);
        assert_eq!(QUERYBUF, 0xC058_5609);
        assert_eq!(QBUF, 0xC058_560F);
        assert_eq!(DQBUF, 0xC058_5611);
        assert_eq!((STREAMON, STREAMOFF), (0x4004_5612, 0x4004_5613));
    }

    #[test]
    fn the_fields_are_where_the_kernel_has_them() {
        use std::mem::offset_of;
        assert_eq!((offset_of!(Capability, card), offset_of!(Capability, bus)), (16, 48));
        assert_eq!((offset_of!(Capability, all), offset_of!(Capability, own)), (84, 88));
        assert_eq!(offset_of!(FormatInfo, code), 44);
        assert_eq!((offset_of!(SizeInfo, kind), offset_of!(SizeInfo, values)), (8, 12));
        assert_eq!(offset_of!(IntervalInfo, width), 8);
        assert_eq!((offset_of!(IntervalInfo, kind), offset_of!(IntervalInfo, values)), (16, 20));
        assert_eq!(offset_of!(Format, pixels), 8);
        assert_eq!(offset_of!(Rate, interval), 12);
        assert_eq!((offset_of!(Buffer, used), offset_of!(Buffer, flags)), (8, 12));
        assert_eq!((offset_of!(Buffer, seconds), offset_of!(Buffer, memory)), (24, 60));
        assert_eq!((offset_of!(Buffer, place), offset_of!(Buffer, length)), (64, 72));
    }

    #[test]
    fn only_a_whole_camera_counts() {
        let about = |all, own| Capability { all, own, ..Capability::default() }.is_camera();
        assert!(about(CAN_CAPTURE | CAN_STREAM, 0), "an old driver");
        assert!(about(HAS_DEVICE_CAPS | CAN_CAPTURE | CAN_STREAM, CAN_CAPTURE | CAN_STREAM));
        let whole = HAS_DEVICE_CAPS | CAN_CAPTURE | CAN_STREAM;
        assert!(!about(whole, 0x0080_0000 | CAN_STREAM), "what a webcam says about its pictures");
        assert!(!about(whole, CAN_CAPTURE | CAN_STREAM | IS_A_PART));
        assert!(!about(HAS_DEVICE_CAPS | 2, 2 | CAN_STREAM), "a loopback nobody sends to");
    }

    #[test]
    fn a_rate_is_rounded() {
        let rate = |over, under| Interval { over, under }.per_second();
        assert_eq!((rate(1, 30), rate(1001, 30_000), rate(333_333, 10_000_000)), (30, 30, 30));
        assert_eq!((rate(0, 30), rate(1, 0), rate(2, 15)), (0, 0, 8));
    }
}
