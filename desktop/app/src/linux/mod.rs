// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux platform integration, used through `crate::sys`.

#![allow(unsafe_code)]

pub mod app_entry;
pub mod audio;
pub mod audio_out;
pub mod autostart;
pub mod ble_beacon;
mod ble_gatt;
pub mod browser;
pub mod bt_hfp;
pub(crate) mod camera;
pub mod clipboard;
pub mod confined;
pub mod data_control;
pub mod dir_watch;
pub mod doctor;
pub mod elevated;
pub mod field_identity;
pub(crate) mod files;
pub mod fmp4;
pub mod h264;
pub mod http;
pub mod icon;
pub mod image;
pub mod input;
pub mod jumplist;
pub mod keymap;
pub mod launch_feedback;
pub(crate) mod launcher_clicks;
pub mod lock_state;
pub mod media_sessions;
pub mod mp4;
pub mod net;
pub(crate) mod picture;
pub(crate) mod pipewire;
pub(crate) mod pointer;
pub(crate) mod quiet;
pub mod rich_text;
pub mod share_target;
pub mod shell;
pub(crate) mod shell_clicks;
pub mod shell_clipboard;
pub mod shell_windows;
pub mod shortcut;
pub mod single_instance;
pub mod smtc;
pub mod sound;
pub mod storage;
pub mod text_focus;
pub mod toast;
pub mod tray;
pub mod tty_title;
pub mod vcam;
#[cfg(linux_ffmpeg_video)]
pub(crate) mod video_decoder;
#[cfg(linux_ffmpeg_video)]
pub(crate) mod video_encoder;
pub mod vmic;
pub mod wifi;
pub mod window_capture;
pub mod wol;
mod x11_layout;
pub(crate) mod x11_screen;

use std::{
    fs,
    io::Read,
    process::Command,
    sync::{Arc, Mutex},
};

use zbus::blocking::Connection;

/// How long a signalled quit may take before the process ends anyway, so
/// logging out never waits on the app.
const SIGNAL_QUIT_GRACE: std::time::Duration = std::time::Duration::from_secs(15);

/// Quits the app cleanly on SIGTERM (logout, shutdown, `kill`), SIGINT and
/// SIGHUP, the way Quit does, so phone storage is unmounted and the phone
/// sees the PC leave. A second signal, or a quit that takes longer than
/// [`SIGNAL_QUIT_GRACE`], ends the process at once.
///
/// The handler only writes a byte to a pipe (all a signal handler may safely
/// do); a thread reads it and asks the app to quit. The signal mask is left
/// alone, so processes the app starts still get their signals.
pub fn quit_on_signals(quit: fn()) {
    use std::sync::atomic::{AtomicI32, Ordering};
    static WRITE_END: AtomicI32 = AtomicI32::new(-1);

    extern "C" fn on_signal(_: libc::c_int) {
        let fd = WRITE_END.load(Ordering::Relaxed);
        if fd >= 0 {
            let byte = 1u8;
            // SAFETY: write(2) is async-signal-safe; the pipe stays open for the process's life.
            let _ = unsafe { libc::write(fd, (&raw const byte).cast(), 1) };
        }
    }

    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: pipe2 fills two descriptors on success.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return;
    }
    let (read_end, write_end) = (fds[0], fds[1]);
    let spawned = std::thread::Builder::new().name("signals".into()).spawn(move || {
        let mut signals = 0;
        loop {
            let mut byte = 0u8;
            // SAFETY: reads one byte into a local buffer from our own pipe.
            let n = unsafe { libc::read(read_end, (&raw mut byte).cast(), 1) };
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            if n != 1 {
                return;
            }
            signals += 1;
            if signals > 1 {
                crate::storage::shutdown();
                std::process::exit(130);
            }
            tracing::info!("quitting on a signal");
            quit();
            let _ = std::thread::Builder::new().name("signal-quit-grace".into()).spawn(|| {
                std::thread::sleep(SIGNAL_QUIT_GRACE);
                tracing::warn!("quit took too long; ending");
                crate::storage::shutdown();
                std::process::exit(0);
            });
        }
    });
    if spawned.is_err() {
        return;
    }
    WRITE_END.store(write_end, Ordering::Relaxed);
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: installs a handler that only calls write(2); the struct is
        // zeroed, then the handler, flags and an empty mask are set.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// A stable machine identifier from `/etc/machine-id` or `/var/lib/dbus/machine-id`.
