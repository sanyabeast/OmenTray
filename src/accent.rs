//! The accent colour chosen in Windows.

use eframe::egui::{Color32, Context, Rgba, Ui};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

const USUAL: Color32 = Color32::from_rgb(0, 120, 215);

fn from_windows() -> Option<Color32> {
    let (mut value, mut size) = (0u32, 4u32);
    let key = w!(r"Software\Microsoft\Windows\DWM");
    let data = Some((&raw mut value).cast());
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("AccentColor"), RRF_RT_REG_DWORD, None, data, Some(&mut size)) }.ok().ok()?;
    let [r, g, b, _] = value.to_le_bytes();
    Some(Color32::from_rgb(r, g, b))
}

pub fn luminance(color: Color32) -> f32 {
    let c = Rgba::from(color);
    0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
}

/// The same hue, at least this bright, so that it can be seen on the dark background.
fn lighten(color: Color32, least: f32) -> Color32 {
    let dark = luminance(color);
    if dark >= least {
        return color;
    }
    let (c, white) = (Rgba::from(color), (least - dark) / (1.0 - dark));
    let mix = |v: f32| v + (1.0 - v) * white;
    Rgba::from_rgb(mix(c.r()), mix(c.g()), mix(c.b())).into()
}

/// Reads the colour again and puts it into the style, if it has changed.
pub fn refresh(ctx: &Context) {
    let color = from_windows().unwrap_or(USUAL);
    let (fill, line) = (lighten(color, 0.05), lighten(color, 0.25));
    if ctx.global_style().visuals.selection.bg_fill != fill {
        ctx.all_styles_mut(|s| {
            s.visuals.selection.bg_fill = fill;
            s.visuals.hyperlink_color = line;
        });
    }
}

/// For the tray icon, which has to be seen on the taskbar.
pub fn bright() -> Color32 {
    lighten(from_windows().unwrap_or(USUAL), 0.25)
}

/// For areas with text on them.
pub fn fill(ui: &Ui) -> Color32 {
    ui.visuals().selection.bg_fill
}

/// For lines and text on the background.
pub fn line(ui: &Ui) -> Color32 {
    ui.visuals().hyperlink_color
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_colours_become_visible() {
        for color in [Color32::BLACK, Color32::from_rgb(0x74, 0x4D, 0xA9), Color32::from_rgb(0, 0, 120)] {
            assert!((luminance(lighten(color, 0.25)) - 0.25).abs() < 0.02);
        }
        assert_eq!(lighten(Color32::YELLOW, 0.25), Color32::YELLOW);
    }
}
