//! Parts of the instrument panel look: thin frames, small captions in capitals, solid fills for what is chosen.

use crate::accent;
use crate::blocks::{self, Density};
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, vec2};

pub const INK: Color32 = Color32::from_rgb(14, 14, 16);
pub const LINE: Color32 = Color32::from_rgb(214, 208, 196);
pub const FAINT: Color32 = Color32::from_rgb(52, 50, 47);
pub const QUIET: Color32 = Color32::from_rgb(146, 141, 131);
const CAPTION: f32 = 15.0;
/// The side of a block in the picture of a button: the picture is a little taller than the capital letters.
const BLOCK: f32 = 4.8;

pub fn font(size: f32) -> FontId {
    FontId::monospace(size)
}

/// About this size, but a whole number of screen pixels for each pixel of the font (it is drawn on a grid of 11).
pub fn crisp(painter: &Painter, size: f32) -> FontId {
    let scale = painter.pixels_per_point();
    font(11.0 * (size * scale / 11.0).round().max(1.0) / scale)
}

/// Capitals for names and captions.
pub fn small(text: &str, color: Color32) -> RichText {
    RichText::new(text.to_uppercase()).font(font(10.5)).color(color)
}

/// An explanation in whole sentences.
pub fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(font(11.0)).color(QUIET));
}

/// Square widgets and one font everywhere.
pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    // The usual fonts stay behind it, for letters that it does not have
    let mut fonts = egui::FontDefinitions::default();
    let departure = egui::FontData::from_static(include_bytes!("../assets/DepartureMono-Regular.otf"));
    fonts.font_data.insert("departure".into(), departure.into());
    fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "departure".into());
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        s.visuals.panel_fill = INK;
        s.visuals.override_text_color = Some(LINE);
        s.visuals.extreme_bg_color = INK;
        s.visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.4 };
        let w = &mut s.visuals.widgets;
        for state in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            state.corner_radius = egui::CornerRadius::ZERO;
            state.bg_stroke = Stroke::new(1.0, LINE);
        }
        w.inactive.bg_fill = FAINT;
        w.inactive.weak_bg_fill = INK;
        for font_id in s.text_styles.values_mut() {
            *font_id = font(12.0);
        }
        s.spacing.item_spacing = vec2(8.0, 10.0);
    });
}

/// A framed part of a page with a caption above it.
pub fn section(ui: &mut egui::Ui, caption: RichText, line: Color32, content: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(caption);
        egui::Frame::new().stroke(Stroke::new(1.0, line)).inner_margin(12.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.set_width(ui.available_width());
            content(ui);
        });
    });
}

/// A small button, filled with the colour when chosen.
pub fn button(ui: &mut egui::Ui, text: &str, on: bool, fill: Color32) -> bool {
    let ink = if on { ink_on(fill) } else { LINE };
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), font(11.0), ink);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(16.0, 10.0), Sense::click());
    let painter = ui.painter();
    if on || response.hovered() {
        painter.rect_filled(rect, 0.0, if on { fill } else { FAINT });
    }
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, if on { LINE } else { QUIET.gamma_multiply(0.6) }), StrokeKind::Inside);
    painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A field for one line, with the usual menu on a right click: egui has only the keys. True when the user leaves it.
pub fn edit(ui: &mut egui::Ui, text: &mut String, width: f32, hint: &str) -> bool {
    let mut output = egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).show(ui);
    let response = &output.response.response;
    let selected = output.state.cursor.char_range().is_some_and(|r| !r.is_empty());
    let mut all = false;
    response.context_menu(|ui| {
        let command = |ui: &mut egui::Ui, name: &str, on: bool| {
            let chosen = ui.add_enabled(on, egui::Button::new(name)).clicked();
            if chosen {
                response.request_focus(); // the menu has taken it, and the command goes to the field that has it
                ui.close();
            }
            chosen
        };
        if command(ui, "Cut", selected) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCut);
        }
        if command(ui, "Copy", selected) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCopy);
        }
        if command(ui, "Paste", true) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        all = command(ui, "Select all", !text.is_empty());
    });
    let left = response.lost_focus();
    if all {
        let end = egui::text::CCursor::new(text.chars().count());
        let range = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
        output.state.cursor.set_char_range(Some(range));
        output.state.store(ui.ctx(), response.id);
    }
    left
}

pub fn frame(painter: &Painter, rect: Rect) {
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
}