pub fn machine_guid() -> Option<String> {
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(contents) = fs::read_to_string(path) {
            let trimmed = contents.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Human-readable Linux distribution and kernel version (e.g. `"Ubuntu 24.04 LTS (6.8.0)"`).
pub fn os_version() -> String {
    let distro = os_release()
        .and_then(|text| os_release_value(&text, "PRETTY_NAME"))
        .unwrap_or_else(|| "Linux".to_owned());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    match kernel {
        Some(k) => format!("{distro} ({k})"),
        None => distro,
    }
}

/// This PC's distribution as a mark token (`DeviceInfo.distro`): its
/// os-release `ID` when the marks list has it, `None` for any other.
pub fn distro() -> Option<String> {
    distro_from(&os_release()?)
}

/// This PC's distribution and version for the Home card ("Ubuntu 26.04"):
/// os-release `NAME` and `VERSION_ID`, else `PRETTY_NAME`, else "Linux".
pub fn os_label() -> String {
    os_label_from(os_release().as_deref().unwrap_or_default())
}

/// os-release's text, from `/etc/os-release` or else `/usr/lib/os-release`
/// (the freedesktop order).
fn os_release() -> Option<String> {
    ["/etc/os-release", "/usr/lib/os-release"].into_iter().find_map(|path| fs::read_to_string(path).ok())
}

/// The first non-empty value of `key` in os-release text, unquoted.
fn os_release_value(contents: &str, key: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?.strip_prefix('=')?;
        let unquoted = rest.trim().trim_matches('"').trim_matches('\'').trim();
        (!unquoted.is_empty()).then(|| unquoted.to_owned())
    })
}

fn distro_from(contents: &str) -> Option<String> {
    let id = os_release_value(contents, "ID")?;
    g7link_core::marks::distro_token(&id).map(str::to_owned)
}

fn os_label_from(contents: &str) -> String {
    match (os_release_value(contents, "NAME"), os_release_value(contents, "VERSION_ID")) {
        (Some(name), Some(version)) => format!("{name} {version}"),
        _ => os_release_value(contents, "PRETTY_NAME").unwrap_or_else(|| "Linux".to_owned()),
    }
}

/// Whether this PC is a laptop (battery present in `/sys/class/power_supply` or mobile DMI chassis).
pub fn is_laptop() -> bool {
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("BAT") {
                return true;
            }
            if let Ok(kind) = fs::read_to_string(entry.path().join("type"))
                && kind.trim().eq_ignore_ascii_case("Battery")
            {
                return true;
            }
        }
    }
    if let Ok(chassis) = fs::read_to_string("/sys/class/dmi/id/chassis_type") {
        let c = chassis.trim();
        // 8 = Portable, 9 = Laptop, 10 = Notebook, 14 = Sub Notebook,
        // 30 = Tablet, 31 = Convertible, 32 = Detachable
        if matches!(c, "8" | "9" | "10" | "14" | "30" | "31" | "32") {
            return true;
        }
    }
    false
}

/// Whether this PC runs on its battery right now: it has one, and no mains
/// supply says it's online.
pub fn on_battery() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else { return false };
    let mut battery = false;
    for entry in entries.flatten() {
        let kind = fs::read_to_string(entry.path().join("type")).unwrap_or_default();
        match kind.trim() {
            "Mains" | "USB" => {
                if fs::read_to_string(entry.path().join("online")).is_ok_and(|o| o.trim() == "1") {
                    return false;
                }
            }
            "Battery" => battery = true,
            _ => {}
        }
    }
    battery
}

/// Whether power-saver mode is on (the platform profile, or power-profiles-daemon).
pub fn power_saver() -> bool {
    if let Ok(profile) = fs::read_to_string("/sys/firmware/acpi/platform_profile")
        && profile.trim().eq_ignore_ascii_case("low-power")
    {
        return true;
    }
    active_power_profile().is_some_and(|profile| saves_power(&profile))
}

/// power-profiles-daemon's bus name and path: the original one, then the one
/// 0.20 and later use.
const POWER_PROFILES: [(&str, &str); 2] = [
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
    ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
];

