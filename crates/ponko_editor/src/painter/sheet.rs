//! Tiles as egui draws them: under the pointer, and in the panel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui::epaint::Vertex;
use eframe::egui::{
    Color32, ColorImage, Context, Mesh, Painter, Rect, Shape, Stroke, TextureHandle, TextureOptions, pos2, vec2,
};

use crate::live;
use crate::maps::cells;
use crate::maps::sets::{self, Cut, Holds, Set};
use crate::theme::Theme;

struct Known {
    /// When its file was written, and when that was looked at.
    written: Option<SystemTime>,
    looked: f64,
    texture: Option<TextureHandle>,
}

thread_local! {
    static PICTURES: RefCell<HashMap<PathBuf, Known>> = RefCell::default();
}

/// How often a file is looked at, in seconds.
const LOOK: f64 = 0.7;

/// The picture in `file`, with sharp pixels.
pub fn picture(ctx: &Context, file: &Path) -> Option<TextureHandle> {
    let now = ctx.input(|i| i.time);
    PICTURES.with_borrow_mut(|known| {
        if let Some(there) = known.get(file).filter(|known| now - known.looked < LOOK) {
            return there.texture.clone();
        }
        let written = std::fs::metadata(file).and_then(|about| about.modified()).ok();
        if let Some(there) = known
            .get_mut(file)
            .filter(|known| known.written == written && written.is_some())
        {
            there.looked = now;
            return there.texture.clone();
        }
        let most = ctx.input(|i| i.max_texture_side) as u32;
        let image = live::read(file)
            .ok()
            .and_then(|bytes| image::load_from_memory(&bytes).ok());
        let image = image
            .map(|image| image.to_rgba8())
            .filter(|image| image.width().max(image.height()) <= most);
        let texture = image.map(|image| {
            let size = [image.width() as usize, image.height() as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            ctx.load_texture("tiles", image, TextureOptions::NEAREST)
        });
        let new = Known {
            written,
            looked: now,
            texture: texture.clone(),
        };
        known.insert(file.to_path_buf(), new);
        texture
    })
}

/// Draws many tiles at once.
pub struct Tiles<'s> {
    sets: &'s [Set],
    /// The picture of each tileset, once it is needed, and what is drawn of
    /// it.
    list: Vec<Option<(Option<TextureHandle>, Mesh)>>,
    ctx: Context,
}

impl<'s> Tiles<'s> {
    pub fn new(ctx: &Context, sets: &'s [Set]) -> Self {
        Self {
            sets,
            list: sets.iter().map(|_| None).collect(),
            ctx: ctx.clone(),
        }
    }

    /// Adds the tile `gid`, turned as it says, over `at`.
    pub fn add(&mut self, gid: u32, at: Rect, tint: Color32) {
        self.add_lying(gid, at, tint, false);
    }

    /// The same on a map of hexagons, or not: they turn by 60°.
    pub fn add_lying(&mut self, gid: u32, at: Rect, tint: Color32, hexagons: bool) {
        let number = cells::tile(gid);
        let Some(which) = self
            .sets
            .iter()
            .rposition(|set| set.first <= number)
            .filter(|_| number != 0)
        else {
            return;
        };
        let set = &self.sets[which];
        let (_, mesh) = self.list[which].get_or_insert_with(|| {
            let texture = set.image().and_then(|image| picture(&self.ctx, &image));
            let id = texture.as_ref().map_or_else(Default::default, TextureHandle::id);
            (texture, Mesh::with_texture(id))
        });
        let (from, tile, whole) = (set.pixel(number - set.first), set.tile(), set.image_size());
        let has = |flip: u32| gid & flip != 0;
        let start = mesh.vertices.len() as u32;
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let mut u = if has(cells::FLIP_X) { 1.0 - x } else { x };
            let mut v = if has(cells::FLIP_Y) { 1.0 - y } else { y };
            if has(cells::FLIP_D) && !hexagons {
                (u, v) = (v, u);
            }
            let mut pos = pos2(at.left() + x * at.width(), at.top() + y * at.height());
            if hexagons {
                let by = |flip: u32, degrees: f32| if has(flip) { degrees } else { 0.0 };
                let turn = by(cells::FLIP_D, 60.0) + by(cells::TURN_120, 120.0);
                pos = at.center() + eframe::egui::emath::Rot2::from_angle(turn.to_radians()) * (pos - at.center());
            }
            mesh.vertices.push(Vertex {
                pos,
                uv: pos2(
                    (from.x as f32 + u * tile.x as f32) / whole.x.max(1) as f32,
                    (from.y as f32 + v * tile.y as f32) / whole.y.max(1) as f32,
                ),
                color: tint,
            });
        }
        for corner in [0, 1, 2, 0, 2, 3] {
            mesh.indices.push(start + corner);
        }
    }

    pub fn paint(self, painter: &Painter) {
        for (texture, mesh) in self.list.into_iter().flatten() {
            if texture.is_some() {
                painter.add(Shape::mesh(mesh));
            }
        }
    }
}

