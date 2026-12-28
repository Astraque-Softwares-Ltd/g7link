// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <rust/cxx.h>

#include <cstdint>

struct PanelMark;

// Draws a small panel (see `src/recorder/floating.rs`): 32 bits a pixel, blue
// first, the colours multiplied by how solid they are. Any thread.
rust::Vec<uint8_t> paint_panel(rust::Slice<const PanelMark> marks, int32_t width, int32_t height, float scale);
// How wide a text is, in the font of the mark's kind.
float panel_text_width(rust::Str text, rust::Str family, float size, int32_t weight);
