// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing on the screen while it's recorded. The app's own window over the
//! screen is drawn on, so what's drawn is in the video like all else there.

use std::sync::Arc;

use crate::sys::picture::Area;

/// How many colours there are.
pub(crate) const COLORS: u8 = 5;

/// Where what's recorded is on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ground {
    pub(crate) area: Area,
    /// In the screen's own pixels, which X11 counts in. Otherwise in the
    /// desktop's, which may be larger.
    pub(crate) pixels: bool,
}

/// What the screen is drawn on with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pen {
    /// A window through which the screen is seen.
    Glass,
    /// One with a picture of the screen.
    Paper,
}

impl Pen {
    /// The one that works here.
    pub(super) fn here(wayland: bool) -> Self {
        let glass = match wayland {
            true => shows_behind(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()),
            false => crate::sys::x11_screen::is_composited(),
        };
        if glass { Pen::Glass } else { Pen::Paper }
    }
}

/// A picture of what's recorded.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Behind {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) nv12: Vec<u8>,
}

/// What the user draws on now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Drawing {
    Glass,
    /// There may be none, and then it's black.
    Paper(Option<Arc<Behind>>),
}

/// Whether the desktops named (as in `XDG_CURRENT_DESKTOP`) are known to show
/// what's behind a window that fills the screen. Others put black there, or
/// move the windows aside.
fn shows_behind(desktops: &str) -> bool {
    const KNOWN: [&str; 6] = ["gnome", "kde", "unity", "pantheon", "cinnamon", "x-cinnamon"];
    desktops.split(':').any(|name| KNOWN.contains(&name.to_ascii_lowercase().as_str()))
}

/// Where a part of a stream is on the desktop, when the stream shows a
/// monitor `at` it.
pub(super) fn part_of(at: Area, stream: (u32, u32), part: Option<Area>) -> Area {
    let Some(part) = part.filter(|_| stream.0 > 0 && stream.1 > 0) else { return at };
    let along = |n: u32, own: u32, all: u32| (u64::from(n) * u64::from(own) / u64::from(all)) as u32;
    at.part(Area {
        x: along(part.x, at.width, stream.0),
        y: along(part.y, at.height, stream.1),
        width: along(part.width, at.width, stream.0),
        height: along(part.height, at.height, stream.1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_nobody_knows_gets_a_picture_behind() {
        for known in ["GNOME", "ubuntu:GNOME", "KDE", "X-Cinnamon", "Budgie:GNOME"] {
            assert!(shows_behind(known), "{known}");
        }
        for other in ["", "sway", "niri", "Hyprland", "COSMIC", "wlroots:labwc"] {
            assert!(!shows_behind(other), "{other}");
        }
    }

    #[test]
    fn a_part_is_found_on_a_scaled_monitor() {
        let area = |x, y, width, height| Area { x, y, width, height };
        // The second monitor, at twice the size.
        let at = area(1920, 0, 1920, 1080);
        assert_eq!(part_of(at, (3840, 2160), None), at);
        let part = area(100, 200, 640, 480);
        assert_eq!(part_of(at, (3840, 2160), Some(part)), area(1970, 100, 320, 240));
        assert_eq!(part_of(at, (0, 0), Some(part)), at);
    }
}
