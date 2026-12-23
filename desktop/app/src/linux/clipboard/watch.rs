// SPDX-License-Identifier: GPL-3.0-or-later
//! Following the clipboard, and telling of what another app copied.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::read::{NO_DATA_CONTROL, is_gnome_wayland, read, wayland_helpers};
use super::{
    Clip, LAST_REPORTED, LAST_WRITTEN_RICH, MAYBE_STALE, ON_COPY, ON_PRIVATE, OWN_PRIVATE_AT,
    OWN_PRIVATE_ECHO, SHELL_PRIVATE, Seen, classify, fingerprint, has_display_server, is_wayland,
};

/// Records the fingerprint of whatever is currently on the clipboard so that
/// pre-existing clipboard contents at app startup are never sent to the phone.
pub(crate) fn seed_initial_clipboard() {
    let initial = fingerprint(&read());
    *LAST_REPORTED.lock().unwrap_or_else(|e| e.into_inner()) = initial;
}

/// Starts watching the Linux clipboard on a background thread (`"clipboard"`).
/// Newly copied text or images that are not marked private and were not
/// written by G7 Link are passed to `on_copy`; `on_private` hears that
/// something private was copied.
pub fn start<F>(on_copy: F, on_private: fn())
where
    F: Fn(Clip) + Send + Sync + 'static,
{
    if ON_COPY.set(Box::new(on_copy)).is_err() {
        return;
    }
    let _ = ON_PRIVATE.set(on_private);
    if !has_display_server() {
        return;
    }
    seed_initial_clipboard();
    let spawned = std::thread::Builder::new().name("clipboard".into()).spawn(watcher_loop);
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "can't start Linux clipboard watcher");
    }
    if is_wayland() && super::super::data_control::start(on_data_control_change) {
        // What was already on the clipboard stays where it is. Qt couldn't see it.
        seed_initial_clipboard();
        return;
    }
    // Mutter has no data-control: copies in other apps come through the
    // extension, once it answers.
    if is_gnome_wayland() {
        super::super::shell_clipboard::follow(on_shell_copy);
    }
    if wayland_helpers() {
        let spawned = std::thread::Builder::new().name("clipboard-wayland".into()).spawn(wayland_watch_loop);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "can't start the Wayland clipboard watcher");
        }
    }
}

/// `read` waits on other apps, so not on the connection's own thread: our own
/// clip would then wait on the thread that has to send it.
fn on_data_control_change() {
    let _ = std::thread::Builder::new().name("clipboard-changed".into()).spawn(|| {
        if let Some(on_copy) = ON_COPY.get() {
            let _ = report_if_changed(read(), on_copy);
        }
    });
}

fn on_shell_copy(clip: Clip) {
    {
        let mut written = SHELL_PRIVATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(text) = written.as_deref()
            && !is_own_private_echo(text, &clip)
        {
            *written = None;
        }
    }
    if let Some(on_copy) = ON_COPY.get() {
        let _ = report_if_changed(clip, on_copy);
    }
}

/// Follows the clipboard while another app has focus, on compositors with only
/// the older data-control protocol, which wl-clipboard knows.
fn wayland_watch_loop() {
    use std::os::unix::process::CommandExt;

    loop {
        let started = Instant::now();
        let mut command = Command::new("wl-paste");
        command.args(["--watch", "echo"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        // SAFETY: only async-signal-safe `prctl` runs between fork and exec. The
        // signal follows this thread, which lives as long as the app.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let Ok(mut child) = command.spawn() else {
            NO_DATA_CONTROL.store(true, Ordering::Release);
            return;
        };
        if let Some(stdout) = child.stdout.take() {
            for _ in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(on_copy) = ON_COPY.get() {
                    let _ = report_if_changed(read(), on_copy);
                }
            }
        }
        let _ = child.wait();
        if started.elapsed() < Duration::from_secs(2) {
            tracing::info!("the compositor has no data-control; the clipboard follows only with focus");
            NO_DATA_CONTROL.store(true, Ordering::Release);
            return;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn watcher_loop() {
    let mut seeded_from_qt = false;
    let mut last_seq = crate::bridge::native::ffi::linux_clipboard_sequence();
    loop {
        let next_seq = crate::bridge::native::ffi::linux_clipboard_wait_change(last_seq, 2000);
        if !seeded_from_qt {
            let mut is_priv = false;
            let mut has_files = false;
            let mut text = String::new();
            let mut html = String::new();
            let mut rtf = String::new();
            let mut png = Vec::new();
            if crate::bridge::native::ffi::linux_clipboard_read(
                true,
                &mut is_priv,
                &mut has_files,
                &mut text,
                &mut html,
                &mut rtf,
                &mut png,
            ) {
                seeded_from_qt = true;
                seed_initial_clipboard();
            }
        }
        if next_seq == last_seq {
            continue;
        }
        last_seq = next_seq;
        let clip = read();
        if let Some(on_copy) = ON_COPY.get() {
            let _ = report_if_changed(clip, on_copy);
        }
    }
}

fn just_wrote_private() -> bool {
    OWN_PRIVATE_AT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|at| at.elapsed() < OWN_PRIVATE_ECHO)
}

/// Whether the shell telling of `clip` is only G7 Link's own write of the
/// private `text` coming back: the text itself, or a private copy at once.
pub(super) fn is_own_private_echo(text: &str, clip: &Clip) -> bool {
    match clip {
        Clip::Text { text: now, .. } => now == text,
        Clip::Private => just_wrote_private(),
        _ => false,
    }
}

/// Something private is on the clipboard: told unless G7 Link just put it there.
fn private_copied() {
    if !just_wrote_private()
        && let Some(on_private) = ON_PRIVATE.get()
    {
        on_private();
    }
}

/// Evaluates `clip` against [`LAST_REPORTED`] and [`LAST_WRITTEN_RICH`],
/// invoking ` callback ` only when `clip` represents new non-private content.
pub(crate) fn report_if_changed<F>(mut clip: Clip, callback: F) -> bool
where
    F: FnOnce(Clip),
{
    if matches!(clip, Clip::Private) {
        private_copied();
    }
    if matches!(clip, Clip::Private | Clip::Empty) {
        return false;
    }
    if let Clip::Text { ref text, ref mut html, ref mut rtf } = clip
        && html.is_none()
        && rtf.is_none()
        && let Some((prev_text, saved_html, saved_rtf)) =
            LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()).clone()
        && prev_text == *text
    {
        *html = saved_html;
        *rtf = saved_rtf;
    }
    let Some(fp) = fingerprint(&clip) else {
        return false;
    };
    {
        let mut last = LAST_REPORTED.lock().unwrap_or_else(|e| e.into_inner());
        let mut stale = MAYBE_STALE.lock().unwrap_or_else(|e| e.into_inner());
        match classify(&fp, last.as_ref(), stale.as_ref()) {
            Seen::Stale => return false,
            Seen::Same => {
                *stale = None;
                return false;
            }
            Seen::New => {
                *stale = None;
                *last = Some(fp);
            }
        }
    }
    callback(clip);
    true
}
