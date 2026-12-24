//! How large things are in the world, in pixels or metres, and making them
//! as large as somebody says.

use std::collections::HashMap;

use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::{Value, json};

use crate::components;
use crate::document::{Document, Id};
use crate::entities;
use crate::fields::number::short;
use crate::level::Level;
use crate::places::{self, Spot};
use crate::schema::Catalog;
use crate::stage::Stage;
use crate::transform;

/// Models outside of these were likely made in another unit, in metres.
const LARGE: f32 = 100.0;
const SMALL: f32 = 0.01;
/// As tall as a person, for those.
pub const TALL: f32 = 1.8;

/// How large something is in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub solid: bool,
    /// Along its own sides, before it is turned.
    pub own: Vec3,
    /// The box around it as it stands there.
    pub around: Vec3,
    /// How much of `own` is of its scale.
    scale: Vec3,
}

impl Size {
    /// The size of `id`, if there is something to see of it. One without a
    /// picture of its own, a prefab of several parts, is as large as those.
    pub fn of(stage: &Stage, id: Id) -> Option<Self> {
        let spot = stage.spot(id)?;
        if let Some(at) = &spot.flat {
            let back = Vec2::from_angle(-at.rotation);
            let own = around(stage, id, |spot| flat(spot, |p| back.rotate(p)))?;
            let around = around(stage, id, |spot| flat(spot, |p| p))?;
            let scale = at.scale.abs().extend(1.0);
            return Some(Self {
                solid: false,
                own,
                around,
                scale,
            });
        }
        let at = spot.solid.as_ref()?;
        let back = at.rotation.inverse();
        // A model's box is along its own sides: turning it back is exact.
        let own = match &spot.body {
            Some(body) => (body.shape.max - body.shape.min) * at.scale.abs(),
            None => around(stage, id, |spot| solid(spot, |p| back * p))?,
        };
        Some(Self {
            solid: true,
            own,
            around: around(stage, id, |spot| solid(spot, |p| p))?,
            scale: at.scale.abs(),
        })
    }

    /// How many sides it has.
    pub fn sides(&self) -> usize {
        if self.solid { 3 } else { 2 }
    }

    /// Whether the box around it is another than its own: it is turned.
    pub fn is_turned(&self) -> bool {
        (self.own - self.around).abs().max_element() > 0.001 * self.own.max_element()
    }

    /// Whether a model can hardly be meant to be as large or as small.
    pub fn is_odd(&self) -> bool {
        let most = self.own.max_element();
        self.solid && most > 0.0 && !(SMALL..=LARGE).contains(&most)
    }
}

/// `800 × 600 px`, `2 × 0.3 × 4 m`.
pub fn text(size: Vec3, solid: bool) -> String {
    let [x, y, z] = size.to_array().map(|side| short(f64::from(side)));
    if solid {
        format!("{x} × {y} × {z} m")
    } else {
        format!("{x} × {y} px")
    }
}

fn flat(spot: &Spot, turn: impl Fn(Vec2) -> Vec2) -> Option<[Vec3; 2]> {
    let corners = spot.quad.as_ref()?.corners.map(turn);
    let [min, max] = crate::places::bounds(&corners);
    Some([min.extend(0.0), max.extend(0.0)])
}

fn solid(spot: &Spot, turn: impl Fn(Vec3) -> Vec3) -> Option<[Vec3; 2]> {
    let body = spot.body.as_ref()?;
    let corners = body.shape.box_corners(&body.at).map(turn);
    let min = corners.into_iter().reduce(Vec3::min)?;
    Some([min, corners.into_iter().reduce(Vec3::max)?])
}

fn joined(boxes: impl Iterator<Item = [Vec3; 2]>) -> Option<Vec3> {
    let all = boxes.reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])?;
    Some(all[1] - all[0])
}

/// The box around what is seen of `id`: itself, or its parts.
fn around(stage: &Stage, id: Id, of: impl Fn(&Spot) -> Option<[Vec3; 2]>) -> Option<Vec3> {
    if let Some(own) = stage.spot(id).and_then(&of) {
        return Some(own[1] - own[0]);
    }
    joined(stage.shown([id]).filter_map(of))
}

/// The box around all of `ids`, and whether it is one in 3D: with some of
/// both kinds, the kind of the last one counts.
pub fn of_all(stage: &Stage, ids: &[Id]) -> Option<(Vec3, bool)> {
    let is_solid = stage.spot(*ids.last()?)?.solid.is_some();
    let shown = stage.shown(ids.iter().copied());
    let size = if is_solid {
        joined(shown.filter_map(|spot| solid(spot, |p| p)))
    } else {
        joined(shown.filter_map(|spot| flat(spot, |p| p)))
    };
    Some((size?, is_solid))
}

/// How large things were when a change to their sizes began.
#[derive(Default)]
pub struct Began {
    of: u64,
    sizes: HashMap<Id, Size>,
}

impl Began {
    /// The sizes of `ids` as they were when `change` began.
    pub fn at(&mut self, change: u64, stage: &Stage, ids: &[Id]) -> &HashMap<Id, Size> {
        if self.of != change || self.sizes.is_empty() {
            self.of = change;
            self.sizes = ids.iter().filter_map(|&id| Some((id, Size::of(stage, id)?))).collect();
        }
        &self.sizes
    }
}

