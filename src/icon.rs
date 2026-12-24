//! Tray icon: a rhombus coloured by mode, with a yellow dot for GPU boost; pale while Stealth is on.

use crate::accent;
use crate::control::Mode;
use crate::palette;
use crate::panel::LINE;
use eframe::egui::Color32;

pub const SIZE: usize = 32;

/// Opacity of each pixel, made by scripts/make_icon.py.
static SHAPE: &[u8; SIZE * SIZE] = include_bytes!("../assets/icon-mask-32.bin");

/// Centre (the same for x and y) and radius of the dot.
const DOT: (f32, f32) = (25.0, 6.5);

fn color(mode: Mode) -> Color32 {
    match mode {
        Mode::Auto => LINE,
        Mode::Quiet => palette::BLUE,
        Mode::Cool => palette::GREEN,
        Mode::Max => palette::RED,
        Mode::Custom => accent::bright(), // the user's own curves, the user's own colour
    }
}

/// Top-down BGRA pixels.
pub fn draw(mode: Mode, boost: bool, pale: bool) -> Vec<u8> {
    let strength = if pale { 0.45 } else { 1.0 };
    let [r, g, b, _] = color(mode).to_array();
    let [dot_r, dot_g, dot_b, _] = palette::YELLOW.to_array();
    let mut out = Vec::with_capacity(SIZE * SIZE * 4);
    for (i, &alpha) in SHAPE.iter().enumerate() {
        let distance = ((i % SIZE) as f32 - DOT.0).hypot((i / SIZE) as f32 - DOT.0);
        // Coverage of a circle, one pixel of smoothing at its edge
        let circle = |radius: f32| (radius - distance + 0.5).clamp(0.0, 1.0);
        let dot = if boost { circle(DOT.1) } else { 0.0 };
        if dot > 0.0 {
            out.extend([dot_b, dot_g, dot_r, (dot * 255.0) as u8]);
        } else {
            let gap = if boost { circle(DOT.1 + 1.5) } else { 0.0 }; // keeps the dot apart from the rhombus
            out.extend([b, g, r, (alpha as f32 * (1.0 - gap) * strength) as u8]);
        }
    }
    out
}
