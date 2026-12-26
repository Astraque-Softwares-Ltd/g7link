// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a recording gets the screen from: the desktop portal's screencast on
//! Wayland, or the X11 screen. Whichever works here is found when it's opened.

use std::{
    io::Read,
    os::fd::OwnedFd,
    path::PathBuf,
    process::Child,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use g7link_core::PcCaptureError;

use crate::pc_mirror::{
    self, bgra_to_nv12, monotonic_us,
    portal::{self, Negotiated, PortalAsk, PortalNames},
};

/// The largest side a screen may have.
const MAX_SIDE: u32 = 16_384;

/// A picture as the encoders take it: NV12, BT.709, limited range.
#[derive(Debug, Default)]
pub(crate) struct Frame {
    pub(crate) nv12: Vec<u8>,
    /// When it reached the app, on the monotonic clock in microseconds.
    pub(crate) at_us: u64,
}

#[derive(Debug, Default)]
struct Waiting {
    newest: Option<Frame>,
    spare: Vec<Vec<u8>>,
    ended: bool,
}

/// Hands pictures from the thread that captures to the one that encodes. The
/// newest wins, and the buffers go round: none is made or copied per picture.
#[derive(Debug, Default)]
pub(crate) struct Slot {
    waiting: Mutex<Waiting>,
    arrived: Condvar,
}

#[derive(Debug)]
pub(crate) enum Taken {
    New(Frame),
    Nothing,
    /// The source ended, and nothing more comes.
    Ended,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Gives a new picture, and gets a buffer for the next.
    pub(crate) fn put(&self, frame: Frame) -> Vec<u8> {
        let mut waiting = self.lock();
        let next = match waiting.newest.replace(frame) {
            Some(late) => late.nv12,
            None => waiting.spare.pop().unwrap_or_default(),
        };
        drop(waiting);
        self.arrived.notify_all();
        next
    }

    pub(crate) fn end(&self) {
        self.lock().ended = true;
        self.arrived.notify_all();
    }

    /// Waits up to `wait` for a picture.
    pub(crate) fn take(&self, wait: Duration) -> Taken {
        let waiting = self.lock();
        let (mut waiting, _) = self
            .arrived
            .wait_timeout_while(waiting, wait, |w| w.newest.is_none() && !w.ended)
            .unwrap_or_else(|e| e.into_inner());
        match waiting.newest.take() {
            Some(frame) => Taken::New(frame),
            None if waiting.ended => Taken::Ended,
            None => Taken::Nothing,
        }
    }

    pub(crate) fn give_back(&self, buffer: Vec<u8>) {
        let mut waiting = self.lock();
        if waiting.spare.len() < 3 {
            waiting.spare.push(buffer);
        }
    }
}

/// A screen being captured. Dropping it stops the capture.
pub(crate) trait Source: Send {
    fn slot(&self) -> Arc<Slot>;
    /// Whether the desktop still lets it be seen. Asks the desktop, so not
    /// more than about once a second.
    fn allowed(&self) -> bool;
}

/// A screen that may be captured, before anything is read at full size.
#[derive(Debug)]
pub(crate) enum Screen {
    Portal(Negotiated),
    X11 { width: u32, height: u32, pointer: bool },
}

/// Whether this desktop lets the screen be recorded at all.
pub(crate) fn available() -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        pc_mirror::uses_screencast()
    } else {
        pc_mirror::x11_available()
    }
}

/// What the recorder asks the portal for: one monitor, chosen in the desktop's
/// own dialog and remembered in `remember`. The names are the recorder's own,
/// new each time, so it can run beside the phone's screencast.
pub(crate) fn screen_ask(pointer: bool, remember: PathBuf) -> PortalAsk {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let (pid, n) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    PortalAsk {
        types: 1,
        cursor_mode: if pointer { 2 } else { 1 },
        names: PortalNames {
            requests: ["create", "select", "start"].map(|kind| format!("g7link_rec_{kind}_{pid}_{n}")),
            session: format!("g7link_rec_session_{pid}_{n}"),
        },
        remember: Some(remember),
    }
}

impl Screen {
    /// Asks for the screen, which may wait for the user to choose one.
    pub(crate) fn open(pointer: bool, remember: PathBuf) -> Result<Screen, PcCaptureError> {
        if !available() {
            return Err(PcCaptureError::Unsupported);
        }
        let screen = if pc_mirror::uses_screencast() {
            Screen::Portal(portal::negotiate(&screen_ask(pointer, remember), None)?)
        } else {
            let (width, height) = pc_mirror::primary_screen_dimensions();
            Screen::X11 { width, height, pointer }
        };
        let (width, height) = screen.size();
        if !(2..=MAX_SIDE).contains(&width) || !(2..=MAX_SIDE).contains(&height) {
            return Err(PcCaptureError::Failed(format!("a {width}x{height} screen")));
        }
        Ok(screen)
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        match self {
            Screen::Portal(session) => (session.src_w, session.src_h),
            Screen::X11 { width, height, .. } => (*width, *height),
        }
    }

