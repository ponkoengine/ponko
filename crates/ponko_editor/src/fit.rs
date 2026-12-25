//! Colliders as large as what their entity shows: the shape around the
//! pixels of a sprite that can be seen, or around a model. Everything here
//! is in the entity's own axes, with lengths of the world.

use ponko::prelude::*;
use serde_json::{Value, json};

use crate::document::Id;
use crate::json::{num, nums};
use crate::level::Level;
use crate::schema::Catalog;
use crate::{components, transform};

/// The shape a collider is fitted as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    /// The one that leaves the least room.
    Best,
    Box,
    Ball,
    Capsule,
    /// Only for what is solid.
    Cylinder,
    Outline,
}

/// The corners a polygon of the engine can have.
const CORNERS: usize = 8;
/// How far something may stick out of a capsule, of its radius.
const OUT: f32 = 0.25;

/// The convex hull of `points`, going around.
pub fn hull(points: &[Vec2]) -> Vec<Vec2> {
    let mut points = points.to_vec();
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let half = |points: &mut dyn Iterator<Item = Vec2>| {
        let mut line: Vec<Vec2> = Vec::new();
        for p in points {
            while let [.., a, b] = line[..]
                && (b - a).perp_dot(p - b) <= 0.0
            {
                line.pop();
            }
            line.push(p);
        }
        line.pop();
        line
    };
    let mut around = half(&mut points.iter().copied());
    around.extend(half(&mut points.iter().rev().copied()));
    around
}

fn area(around: &[Vec2]) -> f32 {
    let next = around.iter().cycle().skip(1);
    around.iter().zip(next).map(|(a, b)| a.perp_dot(*b)).sum::<f32>().abs() / 2.0
}

/// The hull `around` with at most `most` corners: those that cut off the
/// least go first, and their neighbours move out so that nothing is lost.
fn fewer(mut around: Vec<Vec2>, most: usize) -> Vec<Vec2> {
    while around.len() > most {
        let n = around.len();
        // Without the side from i to i + 1 its neighbours meet further out.
        let without = |i: usize| {
            let [a, b, c, d] = [n - 1, 0, 1, 2].map(|k| around[(i + k) % n]);
            let (u, v) = (b - a, c - d);
            let turn = u.perp_dot(v);
            if turn.abs() < 1e-9 {
                return None;
            }
            let along = (d - a).perp_dot(v) / turn;
            let meet = a + u * along;
            (along >= 1.0).then(|| (area(&[b, meet, c]), meet))
        };
        let best = (0..n)
            .filter_map(|i| Some((i, without(i)?)))
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let Some((i, (_, meet))) = best else { break };
        around[i] = meet;
        around.remove((i + 1) % n);
    }
    around
}

/// The box around `points`.
fn bounds(points: &[Vec3]) -> [Vec3; 2] {
    let first = points.first().copied().unwrap_or_default();
    let grow = |[min, max]: [Vec3; 2], p: &Vec3| [min.min(*p), max.max(*p)];
    points.iter().fold([first; 2], grow)
}

