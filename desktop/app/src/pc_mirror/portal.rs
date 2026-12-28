// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking the desktop portal for the screen: a ScreenCast session, the user's
//! remembered choice, and the PipeWire connection its stream is read through.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use g7link_core::{CapturePrompt, PcCaptureError};

use crate::sys::picture::Area;

/// A started ScreenCast session: the connection it lives on (it ends with
/// it) and the PipeWire stream of the monitor the user chose.
#[derive(Debug)]
pub(crate) struct Negotiated {
    pub(super) conn: zbus::blocking::Connection,
    pub(super) session: String,
    pub(crate) remote: std::os::fd::OwnedFd,
    pub(crate) node_id: u32,
    pub(crate) src_w: u32,
    pub(crate) src_h: u32,
    /// Where a monitor is on the desktop.
    pub(crate) place: Option<Area>,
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

impl Negotiated {
    /// Whether the session still lives: the user can end it from the desktop's
    /// own sharing indicator. Only a clear "no such session" says it doesn't.
    pub(crate) fn alive(&self) -> bool {
        let answer = self.conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            self.session.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.portal.Session", "version"),
        );
        match answer {
            Err(zbus::Error::MethodError(name, ..)) => !is_gone(name.as_str()),
            _ => true,
        }
    }

    /// Another connection to the stream, as one can be read only once.
    pub(crate) fn connect_again(&mut self) -> Result<(), PcCaptureError> {
        self.remote = open_pipewire_remote(&self.conn, &self.session)?;
        Ok(())
    }

    /// Asks the stream itself how large it is. The portal's size is in the
    /// compositor's logical pixels. Under fractional scaling (GNOME, KDE) the
    /// stream itself is larger, and sizing the picture by the portal's number
    /// would scale every frame down: the stream's own size is the screen's.
    pub(crate) fn measure(&mut self) {
        let portal = (self.src_w, self.src_h);
        let Some(size) = stream_size(&self.remote, self.node_id) else { return };
        if size != portal {
            tracing::info!(
                stream = format!("{}x{}", size.0, size.1),
                portal = format!("{}x{}", portal.0, portal.1),
                "the screen is larger than the portal says"
            );
        }
        (self.src_w, self.src_h) = size;
    }

    /// Ends the session, and with it the desktop's sharing indicator.
    pub(crate) fn close(&self) {
        let _ = self.conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            self.session.as_str(),
            Some("org.freedesktop.portal.Session"),
            "Close",
            &(),
        );
    }
}

/// D-Bus errors that say an object isn't there.
pub(super) fn is_gone(error: &str) -> bool {
    ["UnknownObject", "UnknownMethod", "UnknownInterface"]
        .iter()
        .any(|kind| error.strip_prefix("org.freedesktop.DBus.Error.") == Some(kind))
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

/// What a ScreenCast session is asked for.
pub(crate) struct PortalAsk {
    /// What the user may choose: 1 a monitor, 2 a window.
    pub(crate) types: u32,
    /// 1 leaves the pointer out, 2 draws it in, and with 4 it comes beside the
    /// picture.
    pub(crate) cursor_mode: u32,
    /// Names the session and its requests: two sessions of this app with the
    /// same names would collide.
    pub(crate) names: PortalNames,
    /// Where the choice is remembered, so later sessions restore it without
    /// a dialog. `None` asks every time.
    pub(crate) remember: Option<PathBuf>,
}

/// The names of a session's requests, in order, and of the session.
pub(crate) struct PortalNames {
    pub(crate) requests: [String; 3],
    pub(crate) session: String,
}

type Options<'a> = std::collections::HashMap<&'static str, zbus::zvariant::Value<'a>>;

pub(super) fn create_options(ask: &PortalAsk) -> Options<'_> {
    Options::from([
        ("handle_token", ask.names.requests[0].as_str().into()),
        ("session_handle_token", ask.names.session.as_str().into()),
    ])
}

/// `restore` is the token of an earlier choice.
pub(super) fn select_options<'a>(ask: &'a PortalAsk, restore: Option<&'a str>) -> Options<'a> {
    let mut options = Options::from([
        ("handle_token", ask.names.requests[1].as_str().into()),
        ("types", ask.types.into()),
        ("multiple", false.into()),
        ("cursor_mode", ask.cursor_mode.into()),
        // Ask once until the user takes it back: the portal hands back a token
        // that restores the same choice without a dialog, also after a restart.
        ("persist_mode", if ask.remember.is_some() { 2u32 } else { 0u32 }.into()),
    ]);
    if let Some(token) = restore {
        options.insert("restore_token", token.into());
    }
    options
}