/// power-profiles-daemon's `ActiveProfile`, or `None` where it isn't running.
fn active_power_profile() -> Option<String> {
    non_tokio(|| {
        let conn = zbus::blocking::connection::Builder::system()
            .ok()?
            .method_timeout(std::time::Duration::from_secs(1))
            .build()
            .ok()?;
        POWER_PROFILES.into_iter().find_map(|(name, path)| {
            let proxy = zbus::blocking::Proxy::new(&conn, name, path, name).ok()?;
            proxy.get_property::<String>("ActiveProfile").ok()
        })
    })
}

fn saves_power(profile: &str) -> bool {
    profile.trim().eq_ignore_ascii_case("power-saver")
}

/// Parses GTK_THEME, gsettings color-scheme, and kdeglobals ColorScheme to decide dark mode.
pub(crate) fn parse_system_dark_sources(
    gtk_theme: Option<&str>,
    gsettings_color_scheme: Option<&str>,
    kdeglobals: Option<&str>,
) -> bool {
    if let Some(gtk) = gtk_theme {
        let lower = gtk.to_ascii_lowercase();
        if lower.contains("dark") {
            return true;
        }
        if lower.contains("light") {
            return false;
        }
    }
    if let Some(gs) = gsettings_color_scheme {
        let text = gs.to_ascii_lowercase();
        if text.contains("prefer-dark") {
            return true;
        }
        if text.contains("prefer-light") || text.contains("default") {
            return false;
        }
    }
    if let Some(kde) = kdeglobals {
        for line in kde.lines() {
            if let Some(scheme) = line.trim().strip_prefix("ColorScheme=") {
                return scheme.to_ascii_lowercase().contains("dark");
            }
        }
    }
    true
}

/// Whether logind says this session is locked, asked now. False where it
/// can't say.
pub fn session_locked() -> bool {
    input::lock_state().unwrap_or(false)
}

/// [`session_locked`], but when logind doesn't answer, what it said last: one
/// missed answer neither opens a locked PC nor stops a phone typing on an
/// unlocked one. For what must never happen on a locked PC.
pub fn still_locked() -> bool {
    static LAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    match input::lock_state() {
        Some(locked) => {
            LAST.store(locked, std::sync::atomic::Ordering::Relaxed);
            locked
        }
        None => LAST.load(std::sync::atomic::Ordering::Relaxed),
    }
}

/// A property of this session, asked of logind now. Without a proxy, which
/// would keep a copy of the properties and match rules on the kept connection.
fn session_property<T>(conn: &Connection, name: &str) -> zbus::Result<T>
where
    T: TryFrom<zbus::zvariant::OwnedValue, Error = zbus::zvariant::Error>,
{
    let reply = conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &("org.freedesktop.login1.Session", name),
    )?;
    Ok(T::try_from(reply.body().deserialize::<zbus::zvariant::OwnedValue>()?)?)
}

/// One connection for everyone who asks a bus short questions. The lock is
/// held to take or swap the connection, never during a call or a handshake.
struct Kept<C>(Mutex<Option<Arc<C>>>);

static SYSTEM_BUS: Kept<Connection> = Kept::new();
static SESSION_BUS: Kept<Connection> = Kept::new();

impl<C> Kept<C> {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// The kept connection when it's `usable`, else a new one, which is kept.
    /// When several threads open one at once, all but the first are dropped.
    fn get(&self, usable: impl Fn(&Arc<C>) -> bool, open: impl FnOnce() -> Option<C>) -> Option<Arc<C>> {
        let kept = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conn) = kept().as_ref().filter(|conn| usable(conn)) {
            return Some(conn.clone());
        }
        let opened = Arc::new(open()?);
        let mut slot = kept();
        if let Some(conn) = slot.as_ref().filter(|conn| usable(conn)) {
            return Some(conn.clone());
        }
        let old = slot.replace(opened.clone());
        // Closing the old one waits for nobody else.
        drop(slot);
        drop(old);
        Some(opened)
    }
}

/// Runs `op` on this process's kept system-bus connection, off any Tokio
/// context. When the connection died, `op` runs once more on a new one, so it
/// only asks, never changes anything. `op` may not listen for messages: that
/// needs a connection of its own.
pub(crate) fn with_system_bus<T: Send>(op: impl FnMut(&Connection) -> zbus::Result<T> + Send) -> Option<T> {
    with_kept(&SYSTEM_BUS, Connection::system, op)
}

