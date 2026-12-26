// SPDX-License-Identifier: GPL-3.0-or-later
//! A picture of the screen where the desktop left it, before anything copies it.

/// Which byte of a pixel is red, green and blue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Order {
    #[default]
    Bgrx,
    Rgbx,
    Xrgb,
    Xbgr,
}

impl Order {
    /// Where red, green and blue are.
    pub(crate) fn places(self) -> [usize; 3] {
        match self {
            Order::Bgrx => [2, 1, 0],
            Order::Rgbx => [0, 1, 2],
            Order::Xrgb => [1, 2, 3],
            Order::Xbgr => [3, 2, 1],
        }
    }
}

/// A part of a picture, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Area {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Area {
    pub(crate) fn whole(width: u32, height: u32) -> Self {
        Self { x: 0, y: 0, width, height }
    }

    /// A part of this one, in the pixels of what this one is a part of.
    pub(crate) fn part(self, part: Self) -> Self {
        let (x, y) = (self.x.saturating_add(part.x), self.y.saturating_add(part.y));
        Self { x, y, ..part }
    }

    /// The part of `self` that's inside `outer`, if any is.
    pub(crate) fn within(self, outer: Self) -> Option<Self> {
        let (x, y) = (self.x.max(outer.x), self.y.max(outer.y));
        let width = self.x.saturating_add(self.width).min(outer.x + outer.width).checked_sub(x)?;
        let height = self.y.saturating_add(self.height).min(outer.y + outer.height).checked_sub(y)?;
        (width > 0 && height > 0).then_some(Self { x, y, width, height })
    }
}

/// Four bytes a pixel, in rows of `stride` bytes from the top.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Picture<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) stride: usize,
    pub(crate) order: Order,
    /// The part that was asked for: all of a screen, or where a window is.
    pub(crate) shown: Area,
    /// When it was drawn, on the monotonic clock in microseconds.
    pub(crate) at_us: u64,
}

impl Picture<'_> {
    /// Whether all of `area` is in it.
    pub(crate) fn holds(&self, area: Area) -> bool {
        let row = (area.x as usize + area.width as usize) * 4;
        let rows = area.y as usize + area.height as usize;
        area.width > 0
            && area.height > 0
            && row <= self.stride
            && self.stride * (rows - 1) + row <= self.bytes.len()
    }
}

/// A copy of what a picture shows, to keep.
#[derive(Debug, Clone, Default)]
pub(crate) struct Still {
    bytes: Vec<u8>,
    order: Order,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) at_us: u64,
}

impl Still {
    pub(crate) fn of(picture: &Picture<'_>) -> Option<Self> {
        let Area { x, y, width, height } = picture.shown;
        if !picture.holds(picture.shown) {
            return None;
        }
        let rows = picture.bytes[y as usize * picture.stride..].chunks(picture.stride);
        let row = x as usize * 4..(x as usize + width as usize) * 4;
        let bytes = rows.take(height as usize).flat_map(|r| &r[row.clone()]).copied().collect();
        Some(Self { bytes, order: picture.order, width, height, at_us: picture.at_us })
    }

    /// Makes it another picture, for the caller to draw in full: its rows
    /// have no gap.
    pub(crate) fn renew(&mut self, width: u32, height: u32, order: Order, at_us: u64) -> &mut [u8] {
        self.bytes.resize(width as usize * height as usize * 4, 0);
        (self.width, self.height, self.order, self.at_us) = (width, height, order, at_us);
        &mut self.bytes
    }

    /// Its rows without a gap, blue first.
    pub(crate) fn bgrx(&self) -> std::borrow::Cow<'_, [u8]> {
        if self.order == Order::Bgrx {
            return self.bytes.as_slice().into();
        }
        let [red, green, blue] = self.order.places();
        self.bytes.as_chunks::<4>().0.iter().flat_map(|p| [p[blue], p[green], p[red], 255]).collect()
    }

    pub(crate) fn picture(&self) -> Picture<'_> {
        Picture {
            bytes: &self.bytes,
            stride: self.width as usize * 4,
            order: self.order,
            shown: Area::whole(self.width, self.height),
            at_us: self.at_us,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_stays_inside_the_picture() {
        let area = |x, y, width, height| Area { x, y, width, height };
        let window = area(100, 50, 300, 200);
        assert_eq!(area(120, 60, 50, 50).within(window), Some(area(120, 60, 50, 50)));
        assert_eq!(area(0, 0, 150, 1000).within(window), Some(area(100, 50, 50, 200)));
        assert_eq!(area(390, 240, u32::MAX, u32::MAX).within(window), Some(area(390, 240, 10, 10)));
        assert_eq!(area(400, 60, 5, 5).within(window), None, "beside it");
        assert_eq!(area(0, 0, 10, 10).within(window), None);
        assert_eq!(window.part(area(20, 10, 50, 50)), area(120, 60, 50, 50));

        let picture =
            |bytes| Picture { bytes, stride: 24, order: Order::Bgrx, shown: Area::whole(5, 3), at_us: 0 };
        let bytes = [0; 24 * 2 + 20];
        assert!(picture(&bytes).holds(area(0, 0, 5, 3)));
        assert!(!picture(&bytes).holds(area(0, 0, 6, 3)), "the last row ends before");
        assert!(!picture(&bytes).holds(area(3, 0, 4, 1)));
        assert!(!picture(&bytes).holds(area(0, 0, 0, 3)));
    }

    #[test]
    fn a_still_is_only_what_was_shown() {
        // 6 x 4, padded to 7 pixels: each byte is its row and its column.
        let bytes: Vec<u8> = (0..4u8).flat_map(|y| (0..28u8).map(move |x| y * 32 + x)).collect();
        let shown = Area { x: 1, y: 2, width: 2, height: 2 };
        let picture = Picture { bytes: &bytes, stride: 28, order: Order::Rgbx, shown, at_us: 5 };
        let still = Still::of(&picture).expect("all of it is there");
        let copy = still.picture();
        assert_eq!((copy.order, copy.at_us, copy.shown, copy.stride), (Order::Rgbx, 5, Area::whole(2, 2), 8));
        assert_eq!(copy.bytes, [68, 69, 70, 71, 72, 73, 74, 75, 100, 101, 102, 103, 104, 105, 106, 107]);
        assert_eq!(still.bgrx()[..8], [70, 69, 68, 255, 74, 73, 72, 255]);
        assert!(Still::of(&Picture { shown: Area::whole(8, 2), ..picture }).is_none());
    }
}
