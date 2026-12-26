// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen for a screenshot or a recording on this PC.

use std::sync::Arc;
use std::time::{Duration, Instant};

use g7link_core::{CapturePrompt, PcCaptureError};

use super::pixels::scale_bgra;
use super::portal::{open_pipewire_remote, portal_failed};
use super::screencast::{WAYLAND_CASTER, WaylandScreenCaster, is_wayland_screencast_available};
use super::size::target_dimensions;
use super::x11::{capture_screen, grab_still_x11, primary_screen_dimensions, x11_api};

/// How long a screenshot waits for the screen's first picture.
const STILL_WAIT: Duration = Duration::from_secs(5);
/// The first picture of a new stream can be half drawn: a screenshot is the
/// newest one this long after it.
const STILL_SETTLE: Duration = Duration::from_millis(200);
/// The largest screen a screenshot takes whole, in pixels.
const MAX_STILL_PIXELS: u64 = 8192 * 8192;
/// The longest side of a recording.
pub(crate) const RECORD_MAX_EDGE: u32 = 1920;

/// The screen at its own size, for a screenshot: through the screencast a
/// phone or a recording already uses (pointer included), or through a
/// session of its own without the pointer, which may ask the user first.
pub(crate) fn grab_still(prompt: CapturePrompt) -> Result<crate::sys::image::Bitmap, PcCaptureError> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return grab_still_x11();
    }
    if !is_wayland_screencast_available() {
        return Err(PcCaptureError::Unsupported);
    }
    let running = WAYLAND_CASTER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|c| (c.conn.clone(), c.session.clone(), c.node_id, c.src_w, c.src_h));
    match running {
        Some((conn, session, node_id, src_w, src_h)) => {
            let remote = open_pipewire_remote(&conn, &session)?;
            one_frame(&remote, node_id, src_w, src_h)
        }
        None => {
            // The session lasts while its connection does: until the picture is in.
            let session = WaylandScreenCaster::negotiate_portal(1, Some(prompt))?;
            one_frame(&session.remote, session.node_id, session.src_w, session.src_h)
        }
    }
}

/// One picture of stream `node_id` at `width` x `height`.
fn one_frame(
    remote: &std::os::fd::OwnedFd,
    node_id: u32,
    width: u32,
    height: u32,
) -> Result<crate::sys::image::Bitmap, PcCaptureError> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_STILL_PIXELS {
        return Err(portal_failed(format!("a {width}x{height} screen")));
    }
    let pipeline = WaylandScreenCaster::spawn_pipeline(remote, node_id, width, height);
    let (mut child, latest) = pipeline.ok_or_else(|| portal_failed("can't read the screen"))?;
    let deadline = Instant::now() + STILL_WAIT;
    let mut first_at: Option<Instant> = None;
    let frame = loop {
        let ready = latest.newest() > 0;
        if ready && first_at.is_none() {
            first_at = Some(Instant::now());
        }
        let settled = first_at.is_some_and(|at| at.elapsed() >= STILL_SETTLE);
        let ended = !matches!(child.try_wait(), Ok(None));
        if settled || ended || Instant::now() >= deadline {
            break latest.lock().bgra.take();
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = child.kill();
    let _ = child.wait();
    let bgra = frame.ok_or_else(|| portal_failed("no picture came"))?;
    Ok(crate::sys::image::Bitmap { width, height, bgra })
}

/// Where a recording gets the screen from, pointer included: the
/// screencast a phone sees when there is one, or one opened for it.
pub(crate) enum ScreenFeed {
    Wayland,
    X11,
}

/// A recording's next picture.
pub(crate) enum FeedFrame {
    Got,
    NotYet,
    /// The screen can't be read any more (the screencast stopped).
    Gone,
}

impl ScreenFeed {
    /// Opens the screen, asking the user first when the portal does
    /// (`prompt`). Returns the feed and the screen's size.
    pub(crate) fn open(prompt: CapturePrompt) -> Result<(ScreenFeed, u32, u32), PcCaptureError> {
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            if std::env::var_os("DISPLAY").is_none() || x11_api().is_none() {
                return Err(PcCaptureError::Unsupported);
            }
            let (width, height) = primary_screen_dimensions();
            return Ok((ScreenFeed::X11, width, height));
        }
        if !is_wayland_screencast_available() {
            return Err(PcCaptureError::Unsupported);
        }
        if let Some(caster) = WAYLAND_CASTER.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
            && caster.alive()
        {
            return Ok((ScreenFeed::Wayland, caster.src_w, caster.src_h));
        }
        // Not under the lock: the portal may wait for the user.
        let dims = |w: u32, h: u32| target_dimensions(w, h, RECORD_MAX_EDGE);
        let caster = WaylandScreenCaster::open(2, Some(prompt), dims)?;
        let (width, height) = (caster.src_w, caster.src_h);
        let mut guard = WAYLAND_CASTER.lock().unwrap_or_else(|e| e.into_inner());
        // A phone may have started seeing the screen meanwhile: its screencast stays.
        if guard.as_mut().is_none_or(|c| !c.alive()) {
            *guard = Some(caster);
        }
        Ok((ScreenFeed::Wayland, width, height))
    }

    /// The newest picture of the screen, at `width` x `height`.
    pub(crate) fn frame(&self, width: u32, height: u32, bgra: &mut Vec<u8>) -> FeedFrame {
        match self {
            ScreenFeed::X11 => {
                if capture_screen(None, width, height, bgra).is_some() {
                    FeedFrame::Got
                } else {
                    FeedFrame::NotYet
                }
            }
            ScreenFeed::Wayland => {
                let (slot, src_w, src_h) = {
                    let mut guard = WAYLAND_CASTER.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(caster) = guard.as_mut() else { return FeedFrame::Gone };
                    if !caster.alive() {
                        return FeedFrame::Gone;
                    }
                    (Arc::clone(&caster.latest_frame), caster.dst_w, caster.dst_h)
                };
                let latest = slot.lock();
                let Some(picture) = latest.bgra.as_ref() else { return FeedFrame::NotYet };
                if scale_bgra(picture, src_w, src_h, width, height, bgra) {
                    FeedFrame::Got
                } else {
                    FeedFrame::NotYet
                }
            }
        }
    }
}
