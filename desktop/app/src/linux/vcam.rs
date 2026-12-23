// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux Virtual Camera (`v4l2loopback`) discovery, registration, and
//! shared-memory-to-V4L2 YUYV frame output for `"G7 Link Webcam"`.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::OpenOptionsExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use g7link_vcam::{DEFAULT_MAPPING_NAME, LOCAL_MAPPING_NAME, SharedFrameMapping};

pub const FRIENDLY_NAME: &str = "G7 Link Webcam";
pub const REGISTER_ARG: &str = "--register-vcam";
pub const UNREGISTER_ARG: &str = "--unregister-vcam";

const MODULES_LOAD_CONF: &str = "/etc/modules-load.d/g7link-vcam.conf";
const MODPROBE_CONF: &str = "/etc/modprobe.d/g7link-vcam.conf";

const V4L2_BUF_TYPE_VIDEO_OUTPUT: u32 = 2;
const V4L2_PIX_FMT_YUYV: u32 = 0x5659_5559; // 'Y' 'U' 'Y' 'V'
const V4L2_FIELD_NONE: u32 = 1;
const V4L2_COLORSPACE_SMPTE170M: u32 = 1;
/// `_IOWR('V', 5, struct v4l2_format)` where `sizeof(struct v4l2_format) == 208` (`0xD0`).
const VIDIOC_S_FMT: libc::c_ulong = 0xC0D0_5605;
/// `_IOW('V', 90, struct v4l2_event_subscription)`, 32 bytes.
const VIDIOC_SUBSCRIBE_EVENT: libc::c_ulong = 0x4020_565A;
/// `_IOR('V', 89, struct v4l2_event)`, 136 bytes.
const VIDIOC_DQEVENT: libc::c_ulong = 0x8088_5659;
/// v4l2loopback's `V4L2_EVENT_PRI_CLIENT_USAGE`: a program started or stopped taking pictures.
const EVENT_CLIENT_USAGE: u32 = 0x0800_0000 + 0x08E0_0001;
/// Asks for an event right away that says how it is now.
const V4L2_EVENT_SUB_FL_SEND_INITIAL: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct V4l2PixFormat {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    priv_: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
}

#[repr(C)]
struct V4l2Format {
    type_: u32,
    _pad: u32,
    pix: V4l2PixFormat,
    _rest: [u8; 200 - std::mem::size_of::<V4l2PixFormat>()],
}

#[repr(C)]
#[derive(Default)]
struct V4l2EventSubscription {
    type_: u32,
    id: u32,
    flags: u32,
    reserved: [u32; 5],
}

#[repr(C)]
struct V4l2Event {
    type_: u32,
    _pad: u32,
    /// The union's bytes; the first four are the count here.
    data: [u8; 64],
    pending: u32,
    sequence: u32,
    timestamp: [i64; 2],
    id: u32,
    reserved: [u32; 8],
}

/// Locates a `v4l2loopback` `/dev/videoN` device node by inspecting `/sys/class/video4linux`.
pub fn find_v4l2loopback_device() -> Option<PathBuf> {
    find_v4l2loopback_in_sysfs(Path::new("/sys"), Path::new("/dev"))
}

/// Testable helper that scans `<sysfs_root>/class/video4linux/video*` and `<dev_root>/video*`.
pub fn find_v4l2loopback_in_sysfs(sysfs_root: &Path, dev_root: &Path) -> Option<PathBuf> {
    let v4l_dir = sysfs_root.join("class/video4linux");
    if let Ok(entries) = fs::read_dir(&v4l_dir) {
        let mut candidates: Vec<(u8, String, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let dev_name = file_name.to_string_lossy().into_owned();
            if !dev_name.starts_with("video") {
                continue;
            }
            let dev_node = dev_root.join(&dev_name);
            if !dev_node.exists() {
                continue;
            }
            let Ok(card_name) = fs::read_to_string(entry.path().join("name")) else {
                continue;
            };
            let lower = card_name.to_ascii_lowercase();
            if lower.contains("g7link") || lower.contains("g7 link") {
                candidates.push((0, dev_name, dev_node));
            } else if lower.contains("dummy video device") || lower.contains("v4l2loopback") {
                candidates.push((1, dev_name, dev_node));
            }
        }
        // Never one by another name: that's a real camera, or another app's.
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        return candidates.into_iter().next().map(|(_, _, node)| node);
    }
    None
}

