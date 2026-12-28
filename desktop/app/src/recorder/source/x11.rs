// SPDX-License-Identifier: GPL-3.0-or-later
//! The X11 screen or a window on it, read as many times a second as it's
//! recorded.

use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use g7link_core::PcCaptureError;

use crate::{
    pc_mirror::monotonic_us,
    recorder::{
        canvas::Canvas,
        choose::Spot,
        hand::{Clicking, Pointing},
        pen::Ground,
        veil::{Seen, Veil},
    },
    sys::{
        picture::Still,
        x11_screen::{self, Look, Monitor, Target, Window, X11Screen},
    },
};

use super::{Answer, Ask, Chosen, Frame, Offer, Reader, Slot, Source, What, choose_part, part_as_before};

/// For so long nothing can be read before the screen counts as gone.
const GONE: Duration = Duration::from_secs(1);

/// All of the screen as it is now.
fn still() -> Result<Still, PcCaptureError> {
    let failed = |error: &str| PcCaptureError::Failed(error.to_owned());
    let mut screen = X11Screen::open(Target::Everything, false).map_err(PcCaptureError::Failed)?;
    let mut still = None;
    screen.look(monotonic_us(), |picture| still = Still::of(&picture));
    still.ok_or_else(|| failed("the screen can't be read"))
}

/// Has the user choose one of what `find` gives. Its name and place come with
/// it.
fn one_of<T>(ask: &Ask<'_>, find: fn() -> Vec<T>, spot: fn(&T) -> Spot) -> Result<T, PcCaptureError> {
    ask.choose.clear();
    let still = still()?;
    let mut found = find();
    match ask.choose.choose(still, Offer::OneOf(found.iter().map(spot).collect())) {
        Some(Answer::One(n)) if n < found.len() => Ok(found.swap_remove(n)),
        _ => Err(PcCaptureError::Declined),
    }
}

/// Which part, window or monitor to record, as the desktop has no dialog for
/// it here.
pub(super) fn choose(ask: &Ask<'_>) -> Result<(Target, Option<Chosen>), PcCaptureError> {
    match ask.what {
        What::Screen => {
            let monitors = x11_screen::monitors();
            if monitors.len() < 2 {
                return Ok((Target::Everything, None));
            }
            if let Some(before) = ask.monitor.filter(|before| monitors.iter().any(|m| m.area == *before)) {
                return Ok((Target::Part(before), None));
            }
            let spot = |m: &Monitor| Spot { name: m.name.clone(), area: m.area };
            let Monitor { area, .. } = one_of(ask, x11_screen::monitors, spot)?;
            Ok((Target::Part(area), Some(Chosen::Monitor(area))))
        }
        What::Window => {
            let spot = |w: &Window| Spot { name: w.title.clone(), area: w.area };
            Ok((Target::Window(one_of(ask, x11_screen::windows, spot)?.id), None))
        }
        What::Area => {
            let screen = X11Screen::open(Target::Everything, false).ok().and_then(|s| s.size());
            if let Some(part) = screen.and_then(|screen| part_as_before(ask, screen)) {
                return Ok((Target::Part(part), None));
            }
            ask.choose.clear();
            let part = choose_part(ask, still()?)?;
            Ok((Target::Part(part.area), Some(Chosen::Part(part))))
        }
        What::Camera => Err(PcCaptureError::Unsupported),
    }
}

pub(super) struct X11(Reader);

impl X11 {
    pub(super) fn start(
        mut screen: X11Screen,
        clicking: Clicking,
        (width, height): (u32, u32),
        fps: u32,
    ) -> Result<Self, String> {
        let reader = Reader::start(move |stop, slot| {
            let mut canvas = Canvas::new(width, height);
            // Nothing is in front of a window that's read by itself.
            let ground = screen.ground().map(|area| Ground { area, pixels: true });
            let mut veil = ground.is_some().then(|| Veil::new(ground));
            let mut nv12 = Vec::new();
            let mut read = Instant::now();
            let mut area = None;
            slot.mouse.knows(clicking);
            while read.elapsed() < GONE && !stop.load(Ordering::Relaxed) {
                let (began, at_us) = (Instant::now(), monotonic_us());
                let mut drawn = false;
                let look = screen.look(at_us, |p| {
                    area = Some(p.shown);
                    if veil.as_mut().is_none_or(|veil| veil.lift(&p) == Seen::Clear) {
                        let mended = veil.as_ref().and_then(Veil::mended);
                        drawn = canvas.draw_mended(&p, mended, p.shown, &mut nv12);
                    }
                });
                // A screen that stands still costs only the reading.
                if drawn {
                    let took_us = began.elapsed().as_micros() as u64;
                    nv12 = slot.put(Frame { nv12: std::mem::take(&mut nv12), at_us, took_us });
                }
                if look != Look::Failed {
                    read = Instant::now();
                }
                if let Some(area) = area
                    && let Some(now) = screen.mouse()
                {
                    let moved = slot.mouse.points(at_us, Pointing::on(&canvas, area, &now.point));
                    if slot.mouse.presses(at_us, now.down, now.pressed) || moved {
                        slot.nudge();
                    }
                }
                let interval = Duration::from_secs(1) / slot.fps().unwrap_or(fps).max(1);
                std::thread::sleep(interval.saturating_sub(began.elapsed()));
            }
        })?;
        Ok(Self(reader))
    }
}

impl Source for X11 {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.0.slot)
    }

    fn allowed(&self) -> bool {
        true
    }
}
