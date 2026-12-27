// SPDX-License-Identifier: GPL-3.0-or-later
//! The cameras plugged into this PC, or built into it, read through the
//! kernel's own interface (V4L2): there's nothing to install, and nobody else
//! in between.

use std::{
    ffi::c_ulong,
    fs, io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    ptr,
    time::Duration,
};

mod kernel;
mod pixels;

use kernel::{Buffer, Capability, FormatInfo, IntervalInfo, PixelFormat, Rate, SizeInfo};
pub(crate) use pixels::{Format, Raw};

/// The largest side a camera's picture may have.
const MAX_SIDE: u32 = 8192;
/// More pictures a second than this are never asked for.
const MOST_FPS: u32 = 60;
/// So many pictures wait for us at most.
const BUFFERS: u32 = 4;
/// What's asked of a camera that lets any size be chosen.
const USUAL: [(u32, u32); 6] =
    [(3840, 2160), (2560, 1440), (1920, 1080), (1280, 720), (960, 540), (640, 480)];

/// The best way to get each kind of picture comes first.
const FORMATS: [(u32, Format); 5] = [
    (u32::from_le_bytes(*b"NV12"), Format::Nv12),
    (u32::from_le_bytes(*b"YUYV"), Format::Yuyv),
    (u32::from_le_bytes(*b"UYVY"), Format::Uyvy),
    (u32::from_le_bytes(*b"MJPG"), Format::Jpeg),
    (u32::from_le_bytes(*b"JPEG"), Format::Jpeg),
];

/// One way a camera can be asked for its pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    pub(crate) format: Format,
    code: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Device {
    path: PathBuf,
    /// The same the next time it's plugged in, in whatever order.
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) modes: Vec<Mode>,
}

/// Why there's nothing from a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// Another app has it.
    Busy,
    /// It was unplugged.
    Gone,
    /// This user may not use it.
    Forbidden,
    Failed(String),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            Some(libc::EBUSY) => Trouble::Busy,
            Some(libc::ENODEV | libc::ENXIO | libc::ENOENT) => Trouble::Gone,
            Some(libc::EACCES | libc::EPERM) => Trouble::Forbidden,
            _ => Trouble::Failed(error.to_string()),
        }
    }
}

fn open(path: &Path) -> io::Result<OwnedFd> {
    let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: a path that ends in a zero, and what comes back is ours.
    unsafe {
        let fd = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC);
        if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(OwnedFd::from_raw_fd(fd)) }
    }
}

/// # Safety
/// `request` must be one that reads and writes a `T`.
unsafe fn ask<T>(fd: &OwnedFd, request: c_ulong, about: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: as the caller says.
        if unsafe { libc::ioctl(fd.as_raw_fd(), request as _, ptr::from_mut(about)) } >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Text in a field of a fixed length.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
}

/// Some drivers say a camera's name twice, and cut the end off.
fn once(name: &str) -> String {
    match name.split_once(": ") {
        Some((first, again)) if first.starts_with(again.trim_end()) => first.to_owned(),
        _ => name.to_owned(),
    }
}

/// Asks for one after the other until there's no more; a driver that never
/// ends isn't believed.
fn each<T: Copy>(mut one: impl FnMut(u32) -> Option<T>) -> Vec<T> {
    (0..256).map_while(&mut one).collect()
}

/// The most pictures a second up to 30, or else the fewest above it.
fn usual_fps(offered: &[u32]) -> Option<u32> {
    let offered = || offered.iter().copied().filter(|fps| (1..=MOST_FPS).contains(fps));
    offered().filter(|fps| *fps <= 30).max().or_else(|| offered().min())
}

fn rates(fd: &OwnedFd, code: u32, (width, height): (u32, u32)) -> Vec<u32> {
    let all = each(|index| {
        let mut info = IntervalInfo { index, code, width, height, ..IntervalInfo::default() };
        // SAFETY: the request's own struct.
        unsafe { ask(fd, kernel::ENUM_FRAMEINTERVALS, &mut info) }.ok().map(|()| info)
    });
    match all.first() {
        // One that doesn't say sends what it likes.
        None => vec![30],
        Some(first) if first.kind != kernel::DISCRETE => {
            // From the shortest time between two pictures to the longest.
            let (most, least) = (first.values[0].per_second(), first.values[1].per_second());
            vec![30.clamp(least.min(most).max(1), most.max(1))]
        }
        Some(_) => all.iter().map(|info| info.values[0].per_second()).collect(),
    }
}