/// Scales every entity so that its sides are as long as `to` says; `None`
/// leaves a side as it is, as does one that has no length. A sprite of any
/// size (`SpriteSlice`) gets longer and keeps its scale.
pub fn resize(level: &mut Level, catalog: &Catalog, key: u64, label: String, to: &[(Id, Size, [Option<f32>; 3])]) {
    level.doc.edit_merged(label, key, |tx| {
        for (id, size, to) in to {
            if let Some(slice) = longer(tx.doc(), *id, to) {
                components::write(tx, *id, "SpriteSlice", slice, false);
                continue;
            }
            let Some(by) = factors(tx.doc(), *id, size, to) else {
                continue;
            };
            let name = if size.solid { "Transform3D" } else { "Transform2D" };
            let mut value = components::value(catalog, tx.doc(), *id, name, false);
            let Some(scale) = value.get_mut("scale").and_then(|s| s.as_array_mut()) else {
                continue;
            };
            for (i, side) in scale.iter_mut().enumerate().take(size.sides()) {
                if let (Some(by), Some(now)) = (by[i], side.as_f64()) {
                    *side = crate::json::num(neat(now * f64::from(by)));
                }
            }
            components::write(tx, *id, name, value, false);
        }
    });
}

/// The slice of `id`, if it has one, with sides as long in the world.
fn longer(doc: &Document, id: Id, to: &[Option<f32>; 3]) -> Option<Value> {
    let mut slice = doc.component(id, "SpriteSlice")?.clone();
    let scale = transform::world_2d(doc, id)?.scale.abs().to_array();
    let mut size = places::slice_size(&slice).to_array();
    for i in 0..2 {
        if let Some(to) = to[i].filter(|_| scale[i] > 1e-6) {
            size[i] = neat(f64::from(to / scale[i]));
        }
    }
    slice["size"] = json!(size);
    Some(slice)
}

/// `v` with six digits, so that the scale reads 3.75 and not 3.7500002.
fn neat(v: f64) -> f32 {
    format!("{v:.5e}").parse().unwrap_or(v as f32)
}

/// By how much the scale has to change along each side.
fn factors(doc: &Document, id: Id, size: &Size, to: &[Option<f32>; 3]) -> Option<[Option<f32>; 3]> {
    // The document may be ahead of what was measured.
    let now = if size.solid {
        transform::world_3d(doc, id).map(|t: d3::Transform| t.scale)
    } else {
        transform::world_2d(doc, id).map(|t: d2::Transform| t.scale.extend(1.0))
    };
    let now = now?.abs();
    Some(std::array::from_fn(|i| {
        let whole = size.own[i] / size.scale[i] * now[i];
        to[i].filter(|_| whole.is_finite() && whole > 1e-6).map(|to| to / whole)
    }))
}

/// Makes models [`TALL`] that were made in another unit.
pub fn make_tall(level: &mut Level, catalog: &Catalog, ids: &[Id]) {
    let Some(stage) = level.stage_now() else { return };
    let odd = ids.iter().filter_map(|&id| Some((id, Size::of(stage, id)?)));
    let odd = odd.filter(|(_, size)| size.is_odd() && size.own.y > 0.0);
    let to: Vec<_> = odd
        .map(|(id, size)| {
            let sides = size.own * (TALL / size.own.y);
            (id, size, sides.to_array().map(Some))
        })
        .collect();
    let label = format!("Resize {}", entities::describe(&level.doc, ids));
    resize(level, catalog, 0, label, &to);
    level.doc.seal();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Entity;

    #[test]
    fn a_platform_gets_exactly_as_wide_as_was_typed() {
        let mut doc = Document::new();
        // Turned over, and changed since it was measured at a scale of 5.
        let scale = json!({ "Transform2D": { "scale": [-6.25, 0.3] } });
        let id = doc.edit("Add", |tx| tx.spawn(Entity::new(scale)));
        let size = Size {
            solid: false,
            own: vec3(640.0, 38.4, 0.0),
            around: vec3(640.0, 38.4, 0.0),
            scale: vec3(5.0, 0.3, 1.0),
        };
        let by = factors(&doc, id, &size, &[Some(480.0), None, None]).unwrap();
        assert_eq!((neat(-6.25 * f64::from(by[0].unwrap())), by[1]), (-3.75, None));
        let flat = Size {
            own: Vec3::ZERO,
            ..size
        };
        assert_eq!(
            factors(&doc, id, &flat, &[Some(1.0); 3]),
            Some([None; 3]),
            "nothing to scale"
        );
        // A slice gets longer, and its corners stay as large.
        let slice =
            json!({ "Transform2D": { "scale": [-2.0, 2.0] }, "SpriteSlice": { "size": [40.0, 16.0], "left": 5.0 } });
        let id = doc.edit("Add", |tx| tx.spawn(Entity::new(slice)));
        assert_eq!(
            longer(&doc, id, &[Some(300.0), None, None]),
            Some(json!({ "size": [150.0, 16.0], "left": 5.0 }))
        );
        assert_eq!(text(vec3(2.0, 0.3, 4.0), true), "2 × 0.3 × 4 m");
    }
}
