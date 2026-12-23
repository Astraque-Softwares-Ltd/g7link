// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen on Wayland: a ScreenCast session through the desktop portal, read
//! from PipeWire by gst-launch.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use g7link_core::{CapturePrompt, PcCaptureError};

use super::is_active;
use super::pacing::{FrameSlot, monotonic_us};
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

/// A started ScreenCast session: the connection it lives on (it ends with
/// it) and the PipeWire stream of the monitor the user chose.
pub(super) struct Negotiated {
    conn: zbus::blocking::Connection,
    session: String,
    pub(super) remote: std::os::fd::OwnedFd,
    pub(super) node_id: u32,
    pub(super) src_w: u32,
    pub(super) src_h: u32,
}

pub(super) fn portal_failed(error: impl std::fmt::Display) -> PcCaptureError {
    PcCaptureError::Failed(format!("screen-sharing portal: {error}"))
}

/// Marks the portal's dialog as answered when it goes, on every way out.
struct Answered(Arc<AtomicBool>);

impl Drop for Answered {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn wait_portal_response(
    iter: &mut zbus::blocking::MessageIterator,
    expected_path: &str,
) -> Result<std::collections::HashMap<String, zbus::zvariant::OwnedValue>, PcCaptureError> {
    for msg in iter.by_ref() {
        let msg = msg.map_err(portal_failed)?;
        let hdr = msg.header();
        if hdr.interface().map(|i| i.as_str()) == Some("org.freedesktop.portal.Request")
            && hdr.member().map(|m| m.as_str()) == Some("Response")
            && hdr.path().map(|p| p.as_str()) == Some(expected_path)
        {
            let (code, results): (u32, std::collections::HashMap<String, zbus::zvariant::OwnedValue>) =
                msg.body().deserialize().map_err(portal_failed)?;
            return match code {
                0 => Ok(results),
                // The user dismissed the dialog.
                1 => Err(PcCaptureError::Declined),
                other => Err(portal_failed(format!("answered {other}"))),
            };
        }
    }
    Err(portal_failed("the session bus went away"))
}

/// Opens another connection to a session's PipeWire streams.
pub(super) fn open_pipewire_remote(
    conn: &zbus::blocking::Connection,
    session: &str,
) -> Result<std::os::fd::OwnedFd, PcCaptureError> {
    use std::collections::HashMap;
    use zbus::zvariant::{ObjectPath, Value};

    let session = ObjectPath::try_from(session).map_err(portal_failed)?;
    let empty_opts: HashMap<&str, Value<'_>> = HashMap::new();
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.ScreenCast"),
            "OpenPipeWireRemote",
            &(&session, &empty_opts),
        )
        .map_err(portal_failed)?;
    let remote: zbus::zvariant::OwnedFd = reply.body().deserialize().map_err(portal_failed)?;
    Ok(remote.into())
}

impl WaylandScreenCaster {
    /// Opens a ScreenCast session on one monitor: `cursor_mode` 1 leaves the
    /// pointer out, 2 draws it in. `prompt` hears when the portal likely asks
    /// the user: it has no earlier choice to restore, or doesn't answer at once.
    pub(super) fn negotiate_portal(
        cursor_mode: u32,
        prompt: Option<CapturePrompt>,
    ) -> Result<Negotiated, PcCaptureError> {
        use std::collections::HashMap;
        use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

        let conn = zbus::blocking::Connection::session().map_err(portal_failed)?;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .and_then(|b| b.member("Response"))
            .map(|b| b.build())
            .map_err(portal_failed)?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).map_err(portal_failed)?;
        dbus.add_match_rule(rule).map_err(portal_failed)?;
        let mut iter = zbus::blocking::MessageIterator::from(&conn);

        let pid = std::process::id();

