//! What is under the pointer or inside a rectangle, as it is drawn: the
//! triangles of models, and the pixels of images that can be seen.

use std::collections::HashSet;

use ponko::prelude::*;

use super::View;
use super::gizmo3d::ray_sphere;
use crate::document::Id;
use crate::marks::{Mark, RADIUS};
use crate::places::Spot;
use crate::stage::Place;

/// How far from its icon a click still means an entity, in points.
const NEAR: f32 = RADIUS + 2.0;
/// How far beside a thin or small sprite a click still means it.
const BESIDE: f32 = 4.0;

/// The icon at point `at` of the view.
pub fn mark<'v>(view: &'v View, at: Vec2) -> Option<&'v Mark> {
    let near = view.marks.iter().filter(|m| m.at.distance(at) <= NEAR);
    near.min_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at)))
}

/// Everything there is to see with the entity it belongs to and its place
/// in the level: the parts of a prefab stand for the whole.
fn all<'v>(view: &'v View) -> impl Iterator<Item = (usize, Id, &'v Spot)> {
    let ids = view.doc.ids().iter().enumerate();
    ids.flat_map(|(i, &id)| view.stage.shown([id]).map(move |spot| (i, id, spot)))
}

/// Everything under point `at` of the view that isn't locked, front to
/// back.
pub fn under(view: &View, at: Vec2) -> Vec<Id> {
    under_that(view, at, |id| !view.locked.contains(&id))
}

