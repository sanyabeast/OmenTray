//! The window: fan curve editor and live charts, and the tabs from `power_view`, `plan_view` and `settings_view`.
//! Runs as its own process, started by the tray, and only talks to it over stdin/stdout. It never touches the hardware itself.

use crate::control::{Mode, Status};
use crate::curve::{Chip, Curves, LEVEL, SAFETY_LEVEL, TABLE_MIN, TEMP};
use crate::accent;
use crate::blocks;
use crate::icon;
use crate::link::{FromWindow, ToWindow};
use crate::palette;
use crate::panel::{self, FAINT, INK, LINE, QUIET, font, small};
use crate::plan::Plans;
use crate::plan_view;
use crate::power::History;
use crate::power_view;
use crate::settings::Options;
use crate::scene;
use crate::settings_view;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, vec2};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::HSTRING;

pub(crate) const HEAT: Color32 = palette::ORANGE;
pub(crate) const GPU: Color32 = palette::GREEN;
const FAN: Color32 = palette::BLUE;
/// Warnings and errors, and nothing else.
pub(crate) const WARNING: Color32 = palette::RED;
const HISTORY: Duration = Duration::from_secs(180);
/// An error can be over by the next status, so it stays on screen for a while.
const SHOW_ERROR: Duration = Duration::from_secs(10);

struct Sample {
    at: Instant,
    cpu: Option<f32>,
    gpu: Option<f32>,
    level: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Fans,
    Power,
    Plans,
    Settings,
}

const TITLE: &str = "OmenTray";
const TABS_HEIGHT: f32 = 30.0;

struct Window {
    tab: Tab,
    plans: Plans,
    options: Options,
    settings_view: settings_view::View,
    power: History,
    power_view: power_view::View,
    inbox: Receiver<ToWindow>,
    status: Status,
    /// Changes with every status; moves the picture on the Settings tab.
    beat: bool,
    /// The latest error and when it was last reported.
    error: Option<(String, Instant)>,
    curves: Curves,
    dragged: Option<(Chip, usize)>,
    history: VecDeque<Sample>,
}

fn chip_color(chip: Chip) -> Color32 {
    match chip {
        Chip::Cpu => HEAT,
        Chip::Gpu => GPU,
    }
}

fn picture(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => blocks::RING,
        Mode::Quiet => blocks::MOON,
        Mode::Cool => blocks::FLAKE,
        Mode::Max => blocks::ARROW,
        Mode::Custom => blocks::SLOPE,
    }
}

fn send(message: FromWindow) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", message.encode()).and_then(|_| out.flush());
}

pub fn run() -> Result<(), String> {
    let mut pixels = icon::draw(Mode::Cool, false, false);
    pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2)); // BGRA to RGBA
    let side = icon::SIZE as u32;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([660.0, 660.0])
            .with_min_inner_size([640.0, 600.0])
            .with_icon(egui::IconData { rgba: pixels, width: side, height: side }),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("OmenTray", options, Box::new(|cc| {
        let (tx, inbox) = channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Some(message) = ToWindow::decode(&line) {
                    if matches!(message, ToWindow::Focus) {
                        come_forward();
                    }
                    let _ = tx.send(message);
                    ctx.request_repaint();
                }
            }
            std::process::exit(0); // the tray is gone
        });
        panel::style(&cc.egui_ctx);
        accent::refresh(&cc.egui_ctx);
        Ok(Box::new(Window {
            tab: Tab::Fans, plans: Plans::default(), options: Options::default(), settings_view: Default::default(), power: History::default(), power_view: Default::default(), inbox,
            status: Status::default(), beat: false, error: None,
            curves: Curves::default(), dragged: None, history: VecDeque::new(),
        }))
    }))
    .map_err(|e| e.to_string())
}

