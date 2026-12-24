//! The Settings tab.

use crate::accent;
use crate::calculator_key::{self, TASK_MANAGER};
use crate::control::Mode;
use crate::plan_view::{choice, slider};
use crate::settings::{Middle, Options};
use crate::stealth::Stealth;
use crate::panel::{self, LINE, QUIET, button, small};
use crate::window::WARNING;
use eframe::egui::{self, RichText};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Default,
    TaskManager,
    Command,
}

pub struct View {
    key: Key,
    command: String,
    /// The dialog for a program is open.
    browsing: Option<Receiver<Option<String>>>,
    error: Option<String>,
}

impl Default for View {
    fn default() -> Self {
        let (key, command) = match calculator_key::read() {
            None => (Key::Default, String::new()),
            Some(c) if c == TASK_MANAGER => (Key::TaskManager, String::new()),
            Some(c) => (Key::Command, c),
        };
        Self { key, command, browsing: None, error: None }
    }
}

/// True if the user has changed the options; the calculator key is set right here.
pub fn show(ui: &mut egui::Ui, view: &mut View, options: &mut Options) -> bool {
    let old = *options;
    panel::section(ui, small("Tray icon", QUIET), LINE, |ui| tray_icon(ui, options));
    panel::section(ui, small("Stealth", QUIET), LINE, |ui| stealth(ui, &mut options.stealth));
    panel::section(ui, small("Calculator key", QUIET), LINE, |ui| view.calculator_key(ui));
    panel::section(ui, small("Sleep", QUIET), LINE, |ui| {
        ui.checkbox(&mut options.pointers_off, "The mouse and the touchpad do not wake the laptop");
        panel::note(ui, "They are off while the screen is off, also when it goes dark by itself. Any key wakes it.");
    });
    panel::note(ui, &format!("OmenTray {}, commit {}", env!("CARGO_PKG_VERSION"), env!("COMMIT")));
    *options != old
}

fn tray_icon(ui: &mut egui::Ui, options: &mut Options) {
    ui.checkbox(&mut options.wheel, "The mouse wheel over the icon changes the brightness");
    ui.add_space(4.0);
    ui.label("A click with the middle button switches");
    ui.horizontal_wrapped(|ui| {
        for middle in Middle::ALL {
            if button(ui, middle.name(), options.middle == middle, accent::fill(ui)) {
                options.middle = middle;
            }
        }
    });
    let note = match options.middle {
        Middle::Nothing => "",
        Middle::Boost => "On and off; on battery it waits until the laptop is plugged in.",
        Middle::Auto => "To Auto, and back to the mode before it. Waits while the CPU or the GPU is above 65 °C.",
        Middle::Custom => "To Custom, and back to the mode before it.",
        Middle::NightLight => "On and off. Windows has no official way for this, so an update may break it.",
        Middle::Stealth => "On and off: what it switches is chosen below.",
    };
    panel::note(ui, note);
}

/// What Stealth switches.
fn stealth(ui: &mut egui::Ui, set: &mut Stealth) {
    panel::note(ui, "For a laptop that stays on but should be quiet and dark, at night for example. Switched in the tray menu.");
    ui.add_space(4.0);
    ui.checkbox(&mut set.turbo_off, "Turbo Boost off: the CPU stays cool, so the fans stay slow");
    ui.checkbox(&mut set.night_light, "Night light on");
    ui.add_space(4.0);
    choice(ui, "Fans", &mut set.fans, &[Mode::Auto, Mode::Quiet, Mode::Cool, Mode::Custom], Mode::name);
    let now = set.brightness.map(u32::from);
    if let Some((value, _)) = slider(ui, "Brightness", "Keep", now, 20, 0..=100, 5.0, |v| format!("{v:.0} %")) {
        set.brightness = value.map(|b| b as u8);
    }
    panel::note(ui, "Switching it off, and Exit, put back what it changed and you have not changed since.");
    panel::note(ui, "A change here works the next time Stealth is switched on.");
}

impl View {
    fn calculator_key(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.horizontal(|ui| {
            for (key, name) in [(Key::Default, "Default"), (Key::TaskManager, "Task Manager"), (Key::Command, "Command")] {
                if button(ui, name, self.key == key, accent::fill(ui)) && self.key != key {
                    self.key = key;
                    changed = true;
                }
            }
        });
        if self.key == Key::Command {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 90.0;
                changed |= panel::edit(ui, &mut self.command, width, "a program, a path with spaces in quotes");
                if button(ui, "Browse...", false, QUIET) && self.browsing.is_none() {
                    let (tx, rx) = channel();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(calculator_key::browse());
                        ctx.request_repaint();
                    });
                    self.browsing = Some(rx);
                }
            });
        }
        match self.browsing.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(chosen)) => {
                self.browsing = None;
                if let Some(path) = chosen {
                    (self.key, self.command) = (Key::Command, path);
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.browsing = None,
            _ => {}
        }
        if changed {
            let command = self.command.trim();
            self.error = match self.key {
                Key::Default => calculator_key::write(None),
                Key::TaskManager => calculator_key::write(Some(TASK_MANAGER)),
                Key::Command if command.is_empty() => Ok(()), // the old choice stays until there is a command
                Key::Command => calculator_key::write(Some(command)),
            }
            .err();
        }
        let note = if self.key == Key::Command && self.command.trim().is_empty() {
            "Nothing changes until there is a command."
        } else {
            "Windows runs it, without administrator rights, and also while OmenTray is closed."
        };
        panel::note(ui, note);
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(WARNING));
        }
    }
}
