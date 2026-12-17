//! The Power tab of the window: battery, where the energy goes, and the last 15 minutes.

use crate::accent;
use crate::blocks::{self, Density};
use crate::control::Status;
use crate::power::{Flow, HISTORY, History, Power};
use crate::palette;
use crate::panel::{self, FAINT, INK, LINE, QUIET, font, small};
use crate::window::{GPU, HEAT, Plot, WARNING};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, vec2};
use std::time::{Duration, Instant};

// Shades of the CPU's colour for its parts, greys for what is neither chip
const CHIP: Color32 = palette::DARK_ORANGE;
const IGPU: Color32 = palette::DARKER_ORANGE;
const BACKLIGHT: Color32 = Color32::from_rgb(168, 173, 186);
const REST: Color32 = Color32::from_rgb(92, 97, 111);

/// What a click on the time of the averages or of the chart goes through, in seconds; the first one is the default.
const AVERAGES_PLUGGED: [u64; 3] = [10, 60, 120];
/// The battery renews its rate only every 10 to 30 s, so a shorter average means nothing.
const AVERAGES_BATTERY: [u64; 2] = [120, 60];
const SPANS: [u64; 3] = [HISTORY.as_secs(), 300, 60];

/// What the user has clicked; forgotten when the window closes.
#[derive(Default)]
pub struct View {
    average: Option<u64>,
    span: Option<u64>,
}

/// An underlined time that changes to the next choice when clicked.
fn cycle(ui: &mut egui::Ui, chosen: &mut Option<u64>, choices: &[u64]) -> u64 {
    let index = choices.iter().position(|c| Some(*c) == *chosen).unwrap_or(0);
    let text: String = match choices[index] {
        s if s < 60 => format!("{s} s"),
        s => format!("{} min", s / 60),
    };
    let label = egui::Label::new(small(&text, LINE).underline()).selectable(false).sense(Sense::click());
    if ui.add(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *chosen = Some(choices[(index + 1) % choices.len()]);
    }
    choices[index]
}

