// SPDX-License-Identifier: GPL-3.0-or-later
//! The mouse pointer as a desktop tells it, beside the picture it belongs to.

use std::sync::Arc;

/// What the pointer looks like.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Arrow {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// The pixel that points, from its corner.
    pub(crate) hot: (i32, i32),
    /// Red, green, blue and how solid it is, by which the colours are
    /// multiplied already.
    pub(crate) pixels: Vec<[u8; 4]>,
}

/// Where it is, in the pixels of the picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Point {
    pub(crate) at: (i32, i32),
    pub(crate) arrow: Arc<Arrow>,
}
