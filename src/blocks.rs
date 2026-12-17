//! Pictures from block characters, as on old home computers. Drawn as shapes, so they need no font and have no gaps.

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, vec2};

// Two by two characters each
pub const RING: &str = "▞▚\n▚▞";
pub const MOON: &str = "◢◤\n◥◣";
pub const FLAKE: &str = "▚▞\n▞▚";
pub const ARROW: &str = "◢◣\n▐▌";
pub const SLOPE: &str = " ◢\n◢█";
pub const BOLT: &str = "◢◤\n◢◤";
pub const PINWHEEL: &str = "◣◤\n◢◥";
pub const BATTERY: &str = "▟▙\n██";
pub const LIST: &str = "▀▀\n▀▀";
pub const GEAR: &str = "▟▙\n▜▛";
pub const RHOMBUS: &str = "◢◣\n◥◤";

/// Draws the rows of characters in square cells from the given corner.
pub fn draw(painter: &Painter, corner: Pos2, cell: f32, picture: &str, color: Color32) {
    let pixel = 1.0 / painter.pixels_per_point();
    let snap = |v: f32| (v / pixel).round() * pixel;
    let mut mesh = Mesh::default();
    for (row, line) in picture.lines().enumerate() {
        for (column, character) in line.chars().enumerate() {
            let at = |dx: f32, dy: f32| {
                Pos2::new(snap(corner.x + cell * (column as f32 + dx)), snap(corner.y + cell * (row as f32 + dy)))
            };
            character_shape(&mut mesh, character, at, color);
        }
    }
    painter.add(mesh);
}

fn character_shape(mesh: &mut Mesh, character: char, at: impl Fn(f32, f32) -> Pos2, color: Color32) {
    // Quarters: upper left, upper right, lower left, lower right
    let quarters = match character {
        '█' => [1, 1, 1, 1],
        '▀' => [1, 1, 0, 0],
        '▄' => [0, 0, 1, 1],
        '▌' => [1, 0, 1, 0],
        '▐' => [0, 1, 0, 1],
        '▘' => [1, 0, 0, 0],
        '▝' => [0, 1, 0, 0],
        '▖' => [0, 0, 1, 0],
        '▗' => [0, 0, 0, 1],
        '▛' => [1, 1, 1, 0],
        '▜' => [1, 1, 0, 1],
        '▙' => [1, 0, 1, 1],
        '▟' => [0, 1, 1, 1],
        '▚' => [1, 0, 0, 1],
        '▞' => [0, 1, 1, 0],
        _ => [0; 4],
    };
    for (i, on) in quarters.into_iter().enumerate() {
        let (x, y) = ((i % 2) as f32 / 2.0, (i / 2) as f32 / 2.0);
        if on == 1 {
            mesh.add_colored_rect(Rect::from_min_max(at(x, y), at(x + 0.5, y + 0.5)), color);
        }
    }
    let triangle = match character {
        '◢' => [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        '◣' => [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        '◤' => [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)],
        '◥' => [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)],
        _ => {
            let density = match character {
                '░' => Density::Light,
                '▒' => Density::Medium,
                '▓' => Density::Dark,
                _ => return,
            };
            for i in 0..16 {
                let (x, y) = (i % 4, i / 4);
                if density.has(x, y) {
                    let (x, y) = (x as f32 / 4.0, y as f32 / 4.0);
                    mesh.add_colored_rect(Rect::from_min_max(at(x, y), at(x + 0.25, y + 0.25)), color);
                }
            }
            return;
        }
    };
    let first = mesh.vertices.len() as u32;
    for (x, y) in triangle {
        mesh.colored_vertex(at(x, y), color);
    }
    mesh.add_triangle(first, first + 1, first + 2);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Density {
    Light,
    Medium,
    Dark,
    Full,
}

impl Density {
    fn has(self, x: usize, y: usize) -> bool {
        match self {
            Self::Light => y.is_multiple_of(2) && (x + y / 2).is_multiple_of(2),
            Self::Medium => (x + y).is_multiple_of(2),
            Self::Dark => y % 2 == 1 || (x + y / 2).is_multiple_of(2),
            Self::Full => true,
        }
    }
}

/// Fills an area with dots over a darker shade of the same colour.
pub fn texture(painter: &Painter, area: Rect, density: Density, color: Color32) {
    if density == Density::Full {
        painter.rect_filled(area, 0.0, color);
        return;
    }
    painter.rect_filled(area, 0.0, color.gamma_multiply(0.35));
    dots(painter, area, density, color);
}

pub fn dots(painter: &Painter, area: Rect, density: Density, color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = (2.0 * scale).round() / scale;
    let corner = Pos2::new((area.left() * scale).round() / scale, (area.top() * scale).round() / scale);
    let mut mesh = Mesh::default();
    for y in 0..(area.height() / dot).ceil() as usize {
        for x in 0..(area.width() / dot).ceil() as usize {
            if density.has(x, y) {
                let at = corner + vec2(x as f32, y as f32) * dot;
                mesh.add_colored_rect(Rect::from_min_size(at, vec2(dot, dot)).intersect(area), color);
            }
        }
    }
    painter.add(mesh);
}