/// What a collider around `points` is: its shape and offset, the numbers
/// as they are on an entity with this `scale`. `None` for a shape that
/// can't be put around them.
pub fn around(points: &[Vec3], scale: Vec3, how: As, solid: bool) -> Option<(Value, Vec3)> {
    let [min, max] = bounds(points);
    let (size, middle) = (max - min, (min + max) / 2.0);
    let by = scale.abs().max(Vec3::splat(1e-6));
    if points.len() < 2 || size.x <= 0.0 || size.y < 0.0 {
        return None;
    }
    let largest = if solid { by.max_element() } else { by.x.max(by.y) };
    let radius = points.iter().map(|p| p.distance(middle)).fold(0.0, f32::max);
    let long = if solid { 3 } else { 2 };
    let cuboid = || {
        let size = nums(&(size / by).to_array().map(neat)[..long]);
        Some(if solid {
            json!({ "Cuboid": { "size": size } })
        } else {
            json!({ "Rect": { "size": size } })
        })
    };
    let ball = || {
        let radius = json!({ "radius": num(neat(radius / largest)) });
        Some(if solid {
            json!({ "Sphere": radius })
        } else {
            json!({ "Circle": radius })
        })
    };
    let round = if solid { size.x.max(size.z) } else { size.x } / 2.0;
    let across = if solid { by.x.max(by.z) } else { by.x };
    let capsule = || {
        (size.y > round * 2.0 * 1.05).then(|| {
            let (high, wide) = (num(neat(size.y / by.y)), num(neat(round / across)));
            json!({ "Capsule": { "height": high, "radius": wide } })
        })
    };
    let cylinder = || {
        let (high, wide) = (num(neat(size.y / by.y)), num(neat(round / across)));
        (solid && size.y > 0.0).then(|| json!({ "Cylinder": { "height": high, "radius": wide } }))
    };
    // Whether it is round about its upright middle, as a barrel is: a box
    // has corners further out than its sides.
    let is_round = || {
        let off = |p: &Vec3| (*p - middle).with_y(0.0).length();
        let most = points.iter().map(off).fold(0.0, f32::max);
        most <= round * 1.05 && size.y > 0.0 && size.x.min(size.z) > size.x.max(size.z) * 0.9
    };
    // How far the corners stick out of the capsule.
    let sticks_out = || {
        let up = (size.y / 2.0 - round).max(0.0);
        let out = points.iter().map(|p| {
            let off = *p - middle;
            let near = Vec3::Y * off.y.clamp(-up, up);
            (off - near).length() - round
        });
        out.fold(0.0, f32::max) / round.max(1e-6)
    };
    let flat = || hull(&points.iter().map(|p| p.truncate()).collect::<Vec<_>>());
    let outline = || {
        let around = fewer(flat(), CORNERS);
        if solid || around.len() < 3 {
            return None;
        }
        let mut list: Vec<Value> = around
            .iter()
            .map(|p| nums(&((*p - middle.truncate()) / scale.truncate()).to_array().map(neat)))
            .collect();
        list.resize(CORNERS, nums(&[0.0, 0.0]));
        Some(json!({ "Polygon": { "points": list, "count": around.len() } }))
    };
    let shape = match how {
        As::Box => cuboid(),
        As::Ball => ball(),
        As::Capsule => capsule(),
        As::Cylinder => cylinder(),
        As::Outline => outline(),
        As::Best => {
            use std::f32::consts::PI;
            let fits = sticks_out() <= OUT;
            if solid {
                let volume = size.x * size.y * size.z;
                if radius.powi(3) * PI * 4.0 / 3.0 < volume * 0.7 {
                    ball()
                } else {
                    let or = capsule().filter(|_| fits);
                    or.or_else(|| cylinder().filter(|_| is_round())).or_else(cuboid)
                }
            } else {
                let room = [
                    size.x * size.y,
                    radius * radius * PI,
                    if fits && size.y > size.x * 1.05 {
                        size.x * size.y - size.x * size.x * (1.0 - PI / 4.0)
                    } else {
                        f32::INFINITY
                    },
                ];
                let least = room.iter().copied().fold(f32::INFINITY, f32::min);
                if least > area(&flat()) * 1.35 {
                    outline().or_else(cuboid)
                } else if least == room[0] {
                    cuboid()
                } else if least == room[1] {
                    ball()
                } else {
                    capsule()
                }
            }
        }
    }?;
    Some((shape, (middle / scale).map(neat_or_none)))
}

fn neat(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0 + 0.0
}

fn neat_or_none(v: f32) -> f32 {
    // A hair's breadth beside the middle is the middle.
    if v.is_finite() && v.abs() > 5e-4 { neat(v) } else { 0.0 }
}

/// What `id` shows as points in its own axes, and its scale. `None` while
/// it shows nothing, or that isn't loaded.
fn shown(level: &Level, id: Id, solid: bool) -> Option<(Vec<Vec3>, Vec3)> {
    let spot = level.stage_now()?.spot(id)?;
    if solid {
        let at = transform::world_3d(&level.doc, id)?;
        let body = spot.body.as_ref()?;
        let own = at.rotation.inverse();
        let points = body.shape.corners(&body.at).map(|p| own * (p - at.position)).collect();
        return Some((points, at.scale));
    }
    let at = transform::world_2d(&level.doc, id)?;
    let quad = spot.quad.as_ref()?;
    let own = Vec2::from_angle(-at.rotation);
    let points = quad.outline().into_iter().flatten();
    let points = points.map(|p| own.rotate(p - at.position).extend(0.0)).collect();
    Some((points, at.scale.extend(1.0)))
}

/// Component `name` of `id`, a collider with this `value`, around what the
/// entity shows. `None` for other components and where nothing is shown.
pub fn fitted(level: &Level, id: Id, name: &str, value: &Value, how: As) -> Option<Value> {
    let solid = match name {
        "Collider" => false,
        "Collider3D" => true,
        _ => return None,
    };
    let mut value = value.clone();
    if solid && how == As::Outline {
        let model = transform::whole(&level.doc, id, "Model")?;
        let file = model.get("mesh")?.as_str()?;
        value["shape"] = json!({ "Mesh": { "file": file, "convex": true, "scale": null } });
        value["offset"] = nums(&[0.0; 3]);
        return Some(value);
    }
    let (points, scale) = shown(level, id, solid)?;
    let (shape, offset) = around(&points, scale, how, solid)?;
    value["shape"] = shape;
    value["offset"] = nums(&offset.to_array()[..if solid { 3 } else { 2 }]);
    Some(value)
}

