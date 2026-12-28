// SPDX-License-Identifier: GPL-3.0-or-later
//! The portal's stream, read from PipeWire in this process.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    pc_mirror::{monotonic_us, portal::Negotiated},
    recorder::{
        canvas::Canvas,
        floating,
        hand::{Clicking, Pointing},
        pen::Ground,
        veil::{Seen, Veil},
    },
    sys::{
        launcher_clicks::Watch,
        picture::{Area, Picture, Still},
        pipewire::{Next, PictureStream},
    },
};

use super::{Frame, MOST_FPS, Reader, Slot, Source};

/// How long the first picture may take.
const FIRST: Duration = Duration::from_secs(4);
/// How often a screen that stands still is asked whether to stop.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// Connects to a session's stream and waits for its first picture, which says
/// how large it is. A desktop that stands still sends no second one. `pointer`
/// if that comes beside it.
pub(super) fn open(
    session: &Negotiated,
    window: bool,
    pointer: bool,
) -> Result<(PictureStream, Still), String> {
    let remote = session.remote.try_clone().map_err(|e| e.to_string())?;
    let mut stream = PictureStream::open(remote, session.node_id, MOST_FPS, window, pointer)?;
    let until = Instant::now() + FIRST;
    let mut first = None;
    loop {
        match stream.next(until.saturating_duration_since(Instant::now()), |p| first = Still::of(&p)) {
            Next::Ended(why) => return Err(why),
            _ if Instant::now() >= until && first.is_none() => return Err("no picture came".to_owned()),
            Next::Picture | Next::Pointer | Next::Nothing => {}
        }
        if let Some(first) = first {
            return Ok((stream, first));
        }
    }
}

/// The newest picture that's there by now, if one came since the last.
pub(super) fn newest(stream: &mut PictureStream) -> Option<Still> {
    let mut newest = None;
    stream.next(Duration::ZERO, |picture| newest = Still::of(&picture));
    newest
}

/// Dropping it ends the reading first, and then the session.
pub(super) struct Live {
    /// Tells when it's clicked, where that can be known.
    _clicks: Option<Watch>,
    reader: Reader,
    session: Session,
}

struct Session(Negotiated);

impl Drop for Session {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Live {
    /// `clicking` is what's done with clicks, should they be known. The
    /// recorder's controls are in the pictures if it `shows_all`.
    pub(super) fn start(
        session: Negotiated,
        (stream, first): (PictureStream, Still),
        clicking: Clicking,
        part: Option<Area>,
        shows_all: bool,
        (width, height): (u32, u32),
        fps: u32,
    ) -> Result<Self, String> {
        let session = Session(session);
        let canvas = Canvas::new(width, height);
        let veil = shows_all.then(|| Veil::new(session.0.place.map(|area| Ground { area, pixels: false })));
        let drawing = Drawing { part, canvas, veil, nv12: Vec::new(), area: None };
        let tells = stream.tells_pointer();
        let reader = Reader::start(move |stop, slot| read(stream, first, drawing, fps, stop, slot))?;
        // Only a pointer that's known can say where it was.
        let clicks = tells.then(|| watch(&reader.slot, clicking)).flatten();
        Ok(Self { _clicks: clicks, reader, session })
    }
}

fn watch(slot: &Arc<Slot>, clicking: Clicking) -> Option<Watch> {
    let (known, lost, slot) = (Arc::clone(slot), Arc::clone(slot), Arc::clone(slot));
    let clicked = move || {
        if slot.mouse.presses(monotonic_us(), false, true) {
            slot.nudge();
        }
    };
    Watch::begin(move || known.mouse.knows(clicking), clicked, move || lost.mouse.knows(Clicking::Unknown))
}

impl Source for Live {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.reader.slot)
    }

    fn allowed(&self) -> bool {
        self.session.0.alive()
    }
}

/// The part of the pictures that's recorded, and what it's drawn on.
struct Drawing {
    part: Option<Area>,
    canvas: Canvas,
    veil: Option<Veil>,
    nv12: Vec<u8>,
    /// Where that part was in the last picture.
    area: Option<Area>,
}

impl Drawing {
    fn draw(&mut self, picture: &Picture<'_>, slot: &Slot) {
        let began = Instant::now();
        if self.veil.as_mut().is_some_and(|veil| veil.lift(picture) == Seen::Hidden) {
            return;
        }
        let mended = self.veil.as_ref().and_then(Veil::mended);
        // The screen may have another size by now, without this part.
        let area =
            self.part.map_or(Some(picture.shown), |part| picture.shown.part(part).within(picture.shown));
        if area.is_some_and(|area| self.canvas.draw_mended(picture, mended, area, &mut self.nv12)) {
            self.area = area;
            let took_us = began.elapsed().as_micros() as u64;
            let nv12 = std::mem::take(&mut self.nv12);
            self.nv12 = slot.put(Frame { nv12, at_us: picture.at_us, took_us });
        }
    }

    fn point(&self, stream: &PictureStream, slot: &Slot) {
        if let Some(area) = self.area
            && let Some(point) = stream.pointer()
        {
            let (at_us, place) = (monotonic_us(), point.as_ref().map(|point| point.at));
            let on = place.and_then(|at| self.veil.as_ref()?.is_on_controls(at));
            floating::pointer_seen(at_us, place, on);
            let now = point.and_then(|point| Pointing::on(&self.canvas, area, &point));
            if slot.mouse.points(at_us, now) {
                slot.nudge();
            }
        }
    }
}

fn read(
    mut stream: PictureStream,
    first: Still,
    mut drawing: Drawing,
    fps: u32,
    stop: &AtomicBool,
    slot: &Slot,
) {
    drawing.draw(&first.picture(), slot);
    drop(first);
    while !stop.load(Ordering::Relaxed) {
        drawing.point(&stream, slot);
        let began = Instant::now();
        match stream.next(LOOK_EVERY, |picture| drawing.draw(&picture, slot)) {
            Next::Picture | Next::Pointer => {
                drawing.point(&stream, slot);
                // The newest waits meanwhile. A little early is on time.
                let interval = Duration::from_secs(1) / slot.fps().unwrap_or(fps).max(1);
                std::thread::sleep((interval * 3 / 4).saturating_sub(began.elapsed()));
            }
            Next::Nothing => {}
            Next::Ended(why) => {
                tracing::info!(%why, "the screen's stream ended");
                return;
            }
        }
    }
}