/// [`with_system_bus`] for the session bus.
pub(crate) fn with_session_bus<T: Send>(op: impl FnMut(&Connection) -> zbus::Result<T> + Send) -> Option<T> {
    with_kept(&SESSION_BUS, Connection::session, op)
}

fn with_kept<T: Send>(
    kept: &Kept<Connection>,
    open: impl Fn() -> zbus::Result<Connection> + Sync,
    mut op: impl FnMut(&Connection) -> zbus::Result<T> + Send,
) -> Option<T> {
    non_tokio(|| {
        // A connection that stopped for any reason answers every call with that reason, for good.
        let conn = kept.get(|conn| !conn.is_closed(), || open().ok())?;
        retry_once(op(&conn), || {
            // Another caller may have replaced the dead one already.
            let other = |new: &Arc<Connection>| !Arc::ptr_eq(new, &conn) && !new.is_closed();
            let fresh = kept.get(other, || open().ok())?;
            op(&fresh).ok()
        })
    })
}

/// The answer, or what `again` gets when the connection it was asked on is dead.
fn retry_once<T>(first: zbus::Result<T>, again: impl FnOnce() -> Option<T>) -> Option<T> {
    match first {
        Ok(answer) => Some(answer),
        Err(error) if bus_died(&error) => again(),
        Err(_) => None,
    }
}

/// Whether `error` is about the connection and not an answer that came over it.
fn bus_died(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::InputOutput(_) | zbus::Error::Handshake(_))
}

/// Runs `f` outside any active Tokio runtime context so `zbus::blocking` calls
/// (which use `zbus`'s internal Tokio `Runtime::block_on` when compiled with
/// the `tokio` feature) never panic with "Cannot start a runtime from within a
/// runtime" when invoked from a `g7link-core` worker thread.
pub(crate) fn non_tokio<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|s| match s.spawn(f).join() {
            Ok(v) => v,
            Err(payload) => std::panic::resume_unwind(payload),
        })
    } else {
        f()
    }
}

/// Returns `true` if `bus_name` currently has an active owner on `conn` without
/// triggering a 25-second D-Bus service activation timeout.
pub(crate) fn dbus_name_has_owner(conn: &zbus::blocking::Connection, bus_name: &str) -> bool {
    name_has_owner(conn, bus_name).unwrap_or(false)
}

/// [`dbus_name_has_owner`], saying when the bus gave no answer.
fn name_has_owner(conn: &Connection, bus_name: &str) -> zbus::Result<bool> {
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(bus_name,),
    )?
    .body()
    .deserialize()
}

/// Has the program `cmd` starts stop when the thread that starts it ends, and
/// so with G7 Link, however it ends.
pub(crate) fn ends_with_app(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;

    // SAFETY: `prctl(PR_SET_PDEATHSIG, SIGTERM)` is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
}

/// Runs a short-lived helper command that [`ends_with_app`], with a
/// strict wall-clock timeout, killing and reaping the child if it does not
/// finish within `timeout`.
pub(crate) fn run_cmd_timeout(
    bin: &str,
    args: &[&str],
    timeout: std::time::Duration,
) -> Option<std::process::Output> {
    use std::process::Stdio;

    let mut cmd = Command::new(bin);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    ends_with_app(&mut cmd);
    let mut child = cmd.spawn().ok()?;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut s) = stdout_pipe.take() {
            let _ = s.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut s) = stderr_pipe.take() {
            let _ = s.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_handle.join().unwrap_or_default();
                let stderr = err_handle.join().unwrap_or_default();
                return Some(std::process::Output { status, stdout, stderr });
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Queries the XDG Desktop Portal (`org.freedesktop.portal.Settings`) for an
/// `org.freedesktop.appearance` `u32` setting (`color-scheme` or `reduced-motion`).
fn read_portal_appearance_u32(key: &str) -> Option<u32> {
    non_tokio(|| {
        let conn = zbus::blocking::Connection::session().ok()?;
        if !dbus_name_has_owner(&conn, "org.freedesktop.portal.Desktop") {
            return None;
        }
        let msg = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "ReadOne",
                &("org.freedesktop.appearance", key),
            )
            .ok()?;
        let body = msg.body();
        if let Ok(val) = body.deserialize::<zbus::zvariant::OwnedValue>() {
            if let Ok(n) = u32::try_from(&val) {
                return Some(n);
            }
            if let zbus::zvariant::Value::Value(inner) = &*val
                && let Ok(n) = u32::try_from(&**inner)
            {
                return Some(n);
            }
        }
        None
    })
}