fn sizes(fd: &OwnedFd, code: u32) -> Vec<(u32, u32)> {
    let all = each(|index| {
        let mut info = SizeInfo { index, code, ..SizeInfo::default() };
        // SAFETY: the request's own struct.
        unsafe { ask(fd, kernel::ENUM_FRAMESIZES, &mut info) }.ok().map(|()| info)
    });
    match all.first() {
        None => Vec::new(),
        Some(first) if first.kind != kernel::DISCRETE => {
            let [least_w, most_w, step_w, least_h, most_h, step_h] = first.values;
            let fits = |side: u32, least: u32, most: u32, step: u32| {
                (least..=most).contains(&side) && (side - least).is_multiple_of(step.max(1))
            };
            let usual = USUAL.into_iter();
            usual
                .filter(|(w, h)| fits(*w, least_w, most_w, step_w) && fits(*h, least_h, most_h, step_h))
                .collect()
        }
        Some(_) => all.iter().map(|info| (info.values[0], info.values[1])).collect(),
    }
}

fn modes(fd: &OwnedFd) -> Vec<Mode> {
    let offered = each(|index| {
        let mut info = FormatInfo { index, kind: kernel::CAPTURE, ..FormatInfo::default() };
        // SAFETY: the request's own struct.
        unsafe { ask(fd, kernel::ENUM_FMT, &mut info) }.ok().map(|()| info.code)
    });
    let mut modes = Vec::new();
    for (code, format) in FORMATS.into_iter().filter(|(code, _)| offered.contains(code)) {
        let fits = |side: u32| (2..=MAX_SIDE).contains(&side);
        for (width, height) in sizes(fd, code).into_iter().filter(|(w, h)| fits(*w) && fits(*h)) {
            if let Some(fps) = usual_fps(&rates(fd, code, (width, height))) {
                modes.push(Mode { format, code, width, height, fps });
            }
        }
    }
    modes
}

/// The camera behind a device file, if it's one. Asking doesn't switch it on.
fn device(path: PathBuf) -> Option<Device> {
    let fd = open(&path).ok()?;
    let mut about = Capability::default();
    // SAFETY: the request's own struct.
    unsafe { ask(&fd, kernel::QUERYCAP, &mut about) }.ok()?;
    if !about.is_camera() {
        return None;
    }
    let (name, place) = (text(&about.card), text(&about.bus));
    let modes = modes(&fd);
    // An infrared camera, for signing in with a face, has none of these.
    (!modes.is_empty()).then(|| Device { path, id: format!("{name}@{place}"), name: once(&name), modes })
}

/// The cameras this PC has, without the one this app itself makes.
pub(crate) fn devices() -> Vec<Device> {
    let mut numbers: Vec<u32> = fs::read_dir("/sys/class/video4linux")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_prefix("video")?.parse().ok())
        .collect();
    numbers.sort_unstable();
    let ours = |device: &Device| device.name.contains(super::vcam::FRIENDLY_NAME);
    numbers
        .into_iter()
        .filter_map(|n| device(Path::new("/dev").join(format!("video{n}"))))
        .filter(|device| !ours(device))
        .collect()
}

/// The camera that was chosen before: the same one, or else one of the same
/// name, as it may be plugged in somewhere else now.
pub(crate) fn find<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    let name = |id: &'a str| id.rsplit_once('@').map_or(id, |(name, _)| name);
    let named = id.rsplit_once('@').map_or(id, |(name, _)| name);
    devices.iter().find(|d| d.id == id).or_else(|| devices.iter().find(|d| name(&d.id) == named))
}

impl Device {
    /// The size of its largest picture.
    pub(crate) fn largest(&self) -> Option<(u32, u32)> {
        self.modes
            .iter()
            .map(|mode| (mode.width, mode.height))
            .max_by_key(|(w, h)| u64::from(*w) * u64::from(*h))
    }

    /// The mode for a picture `height` pixels high: smooth, then no smaller
    /// if there is one, then no larger than it has to be, then the one that's
    /// least work.
    pub(crate) fn mode(&self, height: u32) -> Option<Mode> {
        self.modes.iter().copied().min_by_key(|mode| {
            let ease = FORMATS.iter().position(|(code, _)| *code == mode.code);
            let missing = height.saturating_sub(mode.height);
            (mode.fps < 20, missing, mode.height, u32::MAX - mode.width, u32::MAX - mode.fps, ease)
        })
    }
}

/// A piece of a camera's memory that we see as well.
struct Mapped {
    at: *mut libc::c_void,
    length: usize,
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: mapped by `map`, and nothing borrows it any more.
        unsafe { libc::munmap(self.at, self.length) };
    }
}

fn map(fd: &OwnedFd, buffer: &Buffer) -> io::Result<Mapped> {
    let length = buffer.length as usize;
    // SAFETY: a new mapping, wherever there's room.
    let at = unsafe {
        libc::mmap(
            ptr::null_mut(),
            length,
            libc::PROT_READ,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            libc::off_t::from(buffer.offset()),
        )
    };
    if at == libc::MAP_FAILED { Err(io::Error::last_os_error()) } else { Ok(Mapped { at, length }) }
}