/// Not through egui: it leaves such a request undone while the window is minimised.
fn come_forward() {
    let title = HSTRING::from(TITLE);
    let mut found = None;
    unsafe {
        // The tray has a hidden window with the same title, in its own process
        while let Ok(window) = FindWindowExW(None, found, None, &title) {
            let mut owner = 0;
            GetWindowThreadProcessId(window, Some(&mut owner));
            if owner == std::process::id() {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
                return;
            }
            found = Some(window);
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.receive(ui.ctx());
        ui.painter().rect_filled(ui.max_rect(), 0.0, INK);
        egui::Frame::new().inner_margin(16.0).show(ui, |ui| {
            self.controls(ui);
            if let Some((text, _)) = self.error.as_ref().filter(|e| e.1.elapsed() < SHOW_ERROR) {
                ui.label(small(&format!(" {text} "), INK).background_color(WARNING));
            }
            let content = vec2(ui.available_width(), ui.available_height() - TABS_HEIGHT - ui.spacing().item_spacing.y);
            ui.allocate_ui(content, |ui| {
                ui.set_min_height(content.y); // the tabs stay at the bottom
                match self.tab {
                    Tab::Fans => {
                        self.readings(ui);
                        let rest = ui.available_height();
                        self.editor(ui, rest * 0.66);
                        self.chart(ui);
                    }
                    Tab::Power => power_view::show(ui, &mut self.power_view, &self.power, &self.status),
                    Tab::Plans => {
                        let now = self.power.latest();
                        let (online, brightness) = (now.map(|p| p.online), now.and_then(|p| p.brightness));
                        if let Some(source) = plan_view::show(ui, &mut self.plans, online, brightness) {
                            send(FromWindow::Plan(source, *self.plans.of(source)));
                        }
                    }
                    // Longer than a small window: it scrolls, and the tabs stay in sight
                    Tab::Settings => {
                        egui::ScrollArea::vertical().auto_shrink(false).max_height(content.y).show(ui, |ui| {
                            if settings_view::show(ui, &mut self.settings_view, &mut self.options) {
                                send(FromWindow::Options(self.options));
                            }
                            // The picture takes the room that is left in sight, if there is enough
                            let left = vec2(ui.available_width(), content.y - ui.min_rect().height() - ui.spacing().item_spacing.y);
                            let online = self.power.latest().is_some_and(|p| p.online);
                            ui.allocate_ui(left.max(vec2(0.0, 0.0)), |ui| scene::show(ui, &self.status, online, self.beat));
                        });
                    }
                }
            });
            self.tabs(ui);
        });
    }
}

impl Window {
    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.inbox.try_recv() {
            match message {
                ToWindow::Focus => {} // done where it arrives
                ToWindow::Curves(curves) if self.dragged.is_none() => self.curves = curves,
                ToWindow::Curves(_) => {}
                ToWindow::Plans(plans) => self.plans = plans,
                ToWindow::Options(options) => self.options = options,
                ToWindow::Power { age, power } => {
                    let now = Instant::now();
                    self.power.push(now.checked_sub(age).unwrap_or(now), power);
                }
                ToWindow::Status(status) => {
                    let at = Instant::now();
                    self.history.push_back(Sample { at, cpu: status.cpu_heat, gpu: status.gpu_heat, level: status.cpu });
                    while self.history.front().is_some_and(|s| at - s.at > HISTORY) {
                        self.history.pop_front();
                    }
                    if let Some(text) = &status.error {
                        self.error = Some((text.clone(), at));
                    }
                    self.status = status;
                    self.beat = !self.beat;
                    accent::refresh(ctx); // the user may have chosen another colour
                }
            }
        }
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        let tabs = [
            (Tab::Fans, blocks::PINWHEEL, "Fans"),
            (Tab::Power, blocks::BATTERY, "Power"),
            (Tab::Plans, blocks::LIST, "Plans"),
            (Tab::Settings, blocks::GEAR, "Settings"),
        ];
        let chosen = tabs.iter().position(|t| t.0 == self.tab);
        if let Some(i) = panel::switch(ui, &tabs.map(|t| (t.1, t.2)), chosen, ui.available_width(), panel::LINE) {
            self.tab = tabs[i].0;
            self.dragged = None;
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let chosen = Mode::ALL.iter().position(|m| *m == self.status.mode);
            if let Some(i) = panel::switch(ui, &Mode::ALL.map(|m| (picture(m), m.name())), chosen, 420.0, accent::fill(ui)) {
                self.status.mode = Mode::ALL[i]; // shown at once, confirmed by the next status
                send(FromWindow::Mode(Mode::ALL[i]));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let wanted = self.status.boost_wanted;
                let waiting = wanted != self.status.boost;
                let color = if waiting { accent::fill(ui).gamma_multiply(0.5) } else { accent::fill(ui) };
                if panel::switch(ui, &[(blocks::BOLT, "GPU boost")], wanted.then_some(0), 112.0, color).is_some() {
                    self.status.boost_wanted = !wanted;
                    send(FromWindow::Boost(!wanted));
                }
                if waiting {
                    let online = self.power.latest().is_some_and(|p| p.online);
                    ui.label(small(if online { "applying" } else { "waiting" }, QUIET));
                }
            });
        });
    }

    fn readings(&self, ui: &mut egui::Ui) {
        let s = &self.status;
        let temp = |t: Option<u8>| t.map_or("n/a".into(), |t| format!("{t}°C"));
        let width = (ui.available_width() - 24.0) / 4.0;
        ui.horizontal(|ui| {
            let share = |t: Option<u8>| Some(t? as f32 / 100.0);
            let fan = |level: u8| Some(level as f32 / LEVEL.1 as f32);
            let asleep = if s.gpu_asleep { "asleep".into() } else { temp(s.gpu_temp) };
            panel::reading(ui, width, "CPU", &temp(s.cpu_temp), share(s.cpu_temp).or(Some(0.0)));
            panel::reading(ui, width, "GPU", &asleep, share(s.gpu_temp.filter(|_| !s.gpu_asleep)).or(Some(0.0)));
            panel::reading(ui, width, "CPU fan, RPM", &(s.cpu as u32 * 100).to_string(), fan(s.cpu));
            panel::reading(ui, width, "GPU fan, RPM", &(s.gpu as u32 * 100).to_string(), fan(s.gpu));
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui, height: f32) {
        let active = self.status.mode == Mode::Custom;
        let note = match (active, self.status.yielded) {
            _ if self.status.guard => small(" Hot: extra cooling ", INK).background_color(WARNING),
            (true, true) => small(" No CPU temperature: the firmware controls the fans ", INK).background_color(WARNING),
            (true, false) => small("Active", accent::line(ui)),
            _ => small("Used in Custom mode, drag the points", QUIET),
        };
        ui.horizontal(|ui| {
            ui.label(small("Fan curves", QUIET));
            ui.label(small("CPU", HEAT));
            ui.label(small("GPU", GPU));
            ui.label(note);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let reset = egui::Label::new(small("Reset", LINE).underline()).selectable(false).sense(Sense::click());
                if ui.add(reset).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.curves = Curves::default();
                    send(FromWindow::Curves(self.curves.clone()));
                }
            });
        });

        let (response, painter) =
            ui.allocate_painter(vec2(ui.available_width(), (height - 30.0).max(120.0)), Sense::click_and_drag());
        let plot = Plot {
            area: Rect::from_min_max(response.rect.min + vec2(44.0, 1.0), response.rect.max - vec2(0.0, 18.0)),
            x: (TEMP.0 as f32, TEMP.1 as f32),
            y: (LEVEL.0 as f32, LEVEL.1 as f32 + 2.0),
        };

        for t in (TEMP.0..=TEMP.1).step_by(10) {
            let x = plot.at(t as f32, 0.0).x;
            painter.vline(x, plot.area.y_range(), Stroke::new(1.0, FAINT));
            let at = Pos2::new(x, plot.area.bottom() + 5.0);
            let align = if t == TEMP.1 { Align2::RIGHT_TOP } else { Align2::CENTER_TOP };
            painter.text(at, align, format!("{t}°"), font(10.0), QUIET);
        }
        for level in (20..=60).step_by(10) {
            let y = plot.at(0.0, level as f32).y;
            painter.hline(plot.area.x_range(), y, Stroke::new(1.0, FAINT));
            let at = Pos2::new(plot.area.left() - 6.0, y);
            painter.text(at, Align2::RIGHT_CENTER, level * 100, font(10.0), QUIET);
        }
        let low = Rect::from_min_max(plot.at(plot.x.0, TABLE_MIN as f32), plot.at(plot.x.1, plot.y.0));
        painter.rect_filled(low, 0.0, Color32::from_white_alpha(8));
        painter.text(
            low.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "below the firmware's range: check the real RPM",
            font(10.0), QUIET,
        );

        // Dragging, with a generous grab distance
        let mut points: Vec<(Chip, usize, Pos2)> = Vec::new();
        for chip in Chip::ALL {
            let of_chip = self.curves.of(chip).points().iter().enumerate();
            points.extend(of_chip.map(|(i, &(t, l))| (chip, i, plot.at(t as f32, l as f32))));
        }
        let nearest = |p: Pos2| {
            points
                .iter()
                .min_by(|a, b| a.2.distance(p).total_cmp(&b.2.distance(p)))
                .filter(|near| near.2.distance(p) < 24.0)
                .map(|&(chip, i, _)| (chip, i))
        };
        if response.drag_started() {
            self.dragged = ui.input(|i| i.pointer.press_origin()).and_then(nearest);
        }
        if let (Some((chip, i)), Some(p)) = (self.dragged, response.interact_pointer_pos()) {
            let (temp, level) = plot.value(p);
            self.curves.of_mut(chip).move_point(i, temp, level);
        }
        if self.dragged.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.dragged = None;
            send(FromWindow::Curves(self.curves.clone()));
        }
        let hovered = self.dragged.or_else(|| response.hover_pos().and_then(nearest));
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }

        // The lines show what will really happen, including the safety level
        let steps = (TEMP.1 - TEMP.0) as usize * 4;
        for chip in Chip::ALL {
            let color = if active { chip_color(chip) } else { chip_color(chip).gamma_multiply(0.55) };
            let line: Vec<Pos2> = (0..=steps)
                .map(|i| TEMP.0 as f32 + i as f32 / 4.0)
                .map(|t| plot.at(t, self.curves.level_at(chip, t)))
                .collect();
            painter.line(line, Stroke::new(2.5, color));
            if self.curves.level_at(chip, chip.safety_temp() - 0.1) < SAFETY_LEVEL - 1.0 {
                let at = plot.at(chip.safety_temp(), SAFETY_LEVEL) + vec2(-8.0, -2.0);
                painter.text(at, Align2::RIGHT_BOTTOM, "safety minimum", font(10.0), QUIET);
            }
            for (i, &(t, l)) in self.curves.of(chip).points().iter().enumerate() {
                let hot = hovered == Some((chip, i));
                let side = if hot { 13.0 } else { 9.0 };
                let square = Rect::from_center_size(plot.at(t as f32, l as f32), vec2(side, side));
                painter.rect_filled(square.expand(2.0), 0.0, INK);
                painter.rect_filled(square, 0.0, color);
            }
            // Where the laptop is now
            if let Some(heat) = self.status.heat(chip) {
                let heat = heat.clamp(plot.x.0, plot.x.1);
                painter.vline(plot.at(heat, 0.0).x, plot.area.y_range(), Stroke::new(1.5, chip_color(chip).gamma_multiply(0.7)));
                let level = (self.status.cpu as f32).clamp(plot.y.0, plot.y.1);
                panel::diamond(&painter, plot.at(heat, level), LINE);
            }
        }
        panel::frame(&painter, plot.area);
        // Last, so nothing covers it
        if let Some((chip, i)) = hovered {
            let (t, l) = self.curves.of(chip).points()[i];
            let p = plot.at(t as f32, l as f32);
            let above = p.y - plot.area.top() > 30.0;
            let (offset, anchor) = if above { (-12.0, Align2::CENTER_BOTTOM) } else { (12.0, Align2::CENTER_TOP) };
            let x = p.x.clamp(plot.area.left() + 45.0, plot.area.right() - 45.0);
            let text = format!("{t}°  {} RPM", l as u32 * 100);
            painter.text(Pos2::new(x, p.y + offset), anchor, text, font(12.0), LINE);
        }
    }

    fn chart(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(small("Last 3 minutes", QUIET));
            ui.label(small("CPU", HEAT));
            ui.label(small("GPU", GPU));
            ui.label(small("fan", FAN));
        });
        let (response, painter) =
            ui.allocate_painter(vec2(ui.available_width(), ui.available_height().max(70.0)), Sense::hover());
        let area = Rect::from_min_max(response.rect.min + vec2(44.0, 1.0), response.rect.max - vec2(44.0, 6.0));
        let seconds = (-HISTORY.as_secs_f32(), 0.0);
        let heat = Plot { area, x: seconds, y: (40.0, 100.0) };
        let fan = Plot { area, x: seconds, y: (0.0, 60.0) };
        for step in 0..=2 {
            let y = heat.at(0.0, 40.0 + step as f32 * 30.0).y;
            painter.hline(area.x_range(), y, Stroke::new(1.0, FAINT));
            let font = font(10.0);
            let (left, right) = match step {
                0 => (Align2::RIGHT_BOTTOM, Align2::LEFT_BOTTOM),
                1 => (Align2::RIGHT_CENTER, Align2::LEFT_CENTER),
                _ => (Align2::RIGHT_TOP, Align2::LEFT_TOP),
            };
            painter.text(
                Pos2::new(area.left() - 6.0, y), left, format!("{}°", 40 + step * 30), font.clone(), QUIET,
            );
            painter.text(Pos2::new(area.right() + 6.0, y), right, step * 3000, font, FAN);
        }
        let now = Instant::now();
        let age = |s: &Sample| (-(now - s.at).as_secs_f32()).max(seconds.0);
        let fans: Vec<Pos2> = self.history.iter().map(|s| fan.at(age(s), (s.level as f32).min(60.0))).collect();
        panel::area(&painter, &fans, area.bottom(), FAN.gamma_multiply(0.18));
        painter.line(fans, Stroke::new(1.0, FAN));
        for chip in Chip::ALL {
            let value = |s: &Sample| if chip == Chip::Cpu { s.cpu } else { s.gpu };
            // Separate pieces, so there is no line across the time the GPU slept
            let samples: Vec<&Sample> = self.history.iter().collect();
            for piece in samples.split(|s| value(s).is_none()) {
                let line = piece
                    .iter()
                    .filter_map(|s| value(s).map(|h| heat.at(age(s), h.clamp(40.0, 100.0))))
                    .collect();
                painter.line(line, Stroke::new(1.5, chip_color(chip)));
            }
        }
        panel::frame(&painter, area);
    }
}

/// Maps values to screen positions inside `area`.
pub(crate) struct Plot {
    pub area: Rect,
    pub x: (f32, f32),
    pub y: (f32, f32),
}

impl Plot {
    pub fn at(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(
            self.area.left() + (x - self.x.0) / (self.x.1 - self.x.0) * self.area.width(),
            self.area.bottom() - (y - self.y.0) / (self.y.1 - self.y.0) * self.area.height(),
        )
    }

    fn value(&self, p: Pos2) -> (f32, f32) {
        (
            self.x.0 + (p.x - self.area.left()) / self.area.width() * (self.x.1 - self.x.0),
            self.y.0 + (self.area.bottom() - p.y) / self.area.height() * (self.y.1 - self.y.0),
        )
    }
}