/// Whether the desktop prefers a dark color scheme.
pub fn system_dark() -> bool {
    // XDG Desktop Portal `color-scheme`: 1 = prefer dark, 2 = prefer light, 0 = no preference.
    match read_portal_appearance_u32("color-scheme") {
        Some(1) => return true,
        Some(2) => return false,
        _ => {}
    }
    let gtk_theme = std::env::var("GTK_THEME").ok();
    let gsettings = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let kdeglobals = dirs::config_dir().and_then(|c| fs::read_to_string(c.join("kdeglobals")).ok());
    parse_system_dark_sources(gtk_theme.as_deref(), gsettings.as_deref(), kdeglobals.as_deref())
}

/// Whether desktop animations are turned off.
pub fn reduce_motion() -> bool {
    // XDG Desktop Portal `reduced-motion`: 1 = reduced motion enabled.
    if read_portal_appearance_u32("reduced-motion") == Some(1) {
        return true;
    }
    // KDE's animation speed set to instant.
    if animation_factor() <= 0.0 {
        return true;
    }
    if let Ok(output) =
        Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "enable-animations"]).output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if text.trim() == "false" {
            return true;
        }
    }
    false
}

/// KDE's animation speed, which stretches or shortens every animation: 1 is normal, more is slower and
/// 0 is instant. 1 where the desktop doesn't set it.
pub fn animation_factor() -> f64 {
    let kdeglobals = dirs::config_dir().and_then(|c| fs::read_to_string(c.join("kdeglobals")).ok());
    parse_animation_factor(kdeglobals.as_deref())
}

/// `AnimationDurationFactor` in kdeglobals' `[KDE]` group, kept between 0 and 4; 1 when it's missing or
/// isn't a number.
pub(crate) fn parse_animation_factor(kdeglobals: Option<&str>) -> f64 {
    let Some(text) = kdeglobals else { return 1.0 };
    let mut in_kde = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_kde = line == "[KDE]";
        } else if in_kde
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "AnimationDurationFactor"
            && let Ok(factor) = value.trim().parse::<f64>()
            && factor.is_finite()
        {
            return factor.clamp(0.0, 4.0);
        }
    }
    1.0
}

/// Returns the usable desktop work area `(x, y, width, height)` in physical pixels.
pub fn work_area() -> Option<(i32, i32, i32, i32)> {
    let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
    if crate::bridge::native::ffi::linux_work_area(&mut x, &mut y, &mut w, &mut h) && w > 0 && h > 0 {
        return Some((x, y, w, h));
    }
    if crate::bridge::native::ffi::linux_screen_geometry(&mut x, &mut y, &mut w, &mut h) && w > 0 && h > 0 {
        return Some((x, y, w, h));
    }
    if std::env::var_os("DISPLAY").is_some()
        && let Ok(output) = Command::new("xprop").args(["-root", "_NET_WORKAREA"]).output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some((_, rhs)) = text.split_once('=') {
            let nums: Vec<i32> =
                rhs.split(',').filter_map(|p| p.trim().parse::<i32>().ok()).take(4).collect();
            if let [rx, ry, rw, rh] = nums.as_slice()
                && *rw > 0
                && *rh > 0
            {
                return Some((*rx, *ry, *rw, *rh));
            }
        }
    }
    if cfg!(test) { Some((0, 0, 1920, 1080)) } else { None }
}

/// Fills `buf` with cryptographically strong random bytes from `/dev/urandom`.
pub fn secure_random(buf: &mut [u8]) -> bool {
    if buf.is_empty() {
        return true;
    }
    let Ok(mut file) = fs::File::open("/dev/urandom") else {
        return false;
    };
    file.read_exact(buf).is_ok()
}