/// Dark or light text, whichever is readable on the colour.
pub fn ink_on(color: Color32) -> Color32 {
    if accent::luminance(color) > 0.2 { INK } else { LINE }
}

/// A frame with a caption above it; returns the inside of the frame.
pub fn captioned(ui: &mut egui::Ui, size: egui::Vec2, caption: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size + vec2(0.0, CAPTION), Sense::hover());
    ui.painter().text(rect.min, Align2::LEFT_TOP, caption.to_uppercase(), font(10.0), QUIET);
    let inside = Rect::from_min_max(rect.min + vec2(0.0, CAPTION), rect.max);
    frame(ui.painter(), inside);
    inside
}

/// A value, with a meter at the bottom for a share of a whole.
pub fn reading(ui: &mut egui::Ui, width: f32, caption: &str, value: &str, share: Option<f32>) {
    let rect = captioned(ui, vec2(width, 52.0), caption);
    let painter = ui.painter();
    let middle = if share.is_some() { rect.center().y - 5.0 } else { rect.center().y };
    painter.text(Pos2::new(rect.left() + 10.0, middle), Align2::LEFT_CENTER, value.to_uppercase(), crisp(painter, 20.0), LINE);
    if let Some(share) = share {
        let meter = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 10.0), rect.max);
        blocks::dots(painter, meter.shrink(1.0), Density::Light, FAINT);
        let filled = Rect::from_min_size(meter.min, vec2(meter.width() * share.clamp(0.0, 1.0), meter.height()));
        painter.rect_filled(filled.shrink2(vec2(1.0, 1.0)), 0.0, accent::line(ui));
        for i in 1..10 {
            let x = meter.left() + meter.width() * i as f32 / 10.0;
            painter.vline(x, meter.y_range(), Stroke::new(1.0, INK));
        }
        painter.hline(meter.x_range(), meter.top(), Stroke::new(1.0, LINE));
    }
}

/// Joined buttons, each a picture of two by two blocks and a name; returns the one clicked. `fill` is the colour of the chosen one.
pub fn switch(ui: &mut egui::Ui, names: &[(&str, &str)], chosen: Option<usize>, width: f32, fill: Color32) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    let each = rect.width() / names.len() as f32;
    let mut clicked = None;
    for (i, (picture, name)) in names.iter().enumerate() {
        let part = Rect::from_min_size(rect.min + vec2(each * i as f32, 0.0), vec2(each, rect.height()));
        let response = ui.interact(part, ui.scope_id().with((names[0].1, i)), Sense::click());
        let on = chosen == Some(i);
        let painter = ui.painter();
        if on || response.hovered() {
            painter.rect_filled(part, 0.0, if on { fill } else { FAINT });
        }
        let ink = if on { ink_on(fill) } else { LINE };
        let text = painter.layout_no_wrap(name.to_uppercase(), font(12.0), ink);
        let beside = 2.0 * BLOCK + 6.0;
        let left = part.center().x - (text.size().x + beside) / 2.0;
        blocks::draw(painter, Pos2::new(left, part.center().y - BLOCK), BLOCK, picture, ink);
        painter.galley(Pos2::new(left + beside, part.center().y - text.size().y / 2.0), text, ink);
        if i > 0 {
            painter.vline(part.left(), part.y_range(), Stroke::new(1.0, LINE));
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
    }
    frame(ui.painter(), rect);
    clicked
}

pub fn cross(painter: &Painter, at: Pos2) {
    let stroke = Stroke::new(1.0, QUIET);
    painter.hline(at.x - 3.0..=at.x + 3.0, at.y, stroke);
    painter.vline(at.x, at.y - 3.0..=at.y + 3.0, stroke);
}

/// Where the laptop is now.
pub fn diamond(painter: &Painter, at: Pos2, color: Color32) {
    let corners = [vec2(0.0, -7.0), vec2(7.0, 0.0), vec2(0.0, 7.0), vec2(-7.0, 0.0)].map(|d| at + d);
    painter.add(egui::Shape::convex_polygon(corners.to_vec(), INK, Stroke::new(1.5, color)));
}

/// The area between a line and a level below it.
pub fn area(painter: &Painter, line: &[Pos2], bottom: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    for (i, p) in line.iter().enumerate() {
        mesh.colored_vertex(*p, color);
        mesh.colored_vertex(Pos2::new(p.x, bottom), color);
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    painter.add(mesh);
}
