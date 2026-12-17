//! A picture of the laptop at the bottom of the Settings tab. It shows the real state: power cable, GPU asleep or
//! awake, heat and fans. It moves only when new data comes, so it costs nothing extra.

use crate::accent;
use crate::blocks::{self, draw};
use crate::control::Status;
use crate::curve::Chip;
use crate::panel::{FAINT, LINE, QUIET, font};
use crate::window::{GPU, HEAT};
use eframe::egui::{self, Align2, Pos2, Sense, vec2};

const CELL: f32 = 10.0;
const SIZE: egui::Vec2 = vec2(50.0 * CELL, 12.0 * CELL);

const LID: &str = "\
▛▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▜
▌                  ▐
▌                  ▐
▌                  ▐
▌                  ▐
▌                  ▐
▙▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▟";
const BASE: &str = "\
◢██████████████████████◣
▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀";
const KEYS: &str = "▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒";
const CHIP: &str = "\
▗▄▄▄▖
▐███▌
▝▀▀▀▘";
const BLADES: [&str; 2] = ["▚▞\n▞▚", "▟▙\n▜▛"];

/// `beat` changes with every new status.
pub fn show(ui: &mut egui::Ui, status: &Status, online: bool, beat: bool) {
    let room = ui.available_size();
    if room.x < SIZE.x || room.y < SIZE.y + 10.0 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
    let corner = rect.center() - SIZE / 2.0;
    let at = |x: f32, y: f32| Pos2::new(corner.x + x * CELL, corner.y + y * CELL);
    let painter = ui.painter();

    // Warm air: the hotter, the denser
    let heat = Chip::ALL.iter().filter_map(|c| status.heat(*c)).fold(0.0, f32::max);
    let air = match heat {
        h if h >= 80.0 => "▓ ▓ ▓ ▓ ▓ ▓",
        h if h >= 65.0 => "▒ ▒ ▒ ▒ ▒ ▒",
        h if h >= 50.0 => "░ ░ ░ ░ ░ ░",
        _ => "",
    };
    let shift = if beat { 1.0 } else { 0.0 };
    draw(painter, at(12.0 + shift, 0.0), CELL, air, HEAT);
    draw(painter, at(13.0 - shift, 1.0), CELL, air, HEAT);

    draw(painter, at(8.0, 3.0), CELL, LID, LINE);
    draw(painter, at(6.0, 10.0), CELL, BASE, LINE);
    draw(painter, at(9.0, 10.0), CELL, KEYS, FAINT);
    draw(painter, at(11.0, 4.5), CELL * 1.5, blocks::RHOMBUS, accent::line(ui));
    if status.gpu_asleep {
        draw(painter, at(17.0, 5.0), CELL, CHIP, FAINT);
        for (i, size) in [11.0, 13.0, 15.0].into_iter().enumerate() {
            let place = at(22.6 + 1.2 * i as f32, 6.4 - 0.9 * i as f32 - shift * 0.3);
            painter.text(place, Align2::CENTER_CENTER, "Z", font(size), QUIET);
        }
    } else {
        draw(painter, at(17.0, 5.0), CELL, CHIP, GPU);
    }
    if online {
        draw(painter, at(0.0, 11.0), CELL, "▐█▄▄▄▄", accent::line(ui));
    }

    for (level, y) in [(status.cpu, 3.0), (status.gpu, 7.5)] {
        let blades = BLADES[(beat && level > 0) as usize];
        draw(painter, at(35.0, y), CELL * 1.75, blades, if level > 0 { LINE } else { FAINT });
        let text = format!("{} RPM", level as u32 * 100);
        painter.text(at(39.5, y + 1.75), Align2::LEFT_CENTER, text, font(13.0), QUIET);
    }
}
