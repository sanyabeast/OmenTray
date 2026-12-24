//! The Plans tab: what to switch to when plugged in and on battery.

use crate::accent;
use crate::control::Mode;
use crate::plan::{CPU_LIMIT, HERTZ, Plan, Plans, PowerMode, Turbo};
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
    panel::note(ui, "Turbo Boost, CPU limit and brightness are written to the Windows power plan.");
    changed
}

fn column(ui: &mut egui::Ui, plan: &mut Plan, brightness: u8) -> bool {
    let modes = [Mode::Auto, Mode::Quiet, Mode::Cool, Mode::Custom];
    let mut changed = choice(ui, "Fans", &mut plan.mode, &modes, Mode::name);
    changed |= choice(ui, "Windows power mode", &mut plan.power_mode, &PowerMode::ALL, PowerMode::name);
    changed |= choice(ui, "Turbo Boost", &mut plan.turbo, &Turbo::ALL, Turbo::name);

    let highest = *CPU_LIMIT.end();
    let limit = plan.cpu_limit.filter(|l| *l > 0);
    // Without Turbo Boost the CPU stays at its base frequency, the lowest limit here
    ui.add_enabled_ui(plan.turbo != Some(Turbo::Off), |ui| {
        let ghz = |mhz: f64| format!("{:.1} GHz", mhz / 1000.0);
        let moved = slider(ui, "CPU limit", "No limit", limit, highest, CPU_LIMIT, 100.0, ghz);
        if let Some((value, done)) = moved {
            plan.cpu_limit = Some(value.unwrap_or(0));
            changed |= done;
        }
    });
    ui.add_space(4.0);
    changed |= choice(ui, "Refresh rate", &mut plan.hertz, &HERTZ, |h| if h == 60 { "60 Hz" } else { "165 Hz" });

    let percent = |value: f64| format!("{value:.0} %");
    let now = plan.brightness.map(u32::from);
    if let Some((value, done)) = slider(ui, "Brightness", "Keep", now, brightness.into(), 0..=100, 5.0, percent) {
        plan.brightness = value.map(|b| b as u8);
        changed |= done;
    }
    changed
}

/// A button for "not set" and a slider. Returns the new value, and whether it is final: not at every step of a drag.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    ui: &mut egui::Ui, title: &str, unset: &str, value: Option<u32>, otherwise: u32,
    range: std::ops::RangeInclusive<u32>, step: f64, text: impl Fn(f64) -> String + 'static,
) -> Option<(Option<u32>, bool)> {
    ui.label(small(title, QUIET));
    ui.horizontal(|ui| {
        if button(ui, unset, value.is_none(), QUIET) && value.is_some() {
            return Some((None, true));
        }
        let mut number = value.unwrap_or(otherwise);
        // The longest text in the pixel font, and the frame around it
        let box_width = 22.0 + 8.5 * text(*range.end() as f64).len() as f32;
        ui.spacing_mut().slider_width = (ui.available_width() - box_width).max(60.0);
        ui.visuals_mut().override_text_color = Some(if value.is_some() { LINE } else { QUIET });
        let slider = egui::Slider::new(&mut number, range).step_by(step).trailing_fill(true);
        let response = ui.add(slider.custom_formatter(move |n, _| text(n)));
        let done = response.drag_stopped() || (response.changed() && !response.dragged());
        if response.changed() {
            Some((Some(number), done))
        } else {
            done.then_some((value, true))
        }
    })
    .inner
}

pub fn choice<T: Copy + PartialEq>(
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
