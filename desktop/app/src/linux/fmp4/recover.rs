// SPDX-License-Identifier: GPL-3.0-or-later
//! Finishes the recordings a crash, a kill or a power cut left behind.

use std::{io, path::Path};

use super::{
    Disk, Finished,
    finalize::{finalize, index},
    no_pictures,
    read::{self, box_at},
};

/// The most boxes looked at in a file that isn't ours.
const MOST_BOXES: usize = 4096;

/// Turns a file left by a crash into an ordinary MP4, with everything up to its
/// last whole fragment. `None` when it already is one. Nothing is removed: a
/// file with no picture in it is an `UnexpectedEof` error, one that isn't ours
/// `InvalidData`, and one still being recorded `WouldBlock`; none is changed.
pub fn recover(path: &Path) -> io::Result<Option<Finished>> {
    let mut file = read::open_file(path, true)?;
    Ok(mend(&mut *file)?.map(|(bytes, end)| Finished::new(path, bytes, end)))
}

/// The recording's size and its length in ticks once it is finished.
pub(super) fn mend(file: &mut dyn Disk) -> io::Result<Option<(u64, u64)>> {
    let size = file.size()?;
    if read::index(file, size)?.is_some() || is_ordinary(file, size)? {
        return Ok(None);
    }
    let recorded = read::fragments(file, size)?;
    if recorded.pictures.samples.is_empty() {
        return Err(no_pictures());
    }
    let end = recorded.pictures.samples.end();
    let index = index(&recorded.pictures, recorded.sound.as_ref(), end)?;
    let behind = kind_at(file, recorded.whole, size)?;
    // An index that was being written is written again in its place. Anything
    // else behind the last whole fragment stays, as part of the `mdat`.
    let at = if behind == Some(*b"moov") { recorded.whole } else { size };
    if behind == Some(*b"moof") {
        // With the index behind it, a torn fragment could pass for a whole one
        // after another crash, so it stops being one first.
        file.write(recorded.whole + 4, b"free")?;
        file.sync_data()?;
    }
    Ok(Some((finalize(file, at, &index)?, end)))
}

/// The kind of the box at `at`, whole or not.
fn kind_at(file: &dyn Disk, at: u64, size: u64) -> io::Result<Option<[u8; 4]>> {
    let mut kind = [0; 4];
    if size - at < 8 {
        return Ok(None);
    }
    file.read(at + 4, &mut kind)?;
    Ok(Some(kind))
}

/// Whether the file, written by us or not, has an index that needs no fragments.
fn is_ordinary(file: &dyn Disk, size: u64) -> io::Result<bool> {
    let mut at = 0;
    for _ in 0..MOST_BOXES {
        let Some(found) = box_at(file, at, size)? else { return Ok(false) };
        if &found.kind == b"moov" {
            return has_no_fragments(file, found.body, found.end);
        }
        at = found.end;
    }
    Ok(false)
}

fn has_no_fragments(file: &dyn Disk, mut at: u64, end: u64) -> io::Result<bool> {
    let mut tracks = 0;
    for _ in 0..MOST_BOXES {
        if at == end {
            return Ok(tracks > 0);
        }
        match box_at(file, at, end)? {
            Some(found) if &found.kind != b"mvex" => {
                tracks += usize::from(&found.kind == b"trak");
                at = found.end;
            }
            _ => return Ok(false),
        }
    }
    Ok(false)
}