/// A camera that's on. Dropping it switches it off.
pub(crate) struct Camera {
    /// Unmapped before the device is closed.
    buffers: Vec<Mapped>,
    fd: OwnedFd,
    pub(crate) mode: Mode,
    stride: usize,
}

// SAFETY: the mappings are this one's alone, on whichever thread it is.
unsafe impl Send for Camera {}

impl Camera {
    pub(crate) fn open(device: &Device, mode: Mode) -> Result<Self, Trouble> {
        let fd = open(&device.path)?;
        let wanted =
            PixelFormat { width: mode.width, height: mode.height, code: mode.code, ..PixelFormat::default() };
        let mut format = kernel::Format::new(wanted);
        // SAFETY: the request's own struct.
        unsafe { ask(&fd, kernel::S_FMT, &mut format) }?;
        let got = format.pixels;
        let fits = |side: u32| (2..=MAX_SIDE).contains(&side);
        if got.code != mode.code || !fits(got.width) || !fits(got.height) {
            return Err(Trouble::Failed("the camera changed its mind about its format".into()));
        }
        let mut rate = Rate::new(mode.fps);
        // One that can't be told sends what it likes.
        // SAFETY: the request's own struct.
        let _ = unsafe { ask(&fd, kernel::S_PARM, &mut rate) };

        let mut wanted =
            kernel::Buffers { count: BUFFERS, kind: kernel::CAPTURE, memory: kernel::MAPPED, rest: [0; 2] };
        // SAFETY: the request's own struct.
        unsafe { ask(&fd, kernel::REQBUFS, &mut wanted) }?;
        let mut buffers = Vec::new();
        for index in 0..wanted.count.min(32) {
            let mut buffer = Buffer::numbered(index);
            // SAFETY: the request's own struct.
            unsafe { ask(&fd, kernel::QUERYBUF, &mut buffer) }?;
            buffers.push(map(&fd, &buffer)?);
            // SAFETY: the request's own struct.
            unsafe { ask(&fd, kernel::QBUF, &mut buffer) }?;
        }
        if buffers.is_empty() {
            return Err(Trouble::Failed("the camera has no memory for its pictures".into()));
        }
        let mode = Mode { width: got.width, height: got.height, ..mode };
        let camera = Self { buffers, fd, mode, stride: got.stride as usize };
        let mut kind = kernel::CAPTURE.cast_signed();
        // SAFETY: this one reads a number.
        unsafe { ask(&camera.fd, kernel::STREAMON, &mut kind) }?;
        Ok(camera)
    }

    fn wait(&self, wait: Duration) -> Result<bool, Trouble> {
        let mut poll = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let wait = libc::c_int::try_from(wait.as_millis()).unwrap_or(libc::c_int::MAX);
        // SAFETY: one valid entry.
        match unsafe { libc::poll(&raw mut poll, 1, wait) } {
            ready if ready < 0 => match io::Error::last_os_error() {
                error if error.kind() == io::ErrorKind::Interrupted => Ok(false),
                error => Err(error.into()),
            },
            0 => Ok(false),
            _ if poll.revents & libc::POLLIN != 0 => Ok(true),
            _ => Err(Trouble::Gone),
        }
    }