    /// Starts capturing at `width` x `height`, at most `fps` a second.
    pub(crate) fn start(self, width: u32, height: u32, fps: u32) -> Result<Box<dyn Source>, String> {
        match self {
            Screen::Portal(session) => Ok(Box::new(Cast::start(session, width, height)?)),
            Screen::X11 { pointer, .. } => Ok(Box::new(X11::start(width, height, fps, pointer)?)),
        }
    }
}

/// The bytes of a `width` x `height` picture, without padding.
pub(crate) fn nv12_len(width: u32, height: u32) -> usize {
    width as usize * height as usize * 3 / 2
}

// ---- Wayland ----

/// The portal's stream, read by gst-launch.
struct Cast {
    session: Negotiated,
    child: Child,
    reader: Option<JoinHandle<()>>,
    slot: Arc<Slot>,
}

/// gst-launch arguments: stream `node_id` through the portal's PipeWire
/// connection `fd`, whole and unstretched at `width` x `height`, as NV12 to
/// stdout. Scaled before it's converted: that's less to convert.
pub(crate) fn cast_args(fd: i32, node_id: u32, width: u32, height: u32) -> Vec<String> {
    let caps = format!(
        "video/x-raw,format=NV12,width={width},height={height},pixel-aspect-ratio=1/1,colorimetry=bt709"
    );
    let source = [format!("fd={fd}"), format!("path={node_id}")];
    ["-q", "pipewiresrc", &source[0], &source[1], "do-timestamp=true", "!"]
        .into_iter()
        .chain(["videoscale", "add-borders=true", "!", "videoconvert", "n-threads=0", "!"])
        .chain([caps.as_str(), "!", "fdsink", "fd=1"])
        .map(str::to_owned)
        .collect()
}

/// GStreamer pads each row of NV12 to four bytes.
fn padded(width: u32) -> usize {
    (width as usize).next_multiple_of(4)
}

/// Takes the padding out of a picture's rows.
fn unpad(nv12: &mut Vec<u8>, width: u32, height: u32) {
    let (stride, width, rows) = (padded(width), width as usize, height as usize * 3 / 2);
    if stride == width {
        return;
    }
    for row in 1..rows {
        nv12.copy_within(row * stride..row * stride + width, row * width);
    }
    nv12.truncate(rows * width);
}

/// Reads pictures from `pipe` into `slot` until it ends.
fn read_pictures(mut pipe: impl Read, width: u32, height: u32, slot: &Slot) {
    let piped = padded(width) * height as usize * 3 / 2;
    let mut nv12 = vec![0; piped];
    loop {
        if pipe.read_exact(&mut nv12).is_err() {
            return slot.end();
        }
        let at_us = monotonic_us();
        unpad(&mut nv12, width, height);
        nv12 = slot.put(Frame { nv12, at_us });
        // Without its padding it's shorter, and a new buffer is empty.
        nv12.resize(piped, 0);
    }
}

