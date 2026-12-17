//! Colours in the spirit of the Apple II, from the striped Apple logo of 1977. They mean data and modes; what is
//! chosen has the accent colour of Windows instead.

use eframe::egui::Color32;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const GREEN: Color32 = rgb(0x61, 0xBB, 0x46);
pub const YELLOW: Color32 = rgb(0xFD, 0xB8, 0x27);
pub const ORANGE: Color32 = rgb(0xF5, 0x82, 0x1F);
pub const RED: Color32 = rgb(0xE0, 0x3A, 0x3E);
pub const BLUE: Color32 = rgb(0x00, 0x9D, 0xDC);
// Shades of orange for the parts of the CPU
pub const DARK_ORANGE: Color32 = rgb(0xA0, 0x55, 0x14);
pub const DARKER_ORANGE: Color32 = rgb(0x66, 0x36, 0x0D);