/// What the portal can share: 1 is a monitor, 2 a window. Nothing where it
/// can't, or there's no portal.
pub(crate) fn source_types() -> u32 {
    screencast_can("AvailableSourceTypes")
}

/// How it can show the pointer, as [`PortalAsk::cursor_mode`] has it.
pub(crate) fn cursor_modes() -> u32 {
    screencast_can("AvailableCursorModes")
}

fn screencast_can(what: &str) -> u32 {
    let ask = || -> zbus::Result<u32> {
        let conn = zbus::blocking::Connection::session()?;
        let reply = conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.portal.ScreenCast", what),
        )?;
        let bits: zbus::zvariant::OwnedValue = reply.body().deserialize()?;
        Ok(u32::try_from(bits)?)
    };
    ask().unwrap_or_default()
}

/// Opens a ScreenCast session and finds out how large its stream is.
pub(crate) fn negotiate(
    ask: &PortalAsk,
    prompt: Option<CapturePrompt>,
) -> Result<Negotiated, PcCaptureError> {
    let mut session = self::ask(ask, prompt)?;
    session.measure();
    Ok(session)
}

/// Opens a ScreenCast session. `prompt` hears when the portal likely asks
/// the user: it has no earlier choice to restore, or doesn't answer at once.
pub(crate) fn ask(ask: &PortalAsk, prompt: Option<CapturePrompt>) -> Result<Negotiated, PcCaptureError> {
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

    // 1. CreateSession
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.ScreenCast"),
            "CreateSession",
            &(create_options(ask),),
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

    // 2. SelectSources
    let restore = ask.remember.as_deref().and_then(read_restore_token);
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.ScreenCast"),
            "SelectSources",
            &(&session_obj, select_options(ask, restore.as_deref())),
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
    start_opts.insert("handle_token", Value::from(ask.names.requests[2].as_str()));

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
    if let Some(path) = &ask.remember
        && let Some(token) = start_res.get("restore_token").and_then(|v| String::try_from(v.clone()).ok())
    {
        // Each token works once, and this is the one for next time.
        if let Err(error) = save_restore_token(path, &token) {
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

    let place = props.get("position").and_then(|v| <(i32, i32)>::try_from(v.clone()).ok());
    let place = place.and_then(|(x, y)| {
        Some(Area { x: x.try_into().ok()?, y: y.try_into().ok()?, width: src_w, height: src_h })
    });

    // The stream is only readable through the PipeWire connection
    // the portal opens for this session.
    let remote = open_pipewire_remote(&conn, &session_path_str)?;
    Ok(Negotiated { conn, session: session_path_str, remote, node_id, src_w, src_h, place })
}

/// The fd number the portal's PipeWire connection gets in the capture process.
pub(crate) const REMOTE_FD: i32 = 3;

/// gst-launch with `args`, the portal's PipeWire connection `remote` as
/// its fd [`REMOTE_FD`], and its output piped.
pub(crate) fn gst_launch(remote: &std::os::fd::OwnedFd, args: Vec<String>) -> std::process::Command {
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
            if raw == REMOTE_FD {
                // Already in place: only let it survive exec.
                if libc::fcntl(raw, libc::F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            } else if libc::dup2(raw, REMOTE_FD) < 0 {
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

    let mut child = gst_launch(remote, probe_args(node_id)).spawn().ok()?;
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

/// gst-launch arguments that print (`-v`) the caps of one picture of
/// stream `node_id`, read as the capture pipeline reads it but not scaled.
pub(crate) fn probe_args(node_id: u32) -> Vec<String> {
    [
        "-v".to_owned(),
        "pipewiresrc".to_owned(),
        format!("fd={}", REMOTE_FD),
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

/// How long after asking for the screen the portal is taken to show its dialog.
const PROMPT_AFTER: Duration = Duration::from_millis(1500);
/// How long the stream's size is waited for, and then the probe's end.
const PROBE_WAIT: Duration = Duration::from_secs(3);
const PROBE_EXIT_WAIT: Duration = Duration::from_secs(1);
