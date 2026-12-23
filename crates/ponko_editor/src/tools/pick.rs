//! Which entity is under the pointer, or inside a rectangle.

use ponko::prelude::*;

use super::View;
use super::gizmo3d::ray_sphere;
use crate::document::Id;
use crate::stage::Place;
use crate::transform;

/// How far from an icon a click still means it, in points.
const NEAR: f32 = 13.0;

/// Everything under point `at` of the view, front to back.
pub fn under(view: &mut View, at: Vec2) -> Vec<Id> {
    let mut hits: Vec<(f32, usize, Id)> = Vec::new();
    // Icons are drawn over everything, and are small: they come first.
    for (i, mark) in view.marks.iter().enumerate() {
        if let Some(point) = view.project(mark.at)
            && point.distance(at) <= NEAR
        {
            hits.push((f32::NEG_INFINITY, i, mark.id));
        }
    }
    let ids = view.doc.ids().to_vec();
    if view.is_solid() {
        let ray = view.ray(at);
        for (i, id) in ids.into_iter().enumerate() {
            if view.hidden.contains(&id) {
                continue;
            }
            // The sphere around it first: it costs next to nothing.
            let Some((center, radius)) = view.stage.sphere(view.doc, id) else {
                continue;
            };
            if ray_sphere(&ray, center, radius).is_none() {
                continue;
            }
            let Some(place) = transform::world_3d(view.doc, id) else {
                continue;
            };
            let shape = view.stage.shape(view.doc, id);
            if let Some(distance) = shape.and_then(|shape| shape.hit(&place, ray.from, ray.dir)) {
                hits.push((distance, i, id));
            }
        }
    } else {
        let world = view.world_2d(at);
        let count = ids.len();
        for (i, id) in ids.into_iter().enumerate() {
            if view.hidden.contains(&id) {
                continue;
            }
            let Some(quad) = view.stage.quad_2d(view.doc, id) else {
                continue;
            };
            if inside(&quad, world) {
                let z = view.doc.component(id, "Sprite").and_then(|s| s.get("z")?.as_f64());
                // Of the same height, the later one is drawn on top.
                hits.push((-z.unwrap_or(0.0) as f32, count - i, id));
            }
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|(_, _, id)| id).collect()
}

/// Whether `point` is in the convex shape `corners` go around.
fn inside(corners: &[Vec2; 4], point: Vec2) -> bool {
    let side = |i: usize| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        (b - a).perp_dot(point - a)
    };
    let sides = [side(0), side(1), side(2), side(3)];
    sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
}

/// The entities whose middle or picture touches the rectangle from `a` to
/// `b` of the view.
pub fn in_rect(view: &mut View, a: Vec2, b: Vec2) -> Vec<Id> {
    let (min, max) = (a.min(b), a.max(b));
    let touches = |points: &[Vec2]| {
        let low = points.iter().copied().fold(Vec2::INFINITY, Vec2::min);
        let high = points.iter().copied().fold(Vec2::NEG_INFINITY, Vec2::max);
        low.x <= max.x && high.x >= min.x && low.y <= max.y && high.y >= min.y
    };
    let marks: Vec<Id> = view
        .marks
        .iter()
        .filter(|m| view.project(m.at).is_some_and(|at| touches(&[at])))
        .map(|m| m.id)
        .collect();
    let mut found = marks;
    for id in view.doc.ids().to_vec() {
        if view.hidden.contains(&id) {
            continue;
        }
        let hit = if view.is_solid() {
            // The middle must be inside: grounds are everywhere.
            let middle = view.stage.sphere(view.doc, id).map(|(center, _)| center);
            middle
                .and_then(|at| view.project(Place::Solid(at)))
                .is_some_and(|at| touches(&[at]))
        } else {
            let quad = view.stage.quad_2d(view.doc, id);
            quad.is_some_and(|quad| touches(&quad.map(|at| view.camera.to_view(at, view.size()))))
        };
        if hit {
            found.push(id);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_square_is_hit_where_it_is() {
        let turned = [vec2(0.0, -2.0), vec2(2.0, 0.0), vec2(0.0, 2.0), vec2(-2.0, 0.0)];
        assert!(inside(&turned, vec2(0.5, 0.5)));
        assert!(!inside(&turned, vec2(1.8, 1.8)), "only in its box");
        let mirrored = [turned[3], turned[2], turned[1], turned[0]];
        assert!(inside(&mirrored, vec2(0.5, 0.5)), "flipped by a negative scale");
    }
}