fn duration(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

pub fn show(ui: &mut egui::Ui, view: &mut View, history: &History, status: &Status) {
    let power = history.latest().copied().unwrap_or_default();
    let averages: &[u64] = if power.online { &AVERAGES_PLUGGED } else { &AVERAGES_BATTERY };
    let average = view.average.filter(|a| averages.contains(a)).unwrap_or(averages[0]);
    let flow = history.flow(Duration::from_secs(average));
    let percent = |p: Option<f32>| p.map_or("n/a".into(), |p| format!("{p:.0} %"));
    let watts = flow.as_ref().and_then(|f| f.battery);
    let resting = watts.is_some_and(|w| w.abs() < 0.5);
    let source = match (power.online, resting) {
        (false, _) => "On battery",
        (true, true) => "Plugged in, idle",
        (true, false) => "Charging",
    };
    let left = match (history.time_left(), watts) {
        (Some(t), _) => duration(t),
        (None, None) => "measuring".into(),
        _ => "-".into(),
    };
    let left_title = if power.online { "Until full".into() } else { format!("Until {} %", power.critical.unwrap_or(0)) };
    let width = (ui.available_width() - 24.0) / 4.0;
    ui.horizontal(|ui| {
        let share = |p: Option<f32>| Some(p? / 100.0);
        panel::reading(ui, width, "Battery", &percent(power.percent()), share(power.percent()));
        panel::reading(ui, width, source, &watts.map_or("measuring".into(), |w| format!("{:.1} W", w.abs())), None);
        panel::reading(ui, width, &left_title, &left, None);
        panel::reading(ui, width, "Battery health", &percent(power.health()), share(power.health()));
    });

    // Where it goes. Plugged in, the battery cannot tell how much the whole laptop takes
    let part = |value: fn(&Flow) -> Option<f32>| flow.as_ref().and_then(value);
    let (cpu, cores, igpu) = (part(|f| f.cpu), part(|f| f.cores), part(|f| f.igpu));
    let gpu = flow.as_ref().map_or(0.0, |f| f.gpu);
    let backlight = part(|f| f.backlight);
    let total = watts.filter(|w| !power.online && *w < 0.0).map(|w| -w);
    let rest = total.map(|t| (t - cpu.unwrap_or(0.0) - gpu - backlight.unwrap_or(0.0)).max(0.0));
    let chip = cpu.map(|c| (c - cores.unwrap_or(0.0) - igpu.unwrap_or(0.0)).max(0.0));
    ui.horizontal(|ui| {
        ui.label(small("Power distribution, average of", QUIET));
        cycle(ui, &mut view.average, averages);
        if !status.gpu_asleep && !power.online {
            let text = small(" The GPU is awake and uses the battery ", INK).background_color(WARNING);
            ui.label(text);
        }
    });
    let gpu_text = if status.gpu_asleep && gpu < 0.5 { "asleep".into() } else { format!("{gpu:.1} W") };
    let text = |w: Option<f32>| w.map_or("n/a".into(), |w| format!("{w:.1} W"));
    let mut parts = vec![
        ("CPU cores", cores.unwrap_or(0.0), text(cores), HEAT, Density::Full),
        ("Rest of the CPU chip", chip.unwrap_or(0.0), text(chip), CHIP, Density::Dark),
        ("Built-in graphics", igpu.unwrap_or(0.0), text(igpu), IGPU, Density::Medium),
        ("NVIDIA GPU", gpu, gpu_text, GPU, Density::Full),
        // Calculated, not measured
        ("Brightness", backlight.unwrap_or(0.0), backlight.map_or("n/a".into(), |w| format!("~{w:.1} W")), BACKLIGHT, Density::Light),
    ];
    if let Some(rest) = rest {
        parts.push(("Everything else", rest, format!("{rest:.1} W"), REST, Density::Light));
    }
    distribution(ui, &parts);
    ui.horizontal(|ui| {
        let hours = |c: Option<u32>| c.map_or("n/a".into(), |c| format!("{:.1}", c as f32 / 1000.0));
        let screen = power.brightness.map_or("n/a".into(), |b| format!("{b} %"));
        let hertz = power.hertz.map_or("n/a".into(), |h| format!("{h} Hz"));
        for (name, value) in [
            ("Screen", format!("{screen} {hertz}")),
            ("Charge", format!("{} of {} Wh", hours(power.charge), hours(power.full))),
            ("New", format!("{} Wh", hours(power.design))),
        ] {
            ui.label(small(name, QUIET));
            ui.label(small(&value, LINE));
            ui.add_space(14.0);
        }
    });
    chart(ui, view, history);
}

/// A bar on a scale in watts, and its parts by name.
fn distribution(ui: &mut egui::Ui, parts: &[(&str, f32, String, Color32, Density)]) {
    const BAR: f32 = 46.0;
    const ROW: f32 = 19.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR + 20.0 + 3.0 * ROW), Sense::hover());
    let painter = ui.painter();
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), BAR));
    let sum: f32 = parts.iter().map(|p| p.1).sum();
    let top = [20.0, 40.0, 80.0, 120.0, 160.0].into_iter().find(|t| sum <= *t).unwrap_or(240.0);
    let mut x = bar.left();
    for (_, value, _, color, density) in parts {
        let end = (x + bar.width() * value / top).min(bar.right());
        let part = Rect::from_min_max(Pos2::new(x, bar.top() + 6.0), Pos2::new(end, bar.bottom() - 6.0));
        blocks::texture(painter, part, *density, *color);
        if part.width() > 46.0 && *density == Density::Full {
            let at = part.left_center() + vec2(8.0, 0.0);
            painter.text(at, Align2::LEFT_CENTER, format!("{value:.0}"), panel::crisp(painter, 15.0), panel::ink_on(*color));
        }
        x = end;
    }
    for i in 0..=8 {
        let x = bar.left() + bar.width() * i as f32 / 8.0;
        if i > 0 && i < 8 {
            painter.vline(x, bar.y_range(), Stroke::new(1.0, LINE.gamma_multiply(0.55)));
        }
        let align = match i { 0 => Align2::LEFT_TOP, 8 => Align2::RIGHT_TOP, _ => Align2::CENTER_TOP };
        let text = format!("{}", top * i as f32 / 8.0) + if i == 8 { " W" } else { "" };
        painter.text(Pos2::new(x, bar.bottom() + 3.0), align, text, font(9.5), QUIET);
    }
    panel::frame(painter, bar);
    let gap = 28.0;
    let column = (rect.width() - gap) / 2.0;
    for (i, (name, _, text, color, density)) in parts.iter().enumerate() {
        let left = rect.left() + (column + gap) * (i / 3) as f32;
        let y = bar.bottom() + 20.0 + ROW * ((i % 3) as f32 + 0.5);
        blocks::texture(painter, Rect::from_center_size(Pos2::new(left + 4.0, y), vec2(8.0, 8.0)), *density, *color);
        let name = painter.text(Pos2::new(left + 16.0, y), Align2::LEFT_CENTER, name.to_uppercase(), font(11.5), LINE);
        let value = Pos2::new(left + column, y);
        let value = painter.text(value, Align2::RIGHT_CENTER, text.to_uppercase(), font(11.5), LINE);
        painter.hline(name.right() + 8.0..=value.left() - 8.0, y, Stroke::new(1.0, FAINT));
    }
}

