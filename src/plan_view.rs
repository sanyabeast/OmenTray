//! The Plans tab: what to switch to when plugged in and on battery.

use crate::accent;
use crate::control::Mode;
use crate::plan::{HERTZ, Plan, Plans, PowerMode, Turbo};
use crate::panel::{self, LINE, QUIET, button, small};
use eframe::egui::{self, vec2};

/// Returns the column that the user has changed. `online` is the present power source, if known.
pub fn show(ui: &mut egui::Ui, plans: &mut Plans, online: Option<bool>, brightness: Option<u8>) -> Option<bool> {
    let mut changed = None;
    let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
    ui.horizontal_top(|ui| {
        for (source, title) in [(true, "Plugged in"), (false, "On battery")] {
            let now = online == Some(source);
            let color = if now { accent::line(ui) } else { QUIET };
            let caption = small(&if now { format!("{title}, now") } else { title.into() }, color);
            ui.allocate_ui(vec2(width, 0.0), |ui| {
                panel::section(ui, caption, if now { color } else { LINE }, |ui| {
                    if column(ui, plans.of_mut(source), brightness.unwrap_or(50)) {
                        changed = Some(source);
                    }
                });
            });
        }
    });
    panel::note(ui, "Set when the laptop is plugged in or unplugged, then free to change by hand.");
    panel::note(ui, "Turbo Boost and brightness are written to the Windows power plan.");
    changed
}

fn column(ui: &mut egui::Ui, plan: &mut Plan, brightness: u8) -> bool {
    let modes = [Mode::Auto, Mode::Quiet, Mode::Cool, Mode::Custom];
    let mut changed = choice(ui, "Fans", &mut plan.mode, &modes, Mode::name);
    changed |= choice(ui, "Windows power mode", &mut plan.power_mode, &PowerMode::ALL, PowerMode::name);
    changed |= choice(ui, "Turbo Boost", &mut plan.turbo, &Turbo::ALL, Turbo::name);
    changed |= choice(ui, "Refresh rate", &mut plan.hertz, &HERTZ, |h| if h == 60 { "60 Hz" } else { "165 Hz" });

    ui.label(small("Brightness", QUIET));
    ui.horizontal(|ui| {
        if button(ui, "Keep", plan.brightness.is_none(), QUIET) && plan.brightness.is_some() {
            plan.brightness = None;
            changed = true;
        }
        let mut value = plan.brightness.unwrap_or(brightness);
        ui.spacing_mut().slider_width = (ui.available_width() - 62.0).max(60.0);
        let ink = if plan.brightness.is_some() { LINE } else { QUIET };
        ui.visuals_mut().override_text_color = Some(ink);
        let slider = egui::Slider::new(&mut value, 0..=100).step_by(5.0).suffix(" %").trailing_fill(true);
        let response = ui.add(slider);
        if response.changed() {
            plan.brightness = Some(value);
        }
        // Not at every step of a drag
        changed |= response.drag_stopped() || (response.changed() && !response.dragged());
    });
    changed
}

fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui, title: &str, value: &mut Option<T>, all: &[T], name: fn(T) -> &'static str,
) -> bool {
    let old = *value;
    ui.label(small(title, QUIET));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if button(ui, "Keep", value.is_none(), QUIET) {
            *value = None;
        }
        for &item in all {
            if button(ui, name(item), *value == Some(item), accent::fill(ui)) {
                *value = Some(item);
            }
        }
    });
    ui.add_space(4.0);
    *value != old
}
