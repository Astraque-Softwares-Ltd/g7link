// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen on Wayland: a ScreenCast session through the desktop portal, read
//! from PipeWire by gst-launch.

use std::sync::{Arc, Mutex};

use g7link_core::{CapturePrompt, PcCaptureError};

use super::is_active;
use super::pacing::{FrameSlot, monotonic_us};
use super::portal::{Negotiated, PortalAsk, PortalNames, REMOTE_FD, gst_launch, negotiate, portal_failed};
use super::size::StreamSize;
use super::x11::primary_screen_dimensions;
use crate::core_host;

fn has_executable(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

/// Whether gst-launch and its PipeWire source are installed (gstreamer1.0-tools
/// and gstreamer1.0-pipewire on Debian and Ubuntu), which Wayland capture uses.
pub(crate) fn pipewire_capture_installed() -> bool {
    has_executable("gst-launch-1.0")
        && std::process::Command::new("gst-inspect-1.0")
            .args(["--exists", "pipewiresrc"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

pub(super) fn is_wayland_screencast_available() -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        if !pipewire_capture_installed() {
            return false;
        }
        let Ok(conn) = zbus::blocking::Connection::session() else {
            return false;
        };
        let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else {
            return false;
        };
        "org.freedesktop.portal.Desktop"
            .try_into()
            .ok()
            .and_then(|name| dbus.name_has_owner(name).ok())
            .unwrap_or(false)
    })
}

pub(super) struct WaylandScreenCaster {
    /// The session lasts as long as this connection.
    pub(super) conn: zbus::blocking::Connection,
    /// The session's object path, for opening more PipeWire connections to it.
    pub(super) session: String,
    /// The PipeWire connection the portal opened for us; the stream is
    /// only readable through it.
    remote: std::os::fd::OwnedFd,
    pub(super) node_id: u32,
    pub(super) src_w: u32,
    pub(super) src_h: u32,
    pub(super) dst_w: u32,
    pub(super) dst_h: u32,
    child: Option<std::process::Child>,
    pub(super) latest_frame: Arc<FrameSlot>,
}

impl Drop for WaylandScreenCaster {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// What the phone's mirroring, recordings and screenshots ask the portal for:
/// one monitor, the pointer left out (`cursor_mode` 1) or drawn in (2).
pub(super) fn phone_ask(cursor_mode: u32, restore_token: std::path::PathBuf) -> PortalAsk {
    let pid = std::process::id();
    PortalAsk {
        types: 1,
        cursor_mode,
        names: PortalNames {
            requests: [1, 2, 3].map(|n| format!("g7link_sc_req{n}_{pid}")),
            session: format!("g7link_sc_sess_{pid}"),
        },
        remember: Some(restore_token),
    }
}

impl WaylandScreenCaster {
    /// Opens a ScreenCast session on one monitor: `cursor_mode` 1 leaves the
    /// pointer out, 2 draws it in. `prompt` hears when the portal likely asks.
    pub(super) fn negotiate_portal(
        cursor_mode: u32,
        prompt: Option<CapturePrompt>,
    ) -> Result<Negotiated, PcCaptureError> {
        negotiate(&phone_ask(cursor_mode, restore_token_path()), prompt)
    }

    /// Starts gst-launch reading the stream through `remote` and writing
    /// raw BGRx frames of `dst_w` x `dst_h` to its stdout. GNOME sends a
    /// picture when the screen changes: each wakes the capture loop.
    pub(super) fn spawn_pipeline(
        remote: &std::os::fd::OwnedFd,
        node_id: u32,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<(std::process::Child, Arc<FrameSlot>)> {
        use std::io::Read;

        let mut child = gst_launch(remote, pipeline_args(node_id, dst_w, dst_h)).spawn().ok()?;

        let mut stdout = child.stdout.take()?;
        let latest_frame = Arc::new(FrameSlot::default());
        let frame_slot = Arc::clone(&latest_frame);
        let frame_bytes = (dst_w as usize) * (dst_h as usize) * 4;

        std::thread::Builder::new()
            .name("wayland-screencast-reader".into())
            .spawn(move || {
                let mut buf = vec![0u8; frame_bytes];
                while stdout.read_exact(&mut buf).is_ok() {
                    // The moment the picture reached the app: what its
                    // packets' time says, and the phone measures from.
                    let at_us = monotonic_us();
                    for chunk in buf.as_chunks_mut::<4>().0 {
                        chunk[3] = 0xFF;
                    }
                    // The new frame takes the slot, and the one it held
                    // is read over next: no copy or allocation per frame.
                    frame_slot.put(&mut buf, at_us);
                }
            })
            .ok()?;

        Some((child, latest_frame))
    }

    /// Opens a session with the pointer drawn in, read at the size `dims`
    /// picks for the screen's. `prompt` hears when the portal likely asks
    /// someone at the PC first.
    fn start(prompt: Option<CapturePrompt>, dims: impl FnOnce(u32, u32) -> (u32, u32)) -> Option<Self> {
        Self::open(2, prompt, dims).inspect_err(|error| tracing::info!(%error, "can't share the screen")).ok()
    }

    /// Opens a session and starts reading its stream at the size `dims`
    /// picks for the monitor's.
    pub(super) fn open(
        cursor_mode: u32,
        prompt: Option<CapturePrompt>,
        dims: impl FnOnce(u32, u32) -> (u32, u32),
    ) -> Result<Self, PcCaptureError> {
        let n = Self::negotiate_portal(cursor_mode, prompt)?;
        let (dst_w, dst_h) = dims(n.src_w, n.src_h);
        let pipeline = Self::spawn_pipeline(&n.remote, n.node_id, dst_w, dst_h);
        let (child, latest_frame) = pipeline.ok_or_else(|| portal_failed("can't read the screen"))?;
        Ok(Self {
            conn: n.conn,
            session: n.session,
            remote: n.remote,
            node_id: n.node_id,
            src_w: n.src_w,
            src_h: n.src_h,
            dst_w,
            dst_h,
            child: Some(child),
            latest_frame,
        })
    }

    /// Whether the capture process is still running.
    pub(super) fn alive(&mut self) -> bool {
        self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// The slot of the pipeline reading the screen at `dst_w` x `dst_h`,
    /// restarted at that size if it reads another.
    fn slot_at(&mut self, dst_w: u32, dst_h: u32) -> Option<Arc<FrameSlot>> {
        if (self.dst_w, self.dst_h) != (dst_w, dst_h) {
            if let Some(mut old) = self.child.take() {
                let _ = old.kill();
                let _ = old.wait();
            }
            let (child, latest_frame) = Self::spawn_pipeline(&self.remote, self.node_id, dst_w, dst_h)?;
            self.dst_w = dst_w;
            self.dst_h = dst_h;
            self.child = Some(child);
            self.latest_frame = latest_frame;
        }
        // Its last frame would otherwise show as a live screen for good.
        self.alive().then(|| Arc::clone(&self.latest_frame))
    }
}

pub(super) static WAYLAND_CASTER: Mutex<Option<WaylandScreenCaster>> = Mutex::new(None);

/// Where the ScreenCast portal's restore token is kept, so later sessions
/// reuse the screen the user chose instead of asking again.
fn restore_token_path() -> std::path::PathBuf {
    core_host::host().data_dir.join("screencast-restore-token")
}

/// gst-launch arguments: read stream `node_id` through the portal's
/// PipeWire connection (fd 3) and write raw BGRx frames to stdout.
pub(crate) fn pipeline_args(node_id: u32, dst_w: u32, dst_h: u32) -> Vec<String> {
    [
        "-q".to_owned(),
        "pipewiresrc".to_owned(),
        format!("fd={}", REMOTE_FD),
        format!("path={node_id}"),
        "do-timestamp=true".to_owned(),
        "!".to_owned(),
        "videoconvert".to_owned(),
        "!".to_owned(),
        "videoscale".to_owned(),
        "!".to_owned(),
        format!("video/x-raw,format=BGRx,width={dst_w},height={dst_h}"),
        "!".to_owned(),
        "fdsink".to_owned(),
        "fd=1".to_owned(),
    ]
    .into()
}

/// Whether the screen is read through the ScreenCast portal (Wayland).
pub(crate) fn uses_screencast() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() && is_wayland_screencast_available()
}

/// The screen's size in pixels: its screencast's on Wayland, opened at
/// the size a stream of at most `max_size` captures if there's none yet
/// (`prompt` hears when the portal asks first), and `None` if it can't
/// be; the root window's on X11.
pub(super) fn screen_dimensions(max_size: u32, prompt: Option<CapturePrompt>) -> Option<(u32, u32)> {
    if !uses_screencast() {
        return Some(primary_screen_dimensions());
    }
    let mut guard = WAYLAND_CASTER.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_mut().is_none_or(|c| !c.alive()) {
        *guard = WaylandScreenCaster::start(prompt, |w, h| StreamSize::new(w, h, max_size).picture);
    }
    guard.as_ref().map(|caster| (caster.src_w, caster.src_h))
}

/// The screencast's pictures at `dst_w` x `dst_h`, as they come. `None`
/// once it stopped, and then it's let go.
pub(super) fn screencast_slot(dst_w: u32, dst_h: u32) -> Option<Arc<FrameSlot>> {
    let mut guard = WAYLAND_CASTER.lock().unwrap_or_else(|e| e.into_inner());
    let slot = guard.as_mut()?.slot_at(dst_w, dst_h);
    if slot.is_none() {
        *guard = None;
    }
    slot
}

pub(super) fn stop_wayland_screencast() {
    *WAYLAND_CASTER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Ends the screencast when no phone sees the screen any more.
pub(crate) fn release_screencast() {
    if !is_active() {
        stop_wayland_screencast();
    }
}