fn chart(ui: &mut egui::Ui, view: &mut View, history: &History) {
    let mut span = SPANS[0];
    ui.horizontal(|ui| {
        ui.label(small("Last", QUIET));
        span = cycle(ui, &mut view.span, &SPANS);
        ui.add_space(14.0);
        ui.label(small("from the battery", LINE));
        ui.label(small("charging", accent::line(ui)));
        ui.label(small("CPU cores", HEAT));
        ui.label(small("NVIDIA GPU", GPU));
    });
    let (response, painter) =
        ui.allocate_painter(vec2(ui.available_width(), ui.available_height().max(90.0)), Sense::hover());
    let area = Rect::from_min_max(response.rect.min + vec2(44.0, 1.0), response.rect.max - vec2(0.0, 18.0));
    let flow = |p: &Power| p.rate.map(|r| r as f32 / 1000.0);
    // Room for every line, not only the battery's
    let now = Instant::now();
    let age = |at: Instant| now.saturating_duration_since(at);
    let samples: Vec<&(Instant, Power)> =
        history.samples.iter().filter(|s| age(s.0) <= Duration::from_secs(span)).collect();
    let values = samples.iter().flat_map(|(_, p)| [flow(p), p.gpu_watts, p.cores_watts]);
    let highest = values.flatten().map(f32::abs).fold(0.0, f32::max);
    let top = (highest / 20.0).ceil().max(1.0) * 20.0;
    let plot = Plot { area, x: (-(span as f32), 0.0), y: (0.0, top * 1.08) };
    for step in 0..=2 {
        let value = top * step as f32 / 2.0;
        let y = plot.at(0.0, value).y;
        painter.hline(area.x_range(), y, Stroke::new(1.0, FAINT));
        painter.text(Pos2::new(area.left() - 6.0, y), if step == 0 { Align2::RIGHT_BOTTOM } else { Align2::RIGHT_CENTER }, format!("{value:.0} W"), font(10.0), QUIET);
    }
    let step = match span {
        60 => 20,
        300 => 60,
        _ => 300,
    };
    for ago in (0..=span).step_by(step) {
        let x = plot.at(-(ago as f32), 0.0).x;
        if ago > 0 && ago < span {
            for level in [top / 2.0, top] {
                panel::cross(&painter, Pos2::new(x, plot.at(0.0, level).y));
            }
            painter.vline(x, area.bottom() - 6.0..=area.bottom(), Stroke::new(1.0, LINE));
        }
        let at = Pos2::new(x, area.bottom() + 4.0);
        let align = match ago { 0 => Align2::RIGHT_TOP, a if a == span => Align2::LEFT_TOP, _ => Align2::CENTER_TOP };
        let text: String = match ago {
            0 => "now".into(),
            s if span == 60 => format!("-{s} s"),
            s => format!("-{} min", s / 60),
        };
        painter.text(at, align, text.to_uppercase(), font(10.0), QUIET);
    }
    let charging = accent::line(ui);
    let x = |at: Instant| -age(at).as_secs_f32();
    // A new piece after plugging, unplugging and sleep
    let joined = |a: &&(Instant, Power), b: &&(Instant, Power)| {
        a.1.online == b.1.online && b.0.duration_since(a.0) < Duration::from_secs(60)
    };
    for piece in samples.chunk_by(joined) {
        let line = |value: &dyn Fn(&Power) -> Option<f32>| -> Vec<Pos2> {
            piece.iter().filter_map(|s| Some(plot.at(x(s.0), value(&s.1)?.clamp(0.0, top)))).collect()
        };
        // A sleeping GPU takes nothing
        let gpu = line(&|p| Some(p.gpu_watts.unwrap_or(0.0)));
        panel::area(&painter, &gpu, area.bottom(), GPU.gamma_multiply(0.22));
        painter.line(gpu, Stroke::new(1.0, GPU));
        painter.line(line(&|p| p.cores_watts), Stroke::new(1.5, HEAT));
        let color = if piece[0].1.online { charging } else { LINE };
        painter.line(line(&|p| flow(p).map(f32::abs)), Stroke::new(2.0, color));
    }
    panel::frame(&painter, area);
}