        // 1. CreateSession
        let mut create_opts: HashMap<&str, Value<'_>> = HashMap::new();
        let req_tok_1 = format!("g7link_sc_req1_{pid}");
        let sess_tok = format!("g7link_sc_sess_{pid}");
        create_opts.insert("handle_token", Value::from(req_tok_1.as_str()));
        create_opts.insert("session_handle_token", Value::from(sess_tok.as_str()));

        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.ScreenCast"),
                "CreateSession",
                &(&create_opts,),
            )
            .map_err(portal_failed)?;
        let req_path_1: OwnedObjectPath = reply.body().deserialize().map_err(portal_failed)?;
        let create_res = wait_portal_response(&mut iter, req_path_1.as_str())?;
        let session_path_str = create_res.get("session_handle").and_then(|v| {
            String::try_from(v.clone())
                .ok()
                .or_else(|| OwnedObjectPath::try_from(v.clone()).ok().map(|p| p.to_string()))
        });
        let session_path_str = session_path_str.ok_or_else(|| portal_failed("no session"))?;
        let session_obj = ObjectPath::try_from(session_path_str.as_str()).map_err(portal_failed)?;

        // 2. SelectSources (types = 1 MONITOR, one of them)
        let mut select_opts: HashMap<&str, Value<'_>> = HashMap::new();
        let req_tok_2 = format!("g7link_sc_req2_{pid}");
        select_opts.insert("handle_token", Value::from(req_tok_2.as_str()));
        select_opts.insert("types", Value::from(1u32));
        select_opts.insert("multiple", Value::from(false));
        select_opts.insert("cursor_mode", Value::from(cursor_mode));
        // Ask once until the user takes it back: the portal hands back a token
        // that restores the same choice without a dialog, also after a restart.
        select_opts.insert("persist_mode", Value::from(2u32));
        let restore = read_restore_token(&restore_token_path());
        if let Some(token) = restore.as_deref() {
            select_opts.insert("restore_token", Value::from(token));
        }

        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.ScreenCast"),
                "SelectSources",
                &(&session_obj, &select_opts),
            )
            .map_err(portal_failed)?;
        let req_path_2: OwnedObjectPath = reply.body().deserialize().map_err(portal_failed)?;
        wait_portal_response(&mut iter, req_path_2.as_str())?;

        // 3. Start: the portal asks the user now, unless it restores an earlier
        // choice, which it does at once. A slow answer means it asks after all.
        let answered = Answered(Arc::new(AtomicBool::new(false)));
        if let Some(prompt) = prompt {
            if restore.is_none() {
                prompt();
            } else {
                let answered = Arc::clone(&answered.0);
                let ask = move || {
                    std::thread::sleep(PROMPT_AFTER);
                    if !answered.load(Ordering::SeqCst) {
                        prompt();
                    }
                };
                let _ = std::thread::Builder::new().name("g7link-screencast-ask".into()).spawn(ask);
            }
        }
        let mut start_opts: HashMap<&str, Value<'_>> = HashMap::new();
        let req_tok_3 = format!("g7link_sc_req3_{pid}");
        start_opts.insert("handle_token", Value::from(req_tok_3.as_str()));

        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.ScreenCast"),
                "Start",
                &(&session_obj, "", &start_opts),
            )
            .map_err(portal_failed)?;
        let req_path_3: OwnedObjectPath = reply.body().deserialize().map_err(portal_failed)?;
        let start_res = wait_portal_response(&mut iter, req_path_3.as_str())?;
        drop(answered);
        if let Some(token) = start_res.get("restore_token").and_then(|v| String::try_from(v.clone()).ok()) {
            // Each token works once, and this is the one for next time.
            if let Err(error) = save_restore_token(&restore_token_path(), &token) {
                tracing::warn!(%error, "can't save the screen choice");
            }
        }

        let streams_val = start_res.get("streams").ok_or_else(|| portal_failed("no streams"))?;
        let streams: Vec<(u32, HashMap<String, OwnedValue>)> =
            streams_val.clone().try_into().map_err(portal_failed)?;
        let (node_id, props) = streams.into_iter().next().ok_or_else(|| portal_failed("no streams"))?;
        let (src_w, src_h) = props
            .get("size")
            .and_then(|v| <(i32, i32)>::try_from(v.clone()).ok())
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(w, h)| (w as u32, h as u32))
            .unwrap_or((1920, 1080));

        // The stream is only readable through the PipeWire connection
        // the portal opens for this session.
        let remote = open_pipewire_remote(&conn, &session_path_str)?;
        // The portal's size is in the compositor's logical pixels. Under
        // fractional scaling (GNOME, KDE) the stream itself is larger, and
        // sizing the picture by the portal's number would scale every
        // frame down: the stream's own size is the screen's.
        let (src_w, src_h) = match Self::stream_size(&remote, node_id) {
            Some(size) => {
                if size != (src_w, src_h) {
                    tracing::info!(
                        stream = format!("{}x{}", size.0, size.1),
                        portal = format!("{src_w}x{src_h}"),
                        "the screen is larger than the portal says"
                    );
                }
                size
            }
            None => (src_w, src_h),
        };

        Ok(Negotiated { conn, session: session_path_str, remote, node_id, src_w, src_h })
    }

    /// The fd number the portal's PipeWire connection gets in the capture process.
    const REMOTE_FD: i32 = 3;

    /// gst-launch with `args`, the portal's PipeWire connection `remote` as
    /// its fd [`Self::REMOTE_FD`], and its output piped.
    fn gst_launch(remote: &std::os::fd::OwnedFd, args: Vec<String>) -> std::process::Command {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let raw = remote.as_raw_fd();
        let mut cmd = Command::new("gst-launch-1.0");
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        // SAFETY: runs in the child between fork and exec and only calls
        // async-signal-safe functions (dup2, fcntl) on descriptors we own.
        unsafe {
            cmd.pre_exec(move || {
                if raw == Self::REMOTE_FD {
                    // Already in place: only let it survive exec.
                    if libc::fcntl(raw, libc::F_SETFD, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                } else if libc::dup2(raw, Self::REMOTE_FD) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        cmd
    }

    /// The size stream `node_id` comes at, in pixels: one picture read
    /// through `remote` without scaling, its size as GStreamer reports it.
    /// The process ends by itself after that picture, so the connection is
    /// left between messages for the pipeline that follows it.
    fn stream_size(remote: &std::os::fd::OwnedFd, node_id: u32) -> Option<(u32, u32)> {
        use std::io::BufRead;

        let mut child = Self::gst_launch(remote, probe_args(node_id)).spawn().ok()?;
        let stdout = child.stdout.take()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::Builder::new().name("wayland-screencast-probe".into()).spawn(move || {
            let mut found = None;
            // Read to the end: the process mustn't block on a full pipe.
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                if found.is_none()
                    && let Some(size) = caps_size(&line)
                {
                    found = Some(size);
                    let _ = tx.send(size);
                }
            }
        });
        let size = reader.ok().and_then(|_| rx.recv_timeout(PROBE_WAIT).ok());
        let deadline = Instant::now() + PROBE_EXIT_WAIT;
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
        let _ = child.wait();
        if size.is_none() {
            tracing::info!("can't tell the screen stream's size; using the portal's");
        }
        size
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

        let mut child = Self::gst_launch(remote, pipeline_args(node_id, dst_w, dst_h)).spawn().ok()?;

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

/// A token that's gone or unusable just means the portal asks again.
pub(super) fn read_restore_token(path: &std::path::Path) -> Option<String> {
    let token = std::fs::read_to_string(path).ok()?;
    let token = token.trim();
    (!token.is_empty() && token.len() <= 256).then(|| token.to_owned())
}

/// Only this user may read it: it lets this app see the screen without asking.
pub(super) fn save_restore_token(path: &std::path::Path, token: &str) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let tmp = path.with_extension("tmp");
    let mut file =
        std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(token.as_bytes())?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// gst-launch arguments: read stream `node_id` through the portal's
/// PipeWire connection (fd 3) and write raw BGRx frames to stdout.
pub(crate) fn pipeline_args(node_id: u32, dst_w: u32, dst_h: u32) -> Vec<String> {
    [
        "-q".to_owned(),
        "pipewiresrc".to_owned(),
        format!("fd={}", WaylandScreenCaster::REMOTE_FD),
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

/// gst-launch arguments that print (`-v`) the caps of one picture of
/// stream `node_id`, read as the capture pipeline reads it but not scaled.
pub(crate) fn probe_args(node_id: u32) -> Vec<String> {
    [
        "-v".to_owned(),
        "pipewiresrc".to_owned(),
        format!("fd={}", WaylandScreenCaster::REMOTE_FD),
        format!("path={node_id}"),
        "num-buffers=1".to_owned(),
        "!".to_owned(),
        "videoconvert".to_owned(),
        "!".to_owned(),
        "video/x-raw,format=BGRx".to_owned(),
        "!".to_owned(),
        "fakesink".to_owned(),
    ]
    .into()
}

/// The picture size in a `gst-launch-1.0 -v` caps line, such as
/// `/GstPipeline:pipeline0/GstPipeWireSrc:pipewiresrc0.GstPad:src: caps =
/// video/x-raw, format=(string)BGRx, width=(int)2560, height=(int)1600, ...`.
pub(crate) fn caps_size(line: &str) -> Option<(u32, u32)> {
    let (_, caps) = line.split_once("caps = video/x-raw")?;
    let field = |name: &str| -> Option<u32> {
        let (_, rest) = caps.split_once(name)?;
        let digits = rest.find(|c: char| !c.is_ascii_digit()).map_or(rest, |end| &rest[..end]);
        digits.parse().ok().filter(|v| (1..=16_384).contains(v))
    };
    Some((field(", width=(int)")?, field(", height=(int)")?))
}

/// Whether the screen is read through the ScreenCast portal (Wayland).
pub(super) fn uses_screencast() -> bool {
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

/// How long after asking for the screen the portal is taken to show its dialog.
const PROMPT_AFTER: Duration = Duration::from_millis(1500);
/// How long the stream's size is waited for, and then the probe's end.
const PROBE_WAIT: Duration = Duration::from_secs(3);
const PROBE_EXIT_WAIT: Duration = Duration::from_secs(1);