fn has_v4l2loopback_module_installed() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    *INSTALLED.get_or_init(|| {
        if let Ok(release) = fs::read_to_string("/proc/sys/kernel/osrelease") {
            let rel = release.trim();
            for root in ["/lib/modules", "/usr/lib/modules"] {
                let dep = Path::new(root).join(rel).join("modules.dep");
                if let Ok(contents) = fs::read_to_string(&dep)
                    && contents.contains("v4l2loopback")
                {
                    return true;
                }
            }
        }
        for bin in ["/sbin/modinfo", "/usr/sbin/modinfo", "modinfo"] {
            if let Ok(status) = Command::new(bin)
                .arg("v4l2loopback")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                && status.success()
            {
                return true;
            }
        }
        false
    })
}

/// Returns the active `v4l2loopback` device node, module sysfs directory, or `modprobe` binary
/// when `v4l2loopback` is loaded or installed on this Linux host.
pub fn dll_path() -> Option<PathBuf> {
    if let Some(dev) = find_v4l2loopback_device() {
        return Some(dev);
    }
    let sys_mod = PathBuf::from("/sys/module/v4l2loopback");
    if sys_mod.exists() {
        return Some(sys_mod);
    }
    if !has_v4l2loopback_module_installed() {
        return None;
    }
    for candidate in ["/sbin/modprobe", "/usr/sbin/modprobe", "/bin/modprobe", "/usr/bin/modprobe"] {
        let p = PathBuf::from(candidate);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Returns `true` if `v4l2loopback` is currently loaded in the kernel or exposes a loopback node.
pub fn is_registered() -> bool {
    find_v4l2loopback_device().is_some() || PathBuf::from("/sys/module/v4l2loopback").exists()
}

fn run_modprobe(args: &[&str]) -> Result<(), String> {
    let bins = ["/sbin/modprobe", "/usr/sbin/modprobe", "modprobe"];
    let mut last_err = String::from("modprobe not found");
    for bin in bins {
        match Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
        {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                last_err =
                    if stderr.is_empty() { format!("{bin} exited with {}", out.status) } else { stderr };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

fn write_config_nofollow(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o644)
        .open(path)
    {
        let _ = f.write_all(content);
    }
}

/// Loads `v4l2loopback` with `"G7 Link Webcam"` and writes persistent module config files.
pub fn register_module() -> Result<(), String> {
    write_config_nofollow(Path::new(MODULES_LOAD_CONF), b"v4l2loopback\n");
    write_config_nofollow(
        Path::new(MODPROBE_CONF),
        format!("options v4l2loopback exclusive_caps=1 card_label=\"{FRIENDLY_NAME}\"\n").as_bytes(),
    );

    run_modprobe(&["v4l2loopback", "exclusive_caps=1", &format!("card_label={FRIENDLY_NAME}")])
}

/// Removes persistent `v4l2loopback` config files and unloads the kernel module.
pub fn unregister_module() -> Result<(), String> {
    let _ = fs::remove_file(MODULES_LOAD_CONF);
    let _ = fs::remove_file(MODPROBE_CONF);
    run_modprobe(&["-r", "v4l2loopback"])
}

/// Launches `g7link-desktop <arg>` under `pkexec` and invokes `on_done` when it exits.
pub fn run_elevated(arg: &'static str, on_done: impl FnOnce(bool) + Send + 'static) {
    thread::spawn(move || {
        let Ok(exe) = std::env::current_exe() else {
            on_done(false);
            return;
        };
        let ok = super::elevated::run_elevated(&exe, &[arg]).is_ok_and(|code| code == 0);
        on_done(ok);
    });
}

/// Converts top-down BGRX (`width * height * 4`) to packed YUYV 4:2:2 (`even_width * height * 2`)
/// using BT.601 studio-swing integer math.
pub fn bgrx_to_yuyv(bgrx: &[u8], width: u32, height: u32, yuyv: &mut Vec<u8>) {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || bgrx.len() < w.saturating_mul(h).saturating_mul(4) {
        yuyv.clear();
        return;
    }
    let even_w = (w + 1) & !1;
    let total_bytes = even_w * h * 2;
    yuyv.resize(total_bytes, 0);

    for y in 0..h {
        let src_row = &bgrx[y * w * 4..(y + 1) * w * 4];
        let dst_row = &mut yuyv[y * even_w * 2..(y + 1) * even_w * 2];
        for pair in 0..(even_w / 2) {
            let x0 = pair * 2;
            let x1 = (x0 + 1).min(w - 1);

            let b0 = i32::from(src_row[x0 * 4]);
            let g0 = i32::from(src_row[x0 * 4 + 1]);
            let r0 = i32::from(src_row[x0 * 4 + 2]);

            let b1 = i32::from(src_row[x1 * 4]);
            let g1 = i32::from(src_row[x1 * 4 + 1]);
            let r1 = i32::from(src_row[x1 * 4 + 2]);

            let y0 = (((66 * r0 + 129 * g0 + 25 * b0 + 128) >> 8) + 16).clamp(16, 235) as u8;
            let y1 = (((66 * r1 + 129 * g1 + 25 * b1 + 128) >> 8) + 16).clamp(16, 235) as u8;

            let r_avg = (r0 + r1) >> 1;
            let g_avg = (g0 + g1) >> 1;
            let b_avg = (b0 + b1) >> 1;

            let u = (((-38 * r_avg - 74 * g_avg + 112 * b_avg + 128) >> 8) + 128).clamp(16, 240) as u8;
            let v = (((112 * r_avg - 94 * g_avg - 18 * b_avg + 128) >> 8) + 128).clamp(16, 240) as u8;

            let dst_off = pair * 4;
            dst_row[dst_off] = y0;
            dst_row[dst_off + 1] = u;
            dst_row[dst_off + 2] = y1;
            dst_row[dst_off + 3] = v;
        }
    }
}

/// Active Linux `v4l2loopback` feeder handle.
pub struct VirtualCameraHandle {
    stop: Arc<AtomicBool>,
    /// Ends the worker's wait at once; without it the worker only waits briefly.
    wake: Option<Arc<OwnedFd>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl std::fmt::Debug for VirtualCameraHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VirtualCameraHandle").field("running", &!self.stop.load(Ordering::Relaxed)).finish()
    }
}

impl VirtualCameraHandle {
    /// Spawns the `"vcam-v4l2"` background worker that reads BGRX frames from
    /// [`SharedFrameMapping`] and writes YUYV frames into the `v4l2loopback` device node.
    pub fn start() -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = stop.clone();
        let wake = new_wake().map(Arc::new);
        let wake_worker = wake.clone();
        let worker = thread::Builder::new()
            .name("vcam-v4l2".into())
            .spawn(move || v4l2_worker_loop(&stop_worker, wake_worker.as_deref()))
            .map_err(|e| format!("spawn vcam-v4l2 thread: {e}"))?;
        Ok(Self { stop, wake, worker: Some(worker) })
    }
}

impl Drop for VirtualCameraHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(wake) = &self.wake {
            let one = 1u64;
            // SAFETY: an eventfd takes writes of eight bytes, and `one` is eight bytes that live through the call.
            unsafe { libc::write(wake.as_raw_fd(), (&raw const one).cast(), 8) };
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn configure_v4l2_yuyv(fd: i32, width: u32, height: u32) -> bool {
    let even_w = (width + 1) & !1;
    let stride = even_w * 2;
    let sizeimage = stride * height;
    let mut fmt = V4l2Format {
        type_: V4L2_BUF_TYPE_VIDEO_OUTPUT,
        _pad: 0,
        pix: V4l2PixFormat {
            width: even_w,
            height,
            pixelformat: V4L2_PIX_FMT_YUYV,
            field: V4L2_FIELD_NONE,
            bytesperline: stride,
            sizeimage,
            colorspace: V4L2_COLORSPACE_SMPTE170M,
            priv_: 0,
            flags: 0,
            ycbcr_enc: 0,
            quantization: 0,
            xfer_func: 0,
        },
        _rest: [0u8; 200 - std::mem::size_of::<V4l2PixFormat>()],
    };
    // SAFETY: `VIDIOC_S_FMT` is called on a valid V4L2 device file descriptor with a properly
    // sized `v4l2_format` structure.
    unsafe { libc::ioctl(fd, VIDIOC_S_FMT, &raw mut fmt) == 0 }
}

fn new_wake() -> Option<OwnedFd> {
    // SAFETY: no pointers; a descriptor that isn't negative is new and ours alone.
    unsafe {
        let fd = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
    }
}

/// Whether a program is taking pictures from the camera, as the driver last said. Until it says
/// nobody is, the card is sent as if someone were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watched {
    /// This driver doesn't say, or can't be heard any more.
    Unsaid,
    /// The driver will say, and hasn't yet.
    Unknown,
    No,
    Yes,
}

impl Watched {
    /// What's known once the driver was asked to say.
    fn asked(taken: bool) -> Self {
        if taken { Self::Unknown } else { Self::Unsaid }
    }

    /// What's known after an event of `type_`; `count` is 0 when nobody watches.
    fn heard(self, type_: u32, count: u32) -> Self {
        match (type_, count) {
            (EVENT_CLIENT_USAGE, 0) => Self::No,
            (EVENT_CLIENT_USAGE, _) => Self::Yes,
            _ => self,
        }
    }

    /// How long the card stands before it's sent again. Nobody watching, one a second is only there to notice
    /// a device that went away; a program that starts watching ends the wait.
    fn send_every(self, can_wake: bool) -> Duration {
        match self {
            Self::No if can_wake => Duration::from_secs(1),
            _ => Duration::from_millis(100),
        }
    }

    /// How long until the card is drawn again, for a phone with a new name.
    fn redraw_every(self) -> Duration {
        match self {
            Self::No => Duration::from_secs(30),
            _ => Duration::from_secs(2),
        }
    }
}

/// Asks the driver to say when programs start and stop watching.
fn watch_clients(fd: i32) -> Watched {
    let mut subscription = V4l2EventSubscription {
        type_: EVENT_CLIENT_USAGE,
        flags: V4L2_EVENT_SUB_FL_SEND_INITIAL,
        ..Default::default()
    };
    // SAFETY: `fd` is an open V4L2 device and the struct has the size the request number names.
    Watched::asked(unsafe { libc::ioctl(fd, VIDIOC_SUBSCRIBE_EVENT, &raw mut subscription) } == 0)
}

/// Waits until the card is due again, someone starts or stops watching, or the app stops the camera.
fn wait_idle(device: i32, wake: Option<&OwnedFd>, watched: Watched) -> Watched {
    let none = -1;
    let mut fds = [
        libc::pollfd {
            fd: if watched == Watched::Unsaid { none } else { device },
            events: libc::POLLPRI,
            revents: 0,
        },
        libc::pollfd { fd: wake.map_or(none, AsRawFd::as_raw_fd), events: libc::POLLIN, revents: 0 },
    ];
    let wait = i32::try_from(watched.send_every(wake.is_some()).as_millis()).unwrap_or(100);
    // SAFETY: `fds` is an array of two that outlives the call; negative descriptors are skipped.
    if unsafe { libc::poll(fds.as_mut_ptr(), 2, wait) } <= 0 {
        return watched;
    }
    let said = fds[0].revents;
    if said & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
        // It would end every wait at once from now on.
        thread::sleep(Watched::Unsaid.send_every(false));
        return Watched::Unsaid;
    }
    if said & libc::POLLPRI == 0 {
        return watched;
    }
    let mut event = V4l2Event {
        type_: 0,
        _pad: 0,
        data: [0; 64],
        pending: 0,
        sequence: 0,
        timestamp: [0; 2],
        id: 0,
        reserved: [0; 8],
    };
    // SAFETY: an event is waiting, so this returns at once; the struct has the size the request number names.
    if unsafe { libc::ioctl(device, VIDIOC_DQEVENT, &raw mut event) } != 0 {
        thread::sleep(Watched::Unsaid.send_every(false));
        return Watched::Unsaid;
    }
    let [a, b, c, d, ..] = event.data;
    watched.heard(event.type_, u32::from_ne_bytes([a, b, c, d]))
}

fn v4l2_worker_loop(stop: &AtomicBool, wake: Option<&OwnedFd>) {
    const OUT_W: u32 = 1280;
    const OUT_H: u32 = 720;
    // While the phone isn't streaming, the "Start the webcam" card is drawn
    // once, redrawn now and then for a new phone name, and sent again only as
    // often as someone could notice (`Watched`).

    let mut mapping: Option<SharedFrameMapping> = None;
    let mut v4l2_file: Option<fs::File> = None;
    let mut configured_dims: Option<(u32, u32)> = None;
    let mut bgrx = Vec::new();
    let mut yuyv = Vec::new();
    let mut last_ts: Option<(bool, u64)> = None;
    let mut idle_drawn_at: Option<std::time::Instant> = None;
    let mut watched = Watched::Unsaid;

    while !stop.load(Ordering::Acquire) {
        if mapping.is_none() {
            mapping = SharedFrameMapping::open_or_create(DEFAULT_MAPPING_NAME)
                .or_else(|_| SharedFrameMapping::open_or_create(LOCAL_MAPPING_NAME))
                .ok();
        }

        if v4l2_file.is_none()
            && let Some(dev_path) = find_v4l2loopback_device()
            && let Ok(file) = OpenOptions::new().read(true).write(true).open(&dev_path)
        {
            watched = watch_clients(file.as_raw_fd());
            v4l2_file = Some(file);
            configured_dims = None;
            last_ts = None;
        }

        let (Some(map), Some(dev)) = (mapping.as_ref(), v4l2_file.as_mut()) else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };

        if bgrx.len() != (OUT_W * OUT_H * 4) as usize {
            bgrx.resize((OUT_W * OUT_H * 4) as usize, 0);
        }

        // The frame sent last, still there: nothing to copy, scale or send.
        if let Some(ts) = map.live_timestamp()
            && last_ts == Some((true, ts))
        {
            thread::sleep(Duration::from_millis(8));
            continue;
        }

        // Still idle, and the card was drawn moments ago: send it again as it is.
        if last_ts == Some((false, 0))
            && configured_dims == Some((OUT_W, OUT_H))
            && map.live_timestamp().is_none()
            && idle_drawn_at.is_some_and(|at| at.elapsed() < watched.redraw_every())
        {
            if dev.write_all(&yuyv).is_err() {
                v4l2_file = None;
                configured_dims = None;
                thread::sleep(Duration::from_millis(50));
            } else {
                watched = wait_idle(dev.as_raw_fd(), wake, watched);
            }
            continue;
        }

        let state = map.read_bgrx(OUT_W, OUT_H, &mut bgrx);
        idle_drawn_at = (!state.0).then(std::time::Instant::now);
        if state.0 && last_ts == Some(state) {
            thread::sleep(Duration::from_millis(8));
            continue;
        }
        last_ts = Some(state);

        if configured_dims != Some((OUT_W, OUT_H)) {
            let _ = configure_v4l2_yuyv(dev.as_raw_fd(), OUT_W, OUT_H);
            configured_dims = Some((OUT_W, OUT_H));
        }

        bgrx_to_yuyv(&bgrx, OUT_W, OUT_H, &mut yuyv);
        if dev.write_all(&yuyv).is_err() {
            v4l2_file = None;
            configured_dims = None;
            thread::sleep(Duration::from_millis(50));
        } else if !state.0 {
            watched = wait_idle(dev.as_raw_fd(), wake, watched);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v4l2_format_struct_has_kernel_abi_size() {
        assert_eq!(std::mem::size_of::<V4l2Format>(), 208);
    }

    #[test]
    fn v4l2_event_structs_have_the_size_their_requests_name() {
        let named = |request: libc::c_ulong| ((request >> 16) & 0x3FFF) as usize;
        assert_eq!(std::mem::size_of::<V4l2EventSubscription>(), named(VIDIOC_SUBSCRIBE_EVENT));
        assert_eq!(std::mem::size_of::<V4l2Event>(), named(VIDIOC_DQEVENT));
        assert_eq!(std::mem::offset_of!(V4l2Event, data), 8);
    }

    #[test]
    fn the_card_is_only_sent_slowly_when_the_driver_says_nobody_watches() {
        let usual = Duration::from_millis(100);
        for watched in [Watched::Unsaid, Watched::Unknown, Watched::Yes] {
            assert_eq!(watched.send_every(true), usual, "{watched:?}");
            assert_eq!(watched.redraw_every(), Watched::Yes.redraw_every(), "{watched:?}");
        }
        assert_eq!(Watched::No.send_every(true), Duration::from_secs(1));
        // Nothing could end the wait when the app closes.
        assert_eq!(Watched::No.send_every(false), usual);
    }

    #[test]
    fn nobody_watches_only_once_the_driver_says_so() {
        assert_eq!(Watched::asked(false), Watched::Unsaid);
        let asked = Watched::asked(true);
        assert_eq!(asked, Watched::Unknown);

        // The first event, sent at once or when a program starts or stops watching.
        assert_eq!(asked.heard(EVENT_CLIENT_USAGE, 0), Watched::No);
        assert_eq!(asked.heard(EVENT_CLIENT_USAGE, 1), Watched::Yes);
        // Later ones, and events about something else.
        assert_eq!(Watched::No.heard(EVENT_CLIENT_USAGE, 2), Watched::Yes);
        assert_eq!(Watched::Yes.heard(EVENT_CLIENT_USAGE, 0), Watched::No);
        for watched in [Watched::Unknown, Watched::No, Watched::Yes] {
            assert_eq!(watched.heard(EVENT_CLIENT_USAGE + 1, 0), watched);
        }
    }

    #[test]
    fn stopping_the_camera_ends_the_wait() {
        let wake = new_wake().expect("an eventfd");
        // A pipe stands in for the device: it never has anything urgent to say.
        let (device, _other_end) = std::io::pipe().unwrap();
        let one = 1u64;
        // SAFETY: as in `drop`.
        unsafe { libc::write(wake.as_raw_fd(), (&raw const one).cast(), 8) };
        let started = std::time::Instant::now();
        assert_eq!(wait_idle(device.as_raw_fd(), Some(&wake), Watched::No), Watched::No);
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn a_device_that_went_away_does_not_spin() {
        let (device, other_end) = std::io::pipe().unwrap();
        drop(other_end);
        let started = std::time::Instant::now();
        // Listened to before it has said anything: its first event says whether anyone watches.
        assert_eq!(wait_idle(device.as_raw_fd(), None, Watched::Unknown), Watched::Unsaid);
        assert!(started.elapsed() >= Duration::from_millis(90));
    }

    #[test]
    fn bgrx_to_yuyv_converts_colors_and_rounds_odd_widths() {
        // 2x1 pure black and pure white pixels in BGRX.
        let bgrx = [
            0, 0, 0, 255, // black
            255, 255, 255, 255, // white
        ];
        let mut yuyv = Vec::new();
        bgrx_to_yuyv(&bgrx, 2, 1, &mut yuyv);
        assert_eq!(yuyv.len(), 4);
        assert_eq!(yuyv[0], 16, "black Y should be studio-swing 16");
        assert_eq!(yuyv[2], 235, "white Y should be studio-swing 235");
        assert!((126..=130).contains(&yuyv[1]), "neutral U should be ~128, got {}", yuyv[1]);
        assert!((126..=130).contains(&yuyv[3]), "neutral V should be ~128, got {}", yuyv[3]);

        // Odd width (3x2) rounds up to 4x2 -> 16 bytes of YUYV.
        let odd_bgrx = vec![0x80u8; 3 * 2 * 4];
        bgrx_to_yuyv(&odd_bgrx, 3, 2, &mut yuyv);
        assert_eq!(yuyv.len(), 4 * 2 * 2);
    }

    #[test]
    fn find_v4l2loopback_in_sysfs_prefers_g7link_and_matches_loopback() {
        let dir = tempfile::tempdir().unwrap();
        let sysfs = dir.path().join("sys");
        let dev = dir.path().join("dev");
        let v0 = sysfs.join("class/video4linux/video0");
        let v1 = sysfs.join("class/video4linux/video1");
        fs::create_dir_all(&v0).unwrap();
        fs::create_dir_all(&v1).unwrap();
        fs::create_dir_all(&dev).unwrap();

        fs::write(v0.join("name"), "Integrated Camera: USB\n").unwrap();
        fs::write(v1.join("name"), "G7 Link Webcam\n").unwrap();
        fs::write(dev.join("video0"), b"").unwrap();
        fs::write(dev.join("video1"), b"").unwrap();

        let found = find_v4l2loopback_in_sysfs(&sysfs, &dev);
        assert_eq!(found, Some(dev.join("video1")));

        // Without one of its own it takes no other, the module loaded or not.
        fs::create_dir_all(sysfs.join("module/v4l2loopback")).unwrap();
        fs::write(v1.join("name"), "OBS Virtual Camera\n").unwrap();
        assert_eq!(find_v4l2loopback_in_sysfs(&sysfs, &dev), None);
    }

    #[test]
    fn virtual_camera_handle_starts_and_drops_cleanly() {
        let handle = VirtualCameraHandle::start().expect("should spawn vcam-v4l2 worker");
        drop(handle);
    }
}
