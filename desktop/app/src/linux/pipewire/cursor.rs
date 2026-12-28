// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer, which a desktop can send beside the picture instead of in it.

use std::sync::Arc;

use super::{alpha, order};
use crate::sys::pointer::{Arrow, Point};

/// `SPA_META_Cursor`
pub(super) const META_CURSOR: u32 = 5;
/// `spa_meta_cursor`: a number, flags, where it is, the pixel that points, and
/// where its picture begins.
const HEAD: usize = 28;
/// `spa_meta_bitmap`: a format, a size, a row's length, and where the pixels
/// begin.
const BITMAP: usize = 20;
/// The largest one that's of use.
const MOST: u32 = 1024;

/// Room for a picture with this many pixels a side.
pub(super) const fn room(side: usize) -> i32 {
    (HEAD + BITMAP + side * side * 4) as i32
}

/// The pointer as it was told last.
#[derive(Debug, Default)]
pub(super) struct Cursor {
    /// `None` while it's somewhere else.
    at: Option<(i32, i32)>,
    arrow: Arc<Arrow>,
    /// The desktop tells about it.
    pub(super) told: bool,
    /// Nobody asked since it changed.
    news: bool,
    /// Whoever waits for a picture is to look at the pointer.
    pub(super) wakes: bool,
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().map(|b| u32::from_ne_bytes(*b))
}

fn whole(bytes: &[u8], at: usize) -> Option<i32> {
    number(bytes, at).map(u32::cast_signed)
}

/// What it looks like, by the `spa_meta_bitmap` in `meta`. Nothing at all is
/// also a look. `None` for one that can't be read.
fn arrow(meta: &[u8], hot: (i32, i32)) -> Option<Arrow> {
    let from = number(meta, 24)? as usize;
    let bitmap = meta.get(from..)?;
    let (width, height) = (number(bitmap, 4)?, number(bitmap, 8)?);
    let (stride, first) = (whole(bitmap, 12)?, number(bitmap, 16)? as usize);
    if first == 0 || width == 0 || height == 0 {
        return Some(Arrow::default());
    }
    if width > MOST || height > MOST {
        return None;
    }
    let format = number(bitmap, 0)?;
    let ([red, green, blue], solid) = (order(format)?.places(), alpha(format)?);
    let (width, height) = (width as usize, height as usize);
    let stride = usize::try_from(stride).ok().filter(|stride| *stride >= width * 4)?;
    let rows = (0..height).map(|y| bitmap.get(first + y * stride..)?.get(..width * 4));
    let mut pixels = Vec::with_capacity(width * height);
    for row in rows {
        pixels.extend(row?.as_chunks::<4>().0.iter().map(|p| [red, green, blue, solid].map(|at| p[at])));
    }
    Some(Arrow { width, height, hot, pixels })
}

impl Cursor {
    /// Reads a buffer's `spa_meta_cursor`.
    pub(super) fn read(&mut self, meta: &[u8]) {
        let Some(id) = number(meta, 0).filter(|_| meta.len() >= HEAD) else { return };
        let before = self.at;
        self.told = true;
        self.at = None;
        if id != 0 {
            let read = |at| Some((whole(meta, at)?, whole(meta, at + 4)?));
            self.at = read(8);
            // Its look comes only when it's a new one.
            let is_new = number(meta, 24).is_some_and(|from| from as usize >= HEAD);
            if let Some(arrow) = read(16).filter(|_| is_new).and_then(|hot| arrow(meta, hot))
                && arrow != *self.arrow
            {
                self.arrow = Arc::new(arrow);
                self.news = true;
            }
        }
        self.news |= self.at != before;
        self.wakes |= self.news;
    }

    /// Where it is now, if that changed since the last time.
    pub(super) fn take(&mut self) -> Option<Option<Point>> {
        let point = || self.at.map(|at| Point { at, arrow: Arc::clone(&self.arrow) });
        std::mem::take(&mut self.news).then(point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pointer at 30, 40 that points with its second pixel, 2 x 2 large.
    fn meta(id: u32, from: u32, size: (u32, u32), format: u32, first: u32) -> Vec<u8> {
        let head = [id, 0, 30, 40, 1, 0, from];
        let bitmap = [format, size.0, size.1, 12, first];
        let mut bytes: Vec<u8> = head.into_iter().chain(bitmap).flat_map(u32::to_ne_bytes).collect();
        // A row is one pixel longer than what's seen of it.
        bytes.extend((0..24u8).map(|n| n + 1));
        bytes
    }

    #[test]
    fn it_is_where_the_desktop_says() {
        let mut cursor = Cursor::default();
        assert!(cursor.take().is_none() && !cursor.told);
        cursor.read(&meta(1, 28, (2, 2), 12, 20));
        let point = cursor.take().flatten().expect("it's there");
        assert_eq!((point.at, point.arrow.hot), ((30, 40), (1, 0)));
        assert_eq!((point.arrow.width, point.arrow.height), (2, 2));
        assert_eq!(point.arrow.pixels, [[3, 2, 1, 4], [7, 6, 5, 8], [15, 14, 13, 16], [19, 18, 17, 20]]);
        cursor.read(&meta(1, 28, (2, 2), 12, 20));
        assert!(cursor.take().is_none(), "nothing changed");

        // Without a look it keeps the one it has.
        let mut moved = meta(1, 0, (2, 2), 12, 20);
        moved[8] = 31;
        cursor.read(&moved);
        let next = cursor.take().flatten().expect("it moved");
        assert_eq!((next.at, &next.arrow), ((31, 40), &point.arrow));
        cursor.read(&meta(0, 28, (2, 2), 12, 20));
        assert_eq!(cursor.take(), Some(None), "it's on another screen");
        // An app can hide it.
        for hidden in [meta(1, 28, (0, 0), 12, 20), meta(1, 28, (2, 2), 12, 0)] {
            cursor.read(&meta(1, 28, (2, 2), 11, 20));
            assert_eq!(cursor.take().flatten().expect("there").arrow.pixels[0], [1, 2, 3, 4]);
            cursor.read(&hidden);
            assert_eq!(*cursor.take().flatten().expect("there").arrow, Arrow::default());
        }
    }

    #[test]
    fn what_is_broken_is_left_out() {
        let fine = meta(1, 28, (2, 2), 12, 20);
        let broken = [
            meta(1, 28, (2, 3), 12, 20),
            meta(1, 28, (4, 2), 12, 20),
            meta(1, 28, (2, 2), 99, 20),
            meta(1, 28, (2, 2), 12, u32::MAX),
            meta(1, u32::MAX, (2, 2), 12, 20),
            meta(1, 28, (u32::MAX, u32::MAX), 12, 20),
            meta(1, 28, (2000, 1), 12, 20),
        ];
        for bytes in broken {
            let mut cursor = Cursor::default();
            cursor.read(&bytes);
            let point = cursor.take().flatten().expect("where it is still counts");
            assert_eq!(*point.arrow, Arrow::default());
        }
        for cut in 0..fine.len() {
            Cursor::default().read(&fine[..cut]);
        }
        assert_eq!(room(2) as usize, fine.len() - 8);
    }
}