/// Fits the collider of each of `ids`; how many it could.
pub fn fit(level: &mut Level, catalog: &Catalog, ids: &[Id], name: &str, how: As) -> usize {
    let new: Vec<(Id, Value)> = ids
        .iter()
        .filter_map(|&id| {
            let value = components::value(catalog, &level.doc, id, name, false);
            Some((id, fitted(level, id, name, &value, how)?))
        })
        .collect();
    let count = new.len();
    if count > 0 {
        level.doc.edit("Fit Collider", |tx| {
            for (id, value) in new {
                components::put(tx, catalog, id, name, value);
            }
        });
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(list: &[(f32, f32)]) -> Vec<Vec3> {
        list.iter().map(|&(x, y)| vec3(x, y, 0.0)).collect()
    }

    fn best(list: &[(f32, f32)], scale: Vec3) -> (Value, Vec3) {
        around(&points(list), scale, As::Best, false).unwrap()
    }

    #[test]
    fn each_thing_gets_the_shape_that_leaves_the_least_room() {
        let crate_ = [(-8.0, -8.0), (8.0, -8.0), (8.0, 8.0), (-8.0, 8.0)];
        let (shape, offset) = best(&crate_, vec3(2.0, 1.0, 1.0));
        assert_eq!(shape, json!({ "Rect": { "size": [8.0, 16.0] } }), "as large as scaled");
        assert_eq!(offset, Vec3::ZERO);
        let around_ = |middle: Vec2, r: f32| {
            (0..32).map(move |i| (middle + Vec2::from_angle(i as f32 / 32.0 * std::f32::consts::TAU) * r).into())
        };
        let coin: Vec<(f32, f32)> = around_(vec2(3.0, 0.0), 10.0).collect();
        let (shape, offset) = best(&coin, Vec3::ONE);
        assert_eq!(shape, json!({ "Circle": { "radius": 10.0 } }));
        assert_eq!(offset, vec3(3.0, 0.0, 0.0));
        let hero: Vec<(f32, f32)> = around_(vec2(0.0, -10.0), 5.0)
            .chain(around_(vec2(0.0, 10.0), 5.0))
            .collect();
        let (shape, _) = best(&hero, Vec3::ONE);
        assert_eq!(shape, json!({ "Capsule": { "height": 30.0, "radius": 5.0 } }));
        let ramp = [(0.0, 0.0), (40.0, 0.0), (0.0, 20.0)];
        let (shape, _) = best(&ramp, Vec3::ONE);
        assert_eq!(shape["Polygon"]["count"], 3);
    }

    #[test]
    fn a_barrel_gets_a_cylinder_and_a_pillar_with_corners_a_box() {
        let stack = |sides: usize, turn: f32| -> Vec<Vec3> {
            let angle = |i: usize| (i as f32 / sides as f32) * std::f32::consts::TAU + turn;
            let ring = |y: f32| (0..sides).map(move |i| vec3(angle(i).cos() * 0.5, y, angle(i).sin() * 0.5));
            ring(0.0).chain(ring(3.0)).collect()
        };
        let best = |points: &[Vec3]| around(points, vec3(1.0, 2.0, 1.0), As::Best, true).unwrap();
        let (shape, offset) = best(&stack(24, 0.0));
        assert_eq!(shape, json!({ "Cylinder": { "height": 1.5, "radius": 0.5 } }));
        assert_eq!(offset.y, 0.75);
        let (shape, _) = best(&stack(4, std::f32::consts::FRAC_PI_4));
        assert!(shape.get("Cuboid").is_some(), "{shape}");
        let flat = points(&[(0.0, 0.0), (9.0, 1.0)]);
        assert!(around(&flat, Vec3::ONE, As::Cylinder, false).is_none(), "not in 2D");
    }

    #[test]
    fn an_outline_with_few_corners_leaves_nothing_out() {
        let round: Vec<Vec2> = (0..40)
            .map(|i| Vec2::from_angle(i as f32 / 40.0 * std::f32::consts::TAU) * vec2(20.0, 9.0))
            .collect();
        let few = fewer(hull(&round), CORNERS);
        assert_eq!(few.len(), CORNERS);
        let with_all = hull(&few.iter().chain(&round).copied().collect::<Vec<_>>());
        assert!((area(&with_all) - area(&few)).abs() < 0.1, "all inside");
        assert!(area(&few) < area(&hull(&round)) * 1.15, "and close");
    }
}