    /// Takes a picture that's ready, if there's one.
    fn take(&self) -> Result<Option<Buffer>, Trouble> {
        let mut buffer = Buffer::numbered(0);
        // SAFETY: the request's own struct.
        match unsafe { ask(&self.fd, kernel::DQBUF, &mut buffer) } {
            Ok(()) => Ok(Some(buffer)),
            // Nothing yet, or a picture that got lost on the way.
            Err(error) if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EIO)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn give_back(&self, buffer: &mut Buffer) -> Result<(), Trouble> {
        // SAFETY: the request's own struct.
        unsafe { ask(&self.fd, kernel::QBUF, buffer) }.map_err(Trouble::from)
    }

    /// Waits up to `wait` for a picture and lets `see` look at the newest.
    /// Whether there was one.
    pub(crate) fn next(&mut self, wait: Duration, see: impl FnOnce(Raw<'_>)) -> Result<bool, Trouble> {
        if !self.wait(wait)? {
            return Ok(false);
        }
        let mut newest: Option<Buffer> = None;
        while let Some(next) = self.take()? {
            if let Some(mut late) = newest.replace(next) {
                self.give_back(&mut late)?;
            }
        }
        let Some(mut buffer) = newest else { return Ok(false) };
        let whole = self.buffers.get(buffer.index as usize).filter(|_| !buffer.is_broken());
        let seen = whole.is_some();
        if let Some(mapped) = whole {
            let length = (buffer.used as usize).min(mapped.length);
            // SAFETY: mapped for as long as `self` is there, and the camera
            // doesn't write to it before it's given back.
            let bytes = unsafe { std::slice::from_raw_parts(mapped.at.cast::<u8>(), length) };
            let now = crate::pc_mirror::monotonic_us();
            let at_us = buffer.taken_us().filter(|at| (now.saturating_sub(1_000_000)..=now).contains(at));
            let Mode { format, width, height, .. } = self.mode;
            see(Raw { format, width, height, stride: self.stride, bytes, at_us: at_us.unwrap_or(now) });
        }
        self.give_back(&mut buffer)?;
        Ok(seen)
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        let mut kind = kernel::CAPTURE.cast_signed();
        // SAFETY: this one reads a number. Closing the device does the rest.
        let _ = unsafe { ask(&self.fd, kernel::STREAMOFF, &mut kind) };
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A camera with these modes: format, width, height and pictures a second.
    pub(crate) fn camera(modes: &[(&[u8; 4], u32, u32, u32)]) -> Device {
        let mode = |(code, width, height, fps): &(&[u8; 4], u32, u32, u32)| {
            let code = u32::from_le_bytes(**code);
            let (_, format) = FORMATS.into_iter().find(|(known, _)| *known == code).expect("a known format");
            Mode { format, code, width: *width, height: *height, fps: *fps }
        };
        let modes = modes.iter().map(mode).collect();
        Device { path: PathBuf::new(), id: "Camera@usb-1".into(), name: "Camera".into(), modes }
    }

    #[test]
    fn the_mode_fits_what_its_for() {
        // The usual webcam: large pictures only as JPEG, or very slowly.
        let usual = camera(&[
            (b"YUYV", 640, 480, 30),
            (b"YUYV", 640, 360, 30),
            (b"YUYV", 1280, 720, 10),
            (b"YUYV", 1920, 1080, 5),
            (b"MJPG", 640, 480, 30),
            (b"MJPG", 1280, 720, 30),
            (b"MJPG", 1920, 1080, 30),
        ]);
        let mode =
            |device: &Device, height| device.mode(height).map(|m| (m.format, m.width, m.height, m.fps));
        assert_eq!(mode(&usual, 720), Some((Format::Jpeg, 1280, 720, 30)), "smooth comes first");
        assert_eq!(mode(&usual, 1080), Some((Format::Jpeg, 1920, 1080, 30)));
        assert_eq!(mode(&usual, 2160), Some((Format::Jpeg, 1920, 1080, 30)), "the most there is");
        assert_eq!(mode(&usual, 480), Some((Format::Yuyv, 640, 480, 30)), "nothing to unpack");
        // An old one, and one that's slow at everything.
        assert_eq!(mode(&camera(&[(b"YUYV", 640, 480, 30)]), 1080), Some((Format::Yuyv, 640, 480, 30)));
        let slow = camera(&[(b"YUYV", 640, 480, 15), (b"YUYV", 1280, 720, 10)]);
        assert_eq!(mode(&slow, 720), Some((Format::Yuyv, 1280, 720, 10)));
        // Of two that are as high, the wider one.
        let wide = camera(&[(b"MJPG", 960, 720, 30), (b"MJPG", 1280, 720, 30)]);
        assert_eq!(mode(&wide, 700), Some((Format::Jpeg, 1280, 720, 30)));
        assert_eq!(camera(&[]).mode(720), None);
    }

    #[test]
    fn thirty_a_second_is_enough() {
        assert_eq!(usual_fps(&[5, 30, 60, 120]), Some(30));
        assert_eq!(usual_fps(&[60, 50]), Some(50));
        assert_eq!(usual_fps(&[24, 15]), Some(24));
        assert_eq!(usual_fps(&[0, 90, 1000]), None);
    }

    #[test]
    fn a_camera_is_found_again_in_another_socket() {
        let mut two = [camera(&[]), camera(&[])];
        two[1].id = "Other@1@usb-2".into();
        assert_eq!(find(&two, "Camera@usb-1").map(|d| &*d.id), Some("Camera@usb-1"));
        assert_eq!(find(&two, "Camera@usb-7").map(|d| &*d.id), Some("Camera@usb-1"));
        assert_eq!(find(&two, "Other@1@usb-9").map(|d| &*d.id), Some("Other@1@usb-2"));
        assert_eq!(find(&two, "Gone@usb-1"), None);
    }

    #[test]
    fn text_ends_at_a_zero() {
        assert_eq!(text(b"HD Webcam \0rest"), "HD Webcam");
        assert_eq!(text(b"full"), "full");
        for (said, name) in [("HD Webcam: HD Web", "HD Webcam"), ("Cam: Front", "Cam: Front"), ("Cam", "Cam")]
        {
            assert_eq!(once(said), name);
        }
        assert_eq!(each(|n| (n < 3).then_some(n)), [0, 1, 2]);
        assert_eq!(each(Some).len(), 256, "a driver that never ends");
    }
}
