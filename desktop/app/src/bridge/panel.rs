// SPDX-License-Identifier: GPL-3.0-or-later
//! Qt's part of the recorder's controls: it paints them, for a window that
//! isn't one of Qt's (see `recorder/floating.rs`).

use crate::recorder::floating::{Brush, Font, Mark, Rect};

use ffi::PanelMark;

#[cxx::bridge]
pub mod ffi {
    /// Something to draw: a text, or else lines, or else a box. Colours are
    /// 0xAARRGGBB, and 0 is none.
    #[derive(Default)]
    struct PanelMark {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        fill: u32,
        line: u32,
        line_width: f32,
        text: String,
        family: String,
        size: f32,
        weight: i32,
        /// x and y of one point after another.
        points: Vec<f32>,
        /// How many of them each line has.
        lines: Vec<u32>,
    }

    unsafe extern "C++" {
        include!("panel_paint.h");

        fn paint_panel(marks: &[PanelMark], width: i32, height: i32, scale: f32) -> Vec<u8>;
        fn panel_text_width(text: &str, family: &str, size: f32, weight: i32) -> f32;
    }
}

pub(super) const BRUSH: Brush = Brush { draw, width };

fn draw(marks: &[Mark], (width, height): (u32, u32), scale: f32) -> Vec<u8> {
    let marks: Vec<PanelMark> = marks.iter().map(PanelMark::from).collect();
    let [Ok(width), Ok(height)] = [width, height].map(i32::try_from) else { return Vec::new() };
    ffi::paint_panel(&marks, width, height, scale)
}

fn width(text: &str, font: &Font) -> f32 {
    ffi::panel_text_width(text, &font.family, font.size, font.weight)
}

impl From<&Mark> for PanelMark {
    fn from(mark: &Mark) -> Self {
        let within = |Rect { x, y, width, height }: Rect| Self { x, y, width, height, ..Self::default() };
        match mark {
            Mark::Box { at, radius, fill, line } => {
                Self { radius: *radius, fill: fill.0, line: line.0, line_width: 1.0, ..within(*at) }
            }
            Mark::Shape { lines, fill, line, width } => Self {
                fill: fill.0,
                line: line.0,
                line_width: *width,
                points: lines.iter().flatten().flat_map(|(x, y)| [*x, *y]).collect(),
                lines: lines.iter().map(|line| u32::try_from(line.len()).unwrap_or(0)).collect(),
                ..Self::default()
            },
            Mark::Text { at, text, font, color } => Self {
                fill: color.0,
                text: text.clone(),
                family: font.family.clone(),
                size: font.size,
                weight: font.weight,
                ..within(*at)
            },
        }
    }
}