/// Milliseconds from UTC to local time at `at_ms` (Unix epoch ms).
/// East of UTC is positive.
pub fn local_offset_ms(at_ms: i64) -> i64 {
    let secs = at_ms.div_euclid(1_000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` is thread-safe and writes into caller-provided `tm`.
    let res = unsafe { libc::localtime_r(&secs, &mut tm) };
    if res.is_null() {
        return 0;
    }
    (tm.tm_gmtoff as i64).saturating_mul(1_000)
}

/// Bytes a normal user can still write to the drive holding `path`, or
/// `None` if `path` doesn't exist yet.
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c_path` is a valid NUL-terminated string and `stat` is valid writable memory.
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block_size = if stat.f_frsize > 0 { stat.f_frsize as u64 } else { stat.f_bsize as u64 };
    Some((stat.f_bavail as u64).saturating_mul(block_size))
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    /// A private bus from `dbus-daemon`, stopped when dropped.
    pub(super) struct TestBus {
        daemon: std::process::Child,
        address: String,
    }

    impl TestBus {
        pub(super) fn start() -> Option<Self> {
            use std::io::BufRead;
            let mut daemon = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address"])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .ok()?;
            let mut address = String::new();
            std::io::BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
            Some(Self { daemon, address: address.trim().to_owned() })
        }

        pub(super) fn connect(&self) -> zbus::blocking::connection::Builder<'static> {
            zbus::blocking::connection::Builder::address(self.address()).unwrap()
        }

        pub(super) fn address(&self) -> &str {
            &self.address
        }
    }

    impl Drop for TestBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    fn bus_id(conn: &Connection) -> zbus::Result<String> {
        conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetId",
            &(),
        )?
        .body()
        .deserialize()
    }

    #[test]
    fn only_a_dead_connection_is_worth_a_second_try() {
        let io = |kind: std::io::ErrorKind| zbus::Error::InputOutput(Arc::new(kind.into()));
        assert_eq!(retry_once(Ok(1), || panic!("it was answered")), Some(1));
        assert_eq!(retry_once(Err(io(std::io::ErrorKind::BrokenPipe)), || Some(2)), Some(2));
        assert_eq!(retry_once::<i32>(Err(io(std::io::ErrorKind::UnexpectedEof)), || None), None);
        assert_eq!(retry_once(Err(zbus::Error::Handshake("no".into())), || Some(3)), Some(3));
        assert_eq!(retry_once::<i32>(Err(zbus::Error::InvalidReply), || panic!("it was answered")), None);
    }

    #[test]
    fn threads_that_open_at_once_end_up_on_one_connection() {
        let kept = Kept::new();
        // A second thread gets there first, while this one is opening.
        let conn = kept.get(
            |_| true,
            || {
                assert_eq!(kept.get(|_| true, || Some("first")).as_deref(), Some(&"first"));
                Some("second")
            },
        );
        assert_eq!(conn.as_deref(), Some(&"first"));
        assert_eq!(kept.get(|_| true, || panic!("one is kept")).as_deref(), Some(&"first"));
        // The first one dies: both threads want another, one opens it.
        let dead = conn.unwrap();
        let other = |new: &Arc<&str>| !Arc::ptr_eq(new, &dead);
        assert_eq!(kept.get(other, || None), None);
        assert_eq!(kept.get(other, || Some("third")).as_deref(), Some(&"third"));
        assert_eq!(kept.get(other, || panic!("already replaced")).as_deref(), Some(&"third"));
    }

    #[test]
    fn a_bus_that_dies_under_two_callers_is_opened_again() {
        let (Some(first), Some(second)) = (TestBus::start(), TestBus::start()) else {
            eprintln!("skipped: dbus-daemon isn't installed");
            return;
        };
        let kept = Kept::new();
        let opened = AtomicUsize::new(0);
        let bus = Mutex::new(Some(first));
        let open = || {
            opened.fetch_add(1, Ordering::SeqCst);
            bus.lock().unwrap().as_ref().ok_or(zbus::Error::Unsupported)?.connect().build()
        };
        let first_id = with_kept(&kept, open, bus_id).unwrap();
        assert_eq!(with_kept(&kept, open, bus_id), Some(first_id.clone()));
        assert_eq!(opened.load(Ordering::SeqCst), 1, "the connection is kept");

        // Nobody there to answer: no second try, and the connection stays.
        let hint = with_kept(&kept, open, |conn| session_property::<bool>(conn, "LockedHint"));
        assert_eq!(hint, None);
        assert_eq!(opened.load(Ordering::SeqCst), 1);

        // Both callers hold the first bus's connection when it dies.
        let (holding, died) = (Barrier::new(3), Barrier::new(3));
        let ids = std::thread::scope(|s| {
            let ask = || {
                let mut tries = 0;
                with_kept(&kept, open, |conn| {
                    tries += 1;
                    if tries == 1 {
                        holding.wait();
                        died.wait();
                    }
                    bus_id(conn)
                })
            };
            let callers = [s.spawn(ask), s.spawn(ask)];
            holding.wait();
            drop(bus.lock().unwrap().replace(second));
            died.wait();
            callers.map(|caller| caller.join().unwrap())
        });
        assert!(ids[0].is_some() && ids[0] == ids[1] && ids[0] != Some(first_id));
        let after = opened.load(Ordering::SeqCst);
        assert!((2..=3).contains(&after));
        assert_eq!(with_kept(&kept, open, bus_id), ids[0]);
        assert_eq!(opened.load(Ordering::SeqCst), after, "the new connection is kept");

        // No bus at all: no answer, and the next one is found once it's there.
        drop(bus.lock().unwrap().take());
        assert_eq!(with_kept(&kept, open, bus_id), None);
        *bus.lock().unwrap() = TestBus::start();
        assert!(with_kept(&kept, open, bus_id).is_some());
    }

    #[test]
    #[ignore = "asks this machine's logind"]
    fn the_kept_connection_says_what_a_new_one_does() {
        let asked_anew = || {
            let conn = Connection::system().ok()?;
            let logind = "org.freedesktop.login1";
            let path = "/org/freedesktop/login1/session/auto";
            let session =
                zbus::blocking::Proxy::new(&conn, logind, path, "org.freedesktop.login1.Session").ok()?;
            session.get_property::<bool>("LockedHint").ok()
        };
        for _ in 0..3 {
            assert_eq!(input::lock_state(), asked_anew());
        }
    }

    #[test]
    fn animation_factor_reads_kdes_group_only() {
        let reads = |text: Option<&str>, want: f64| (parse_animation_factor(text) - want).abs() < 1e-9;
        assert!(reads(None, 1.0));
        assert!(reads(Some("[KDE]\nAnimationDurationFactor=0.5\n"), 0.5));
        assert!(reads(Some("[KDE]\nAnimationDurationFactor=0\n"), 0.0));
        assert!(reads(Some("[KDE]\nAnimationDurationFactor=100\n"), 4.0));
        assert!(reads(Some("[KDE]\nAnimationDurationFactor=fast\n"), 1.0));
        assert!(reads(Some("[KDE]\nAnimationDurationFactor=NaN\n"), 1.0));
        assert!(reads(Some("[KDE]\n AnimationDurationFactor = 2\n"), 2.0));
        // The same key in another group isn't the animation speed.
        assert!(reads(Some("[General]\nAnimationDurationFactor=2\n"), 1.0));
        assert!(reads(Some("[General]\nx=1\n\n[KDE]\nAnimationDurationFactor=2\n"), 2.0));
    }

    #[test]
    fn reads_os_info_without_panicking() {
        assert!(!os_version().is_empty());
        let _ = machine_guid();
        let _ = is_laptop();
        let _ = power_saver();
        let _ = system_dark();
        let _ = reduce_motion();
        assert!(work_area().is_some());
    }

    #[test]
    fn only_the_power_saver_profile_saves_power() {
        assert!(saves_power("power-saver"));
        assert!(saves_power(" Power-Saver\n"));
        assert!(!saves_power("balanced"));
        assert!(!saves_power("performance"));
        assert!(!saves_power(""));
    }

    #[test]
    fn parses_os_release_pretty_name() {
        let sample = "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nID=ubuntu\n";
        assert_eq!(os_release_value(sample, "PRETTY_NAME").as_deref(), Some("Ubuntu 24.04.1 LTS"));
    }

    #[test]
    fn reads_os_release_values_however_they_are_quoted() {
        let value = |text: &str, key: &str| os_release_value(text, key);
        assert_eq!(value("ID=\"fedora\"\n", "ID").as_deref(), Some("fedora"));
        assert_eq!(value("ID='arch'\n", "ID").as_deref(), Some("arch"));
        assert_eq!(value("ID=ubuntu\n", "ID").as_deref(), Some("ubuntu"));
        assert_eq!(value("PRETTY_NAME='Arch Linux'\n", "PRETTY_NAME").as_deref(), Some("Arch Linux"));
        assert_eq!(value("PRETTY_NAME=Debian\n", "PRETTY_NAME").as_deref(), Some("Debian"));
        // Missing, empty, or only another key that starts the same way.
        assert_eq!(value("NAME=Ubuntu\n", "ID"), None);
        assert_eq!(value("ID=\"\"\n", "ID"), None);
        assert_eq!(value("ID=\n", "ID"), None);
        assert_eq!(value("ID_LIKE=debian\nVERSION_ID=26.04\n", "ID"), None);
        assert_eq!(value("PRETTY_NAME=\"\"\n", "PRETTY_NAME"), None);
        assert_eq!(value("", "PRETTY_NAME"), None);
        // The first one with a value counts.
        assert_eq!(value("ID=\nID=debian\n", "ID").as_deref(), Some("debian"));
    }

    #[test]
    fn names_the_distro_and_its_version_from_os_release() {
        let ubuntu = "PRETTY_NAME=\"Ubuntu 26.04.1 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\n\
                      ID=ubuntu\nID_LIKE=debian\nLOGO=ubuntu-logo\n";
        assert_eq!(distro_from(ubuntu).as_deref(), Some("ubuntu"));
        assert_eq!(os_label_from(ubuntu), "Ubuntu 26.04");

        // A derivative without a mark of its own has none: ID_LIKE isn't read.
        let unknown = "NAME=\"Nosuch OS\"\nVERSION_ID=1\nID=nosuch\nID_LIKE=ubuntu\n";
        assert_eq!(distro_from(unknown), None);
        assert_eq!(os_label_from(unknown), "Nosuch OS 1");

        let no_id = "NAME=\"Something\"\nPRETTY_NAME=\"Something 2\"\n";
        assert_eq!(distro_from(no_id), None);
        assert_eq!(os_label_from(no_id), "Something 2");

        // A rolling distro has no VERSION_ID.
        let rolling = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\n";
        assert_eq!(distro_from(rolling).as_deref(), Some("arch"));
        assert_eq!(os_label_from(rolling), "Arch Linux");

        let tumbleweed =
            "NAME=\"openSUSE Tumbleweed\"\nPRETTY_NAME=\"openSUSE Tumbleweed\"\nID=\"opensuse-tumbleweed\"\n";
        assert_eq!(distro_from(tumbleweed).as_deref(), Some("opensuse"));
        assert_eq!(os_label_from(tumbleweed), "openSUSE Tumbleweed");

        assert_eq!(distro_from(""), None);
        assert_eq!(os_label_from(""), "Linux");
    }

    #[test]
    fn parses_system_dark_across_gtk_gnome_and_kde_sources() {
        assert!(parse_system_dark_sources(Some("Adwaita-dark"), Some("'prefer-light'"), None));
        assert!(!parse_system_dark_sources(Some("Adwaita-light"), Some("'prefer-dark'"), None));
        assert!(parse_system_dark_sources(None, Some("'prefer-dark'\n"), None));
        assert!(!parse_system_dark_sources(None, Some("'prefer-light'\n"), None));
        assert!(!parse_system_dark_sources(None, Some("'default'\n"), None));
        assert!(parse_system_dark_sources(None, None, Some("[General]\nColorScheme=BreezeDark\n")));
        assert!(!parse_system_dark_sources(None, None, Some("[General]\nColorScheme=BreezeLight\n")));
        assert!(parse_system_dark_sources(None, None, None));
    }

    #[test]
    fn fills_secure_random_bytes() {
        let mut buf = [0u8; 32];
        assert!(secure_random(&mut buf));
        assert!(buf.iter().any(|&b| b != 0));
    }

    #[test]
    fn local_offset_ms_returns_reasonable_timezone_offset() {
        let offset = local_offset_ms(1_700_000_000_000);
        assert!((-14 * 3_600_000..=14 * 3_600_000).contains(&offset));
    }

    #[test]
    fn free_space_queries_existing_directory() {
        let temp = std::env::temp_dir();
        assert!(free_space(&temp).is_some());
        assert!(free_space(std::path::Path::new("/nonexistent/g7link/path/xyz")).is_none());
    }
}