impl Cast {
    fn start(session: Negotiated, width: u32, height: u32) -> Result<Self, String> {
        let remote: &OwnedFd = &session.remote;
        let args = cast_args(portal::REMOTE_FD, session.node_id, width, height);
        let mut command = portal::gst_launch(remote, args);
        crate::sys::ends_with_app(&mut command);
        let mut child = command.spawn().map_err(|e| format!("gst-launch: {e}"))?;
        let slot = Arc::new(Slot::default());
        let started = child.stdout.take().ok_or("no output".to_owned()).and_then(|pipe| {
            let slot = Arc::clone(&slot);
            let read = move || read_pictures(pipe, width, height, &slot);
            std::thread::Builder::new().name("recorder-screen".into()).spawn(read).map_err(|e| e.to_string())
        });
        match started {
            Ok(reader) => Ok(Self { session, child, reader: Some(reader), slot }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
}

impl Source for Cast {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.slot)
    }

    fn allowed(&self) -> bool {
        self.session.alive()
    }
}

impl Drop for Cast {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.session.close();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

// ---- X11 ----

/// The X11 screen, read `fps` times a second.
struct X11 {
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    slot: Arc<Slot>,
}

/// Failed reads in a row before the screen counts as gone (about a second).
const X11_TRIES: u32 = 60;

impl X11 {
    fn start(width: u32, height: u32, fps: u32, pointer: bool) -> Result<Self, String> {
        let slot = Arc::new(Slot::default());
        let stop = Arc::new(AtomicBool::new(false));
        let read = {
            let (slot, stop) = (Arc::clone(&slot), Arc::clone(&stop));
            move || {
                let interval = Duration::from_secs(1) / fps.max(1);
                let (mut bgra, mut before, mut nv12) = (Vec::new(), Vec::new(), Vec::new());
                let mut failed = 0;
                while !stop.load(Ordering::Relaxed) {
                    let began = Instant::now();
                    if pc_mirror::capture_x11(pointer, width, height, &mut bgra) {
                        failed = 0;
                        // A screen that stands still costs only the reading.
                        if bgra != before {
                            let at_us = monotonic_us();
                            bgra_to_nv12(&bgra, width as usize, height as usize, &mut nv12);
                            nv12 = slot.put(Frame { nv12, at_us });
                            std::mem::swap(&mut bgra, &mut before);
                        }
                    } else {
                        failed += 1;
                        if failed > X11_TRIES {
                            break;
                        }
                    }
                    std::thread::sleep(interval.saturating_sub(began.elapsed()));
                }
                slot.end();
            }
        };
        let reader = std::thread::Builder::new()
            .name("recorder-screen".into())
            .spawn(read)
            .map_err(|e| e.to_string())?;
        Ok(Self { stop, reader: Some(reader), slot })
    }
}

impl Source for X11 {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.slot)
    }

    fn allowed(&self) -> bool {
        true
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::ZERO;

    #[test]
    fn the_newest_picture_wins_and_buffers_go_round() {
        let slot = Slot::default();
        assert!(matches!(slot.take(NOW), Taken::Nothing));
        let next = slot.put(Frame { nv12: vec![1; 6], at_us: 1 });
        assert!(next.is_empty(), "none to reuse yet");
        let next = slot.put(Frame { nv12: vec![2; 6], at_us: 2 });
        assert_eq!(next, vec![1; 6], "the one nobody took");
        let Taken::New(frame) = slot.take(NOW) else { panic!("a picture waits") };
        assert_eq!((frame.at_us, frame.nv12.as_slice()), (2, [2u8; 6].as_slice()));
        slot.give_back(frame.nv12);
        assert_eq!(slot.put(Frame::default()), vec![2; 6]);
        slot.end();
        assert!(matches!(slot.take(NOW), Taken::New(_)), "what came before the end still counts");
        assert!(matches!(slot.take(NOW), Taken::Ended));
    }

    #[test]
    fn padding_is_taken_out_of_every_row() {
        // 6 x 4, padded to 8: each row is its number, and 99 is padding.
        let piped: Vec<u8> = (0..6u8).flat_map(|row| [[row; 6].as_slice(), &[99; 2]].concat()).collect();
        let slot = Slot::default();
        read_pictures([piped.as_slice(), &piped[..7]].concat().as_slice(), 6, 4, &slot);
        let Taken::New(frame) = slot.take(NOW) else { panic!("a whole picture came") };
        assert_eq!(frame.nv12.len(), nv12_len(6, 4));
        assert_eq!(frame.nv12, (0..6u8).flat_map(|row| [row; 6]).collect::<Vec<_>>());
        assert!(matches!(slot.take(NOW), Taken::Ended), "half a picture isn't one");
    }

    #[test]
    fn the_screen_is_read_whole_and_unstretched() {
        let args = cast_args(3, 57, 1366, 768).join(" ");
        assert!(args.starts_with("-q pipewiresrc fd=3 path=57 "), "{args}");
        assert!(args.contains("videoscale add-borders=true"));
        assert!(args.contains("format=NV12,width=1366,height=768,pixel-aspect-ratio=1/1"));
        assert!(args.ends_with("fdsink fd=1"));
    }

    #[test]
    fn every_session_has_names_of_its_own() {
        let names = |ask: PortalAsk| {
            let mut all = ask.names.requests.to_vec();
            all.push(ask.names.session);
            all
        };
        let first = screen_ask(true, "a".into());
        assert_eq!((first.types, first.cursor_mode), (1, 2));
        let second = screen_ask(false, "a".into());
        assert_eq!(second.cursor_mode, 1);
        let mut all = [names(first), names(second)].concat();
        assert!(all.iter().all(|n| n.starts_with("g7link_rec_")), "never the phone's `g7link_sc_`");
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 8);
    }
}