/// Everything under point `at` that `may` be, front to back.
pub fn under_that(view: &View, at: Vec2, may: impl Fn(Id) -> bool) -> Vec<Id> {
    let mut hits: Vec<(f32, usize, Id)> = Vec::new();
    // Icons are drawn over everything, and are small: they come first.
    if let Some(mark) = mark(view, at) {
        let there = mark.ids.iter().copied().filter(|&id| may(id));
        hits.extend(there.enumerate().map(|(i, id)| (f32::NEG_INFINITY, i, id)));
    }
    let ids = view.doc.ids();
    if view.is_solid() {
        let ray = view.ray(at);
        for (i, id, spot) in all(view) {
            let Some(body) = &spot.body else { continue };
            // The sphere around it first: it costs next to nothing.
            if ray_sphere(&ray, body.center, body.radius).is_some()
                && may(id)
                && let Some(hit) = body.shape.hit(&body.at, ray.from, ray.dir)
            {
                hits.push((hit.distance, i, id));
            }
        }
    } else {
        let world = view.world_2d(at);
        let room = BESIDE / view.camera.zoom;
        let mut beside = Vec::new();
        for (i, id, spot) in all(view) {
            let Some(quad) = &spot.quad else { continue };
            let [min, max] = quad.bounds();
            if world.cmplt(min - room).any() || world.cmpgt(max + room).any() || !may(id) {
                continue;
            }
            // Of the same height, the later one is drawn on top.
            let hit = (-quad.z, ids.len() - i, id);
            if quad.hit(world) {
                hits.push(hit);
            } else {
                beside.push((quad, hit));
            }
        }
        if hits.is_empty() {
            let around = (0..8).map(|k| Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4) * room);
            let around: Vec<Vec2> = around.map(|off| world + off).collect();
            let near = beside
                .into_iter()
                .filter(|(quad, _)| around.iter().any(|p| quad.hit(*p)));
            hits.extend(near.map(|(_, hit)| hit));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut seen = HashSet::new();
    let ids = hits.into_iter().map(|(_, _, id)| id);
    ids.filter(|id| seen.insert(*id)).collect()
}

/// The first surface under point `at` of a 3D view, and which way it faces;
/// `skip` leaves out what is being moved.
pub fn surface(view: &View, at: Vec2, skip: impl Fn(Id) -> bool) -> Option<(Vec3, Vec3)> {
    let ray = view.ray(at);
    let mut best: Option<crate::shapes::Hit> = None;
    for (_, id, spot) in all(view) {
        let Some(body) = &spot.body else { continue };
        if ray_sphere(&ray, body.center, body.radius).is_some_and(|near| best.is_none_or(|b| near < b.distance))
            && !skip(id)
            && let Some(hit) = body.shape.hit(&body.at, ray.from, ray.dir)
            && best.is_none_or(|b| hit.distance < b.distance)
        {
            best = Some(hit);
        }
    }
    best.map(|hit| (ray.at(hit.distance), hit.normal))
}

/// The entities in the rectangle from `a` to `b` of the view: those that
/// are all in it, or with `touching` those with an edge in it, too. What
/// lies under all of it, as a ground does, isn't meant.
pub fn in_rect(view: &View, a: Vec2, b: Vec2, touching: bool) -> Vec<Id> {
    let rect = [a.min(b), a.max(b)];
    let mut found: Vec<Id> = Vec::new();
    for mark in view.marks {
        if inside(rect, mark.at) {
            found.extend(mark.ids.iter().filter(|id| !view.locked.contains(id)));
        }
    }
    let project = |at: Vec3| view.project(Place::Solid(at));
    let hit = |spot: &Spot| {
        if let (Some(quad), false) = (&spot.quad, view.is_solid()) {
            let points = quad.corners.map(|at| view.camera.to_view(at, view.size()));
            let edges = || (0..4).any(|i| crosses(rect, points[i], points[(i + 1) % 4]));
            points.iter().all(|p| inside(rect, *p)) || (touching && edges())
        } else if let (Some(body), true) = (&spot.body, view.is_solid()) {
            // Far beside the rectangle: most of a level.
            let far = project(body.center).is_some_and(|at| {
                let reach = body.radius / super::gizmo3d::pixel_size(&view.lens, body.center);
                let nearest = at.clamp(rect[0], rect[1]);
                nearest.distance(at) > reach * 1.5 + 8.0
            });
            let within = |at: Vec3| project(at).is_some_and(|at| inside(rect, at));
            let mut edge = false;
            if !far && touching {
                body.shape.outline(&body.at, view.camera.eye(), |a, b| {
                    if !edge && let (Some(a), Some(b)) = (project(a), project(b)) {
                        edge = crosses(rect, a, b);
                    }
                });
            }
            !far && (edge
                || body.shape.box_corners(&body.at).into_iter().all(within)
                || body.shape.corners(&body.at).all(within))
        } else {
            false
        }
    };
    for &id in view.doc.ids().iter().filter(|id| !view.locked.contains(id)) {
        let seen = |spot: &&Spot| {
            if view.is_solid() {
                spot.body.is_some()
            } else {
                spot.quad.is_some()
            }
        };
        let mut parts = view.stage.shown([id]).filter(seen).peekable();
        // All of it, or some.
        if parts.peek().is_some() && if touching { parts.any(hit) } else { parts.all(hit) } {
            found.push(id);
        }
    }
    found
}

fn inside(rect: [Vec2; 2], at: Vec2) -> bool {
    at.cmpge(rect[0]).all() && at.cmple(rect[1]).all()
}

/// Whether some of the line from `a` to `b` is in the rectangle.
fn crosses(rect: [Vec2; 2], a: Vec2, b: Vec2) -> bool {
    let (mut from, mut to) = (0.0f32, 1.0f32);
    let along = b - a;
    for i in 0..2 {
        if along[i].abs() < 1e-6 {
            if a[i] < rect[0][i] || a[i] > rect[1][i] {
                return false;
            }
            continue;
        }
        let (s, t) = ((rect[0][i] - a[i]) / along[i], (rect[1][i] - a[i]) / along[i]);
        from = from.max(s.min(t));
        to = to.min(s.max(t));
    }
    from <= to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_through_a_rectangle_touches_it_and_one_around_it_does_not() {
        let rect = [vec2(10.0, 10.0), vec2(20.0, 20.0)];
        assert!(crosses(rect, vec2(0.0, 15.0), vec2(40.0, 15.0)), "right through");
        assert!(crosses(rect, vec2(12.0, 12.0), vec2(13.0, 18.0)), "inside");
        assert!(!crosses(rect, vec2(0.0, 15.0), vec2(9.0, 15.0)), "ends before it");
        assert!(!crosses(rect, vec2(0.0, 25.0), vec2(25.0, 50.0)), "passes a corner");
        let ground = [
            vec2(-90.0, -90.0),
            vec2(90.0, -90.0),
            vec2(90.0, 90.0),
            vec2(-90.0, 90.0),
        ];
        let touched = (0..4).any(|i| crosses(rect, ground[i], ground[(i + 1) % 4]));
        assert!(!touched, "it lies under all of it");
    }
}
