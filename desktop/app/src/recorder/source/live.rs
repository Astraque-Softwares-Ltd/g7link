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
    pc_mirror::portal::Negotiated,
    recorder::canvas::Canvas,
    sys::{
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
/// how large it is. A desktop that stands still sends no second one.
pub(super) fn open(session: &Negotiated, window: bool) -> Result<(PictureStream, Still), String> {
    let remote = session.remote.try_clone().map_err(|e| e.to_string())?;
    let mut stream = PictureStream::open(remote, session.node_id, MOST_FPS, window)?;
    let until = Instant::now() + FIRST;
    let mut first = None;
    loop {
        match stream.next(until.saturating_duration_since(Instant::now()), |p| first = Still::of(&p)) {
            Next::Ended(why) => return Err(why),
            _ if Instant::now() >= until && first.is_none() => return Err("no picture came".to_owned()),
            Next::Picture | Next::Nothing => {}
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
    pub(super) fn start(
        session: Negotiated,
        stream: PictureStream,
        first: Still,
        part: Option<Area>,
        (width, height): (u32, u32),
        fps: u32,
    ) -> Result<Self, String> {
        let session = Session(session);
        let canvas = Canvas::new(width, height);
        let reader = Reader::start(move |stop, slot| read(stream, first, part, canvas, fps, stop, slot))?;
        Ok(Self { reader, session })
    }
}

impl Source for Live {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.reader.slot)
    }

    fn allowed(&self) -> bool {
        self.session.0.alive()
    }
}

fn read(
    mut stream: PictureStream,
    first: Still,
    part: Option<Area>,
    mut canvas: Canvas,
    fps: u32,
    stop: &AtomicBool,
    slot: &Slot,
) {
    let mut nv12 = Vec::new();
    let mut draw = |picture: &Picture<'_>| {
        let began = Instant::now();
        // The screen may have another size by now, without this part.
        let area = part.map_or(Some(picture.shown), |part| picture.shown.part(part).within(picture.shown));
        if area.is_some_and(|area| canvas.draw(picture, area, &mut nv12)) {
            let took_us = began.elapsed().as_micros() as u64;
            nv12 = slot.put(Frame { nv12: std::mem::take(&mut nv12), at_us: picture.at_us, took_us });
        }
    };
    draw(&first.picture());
    drop(first);
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        match stream.next(LOOK_EVERY, |picture| draw(&picture)) {
            Next::Picture => {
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
