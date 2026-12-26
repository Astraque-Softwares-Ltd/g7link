// SPDX-License-Identifier: GPL-3.0-or-later
//! The portal's stream read by gst-launch, where PipeWire's own library can't
//! be used in this process.

use std::{io::Read, process::Child, sync::Arc, thread::JoinHandle};

use crate::pc_mirror::{
    monotonic_us,
    portal::{self, Negotiated},
};

use super::{Frame, Slot, Source};

pub(super) struct Piped {
    session: Negotiated,
    child: Child,
    reader: Option<JoinHandle<()>>,
    slot: Arc<Slot>,
}
/// gst-launch arguments: stream `node_id` through the portal's PipeWire
/// connection `fd`, whole and unstretched at `width` x `height`, as NV12 to
/// stdout. Scaled before it's converted: that's less to convert.
fn cast_args(fd: i32, node_id: u32, width: u32, height: u32) -> Vec<String> {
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
        nv12 = slot.put(Frame { nv12, at_us, took_us: 0 });
        // Without its padding it's shorter, and a new buffer is empty.
        nv12.resize(piped, 0);
    }
}

impl Piped {
    pub(super) fn start(session: Negotiated, width: u32, height: u32) -> Result<Self, String> {
        let args = cast_args(portal::REMOTE_FD, session.node_id, width, height);
        let mut command = portal::gst_launch(&session.remote, args);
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

impl Source for Piped {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.slot)
    }

    fn allowed(&self) -> bool {
        self.session.alive()
    }
}

impl Drop for Piped {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.session.close();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        super::{Taken, nv12_len},
        *,
    };

    const NOW: Duration = Duration::ZERO;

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
}