/// Shows over a tile at `at` how much of it holds things.
pub fn mark(painter: &Painter, t: &Theme, set: &Set, id: u32, at: Rect) {
    let about = set.about(id);
    let (holds, cut) = sets::holds(about);
    if holds == Holds::Nothing {
        return;
    }
    let color = if holds == Holds::OneWay { t.warn } else { t.guide };
    let size = set.tile().as_vec2();
    let on = |corner: glam::Vec2| pos2(at.left() + corner.x * at.width(), at.top() + corner.y * at.height());
    let shapes: Vec<Vec<_>> = if cut == Cut::Drawn {
        let objects = about["objectgroup"]["objects"].as_array().into_iter().flatten();
        objects
            .map(|object| sets::outline(object).into_iter().map(|c| on(c / size)).collect())
            .collect()
    } else {
        vec![cut.corners().into_iter().map(on).collect()]
    };
    for corners in shapes {
        painter.add(filled(&corners, color.gamma_multiply(0.28)));
        painter.add(Shape::closed_line(corners, Stroke::new(1.0, color)));
    }
    if holds == Holds::OneWay {
        let down = at.top() + 1.0;
        painter.hline(at.x_range(), down, Stroke::new(2.0, color));
        // An arrow up through it.
        let (middle, long) = (at.center(), at.height() * 0.2);
        painter.arrow(
            middle + vec2(0.0, long),
            vec2(0.0, -2.0 * long),
            Stroke::new(1.5, color),
        );
    }
}

/// A polygon that may be bent inwards, filled.
pub fn filled(corners: &[eframe::egui::Pos2], color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    for &corner in corners {
        mesh.colored_vertex(corner, color);
    }
    let points: Vec<glam::Vec2> = corners.iter().map(|c| glam::vec2(c.x, c.y)).collect();
    for [a, b, c] in ears(&points) {
        mesh.add_triangle(a as u32, b as u32, c as u32);
    }
    Shape::mesh(mesh)
}

/// The triangles a polygon without holes is made of.
fn ears(points: &[glam::Vec2]) -> Vec<[usize; 3]> {
    let cross = |a: usize, b: usize, c: usize| (points[b] - points[a]).perp_dot(points[c] - points[a]);
    let mut left: Vec<usize> = (0..points.len()).collect();
    let area: f32 = (0..points.len())
        .map(|i| points[i].perp_dot(points[(i + 1) % points.len()]))
        .sum();
    let mut out = Vec::new();
    while left.len() > 2 {
        let count = left.len();
        let ear = (0..count).find(|&i| {
            let [a, b, c] = [left[(i + count - 1) % count], left[i], left[(i + 1) % count]];
            let inside = |p: usize| {
                [cross(a, b, p), cross(b, c, p), cross(c, a, p)]
                    .iter()
                    .all(|side| side * area.signum() > 0.0)
            };
            cross(a, b, c) * area.signum() > 0.0 && !left.iter().any(|&p| inside(p))
        });
        // Lines that cross have none: then any will do.
        let i = ear.unwrap_or(0);
        out.push([left[(i + count - 1) % count], left[i], left[(i + 1) % count]]);
        left.remove(i);
    }
    out
}

#[cfg(test)]
mod tests {
    use glam::vec2;

    use super::*;

    #[test]
    fn a_bent_polygon_is_filled_only_inside() {
        let corner = [
            vec2(0.0, 0.0),
            vec2(2.0, 0.0),
            vec2(2.0, 1.0),
            vec2(1.0, 1.0),
            vec2(1.0, 2.0),
            vec2(0.0, 2.0),
        ];
        let area: f32 = ears(&corner)
            .iter()
            .map(|[a, b, c]| (corner[*b] - corner[*a]).perp_dot(corner[*c] - corner[*a]) / 2.0)
            .sum();
        assert!((area - 3.0).abs() < 1e-5, "{area}");
    }
}
