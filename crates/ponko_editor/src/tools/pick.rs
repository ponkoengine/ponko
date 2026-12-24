//! What is under the pointer or inside a rectangle, as it is drawn: the
//! triangles of models, and the pixels of images that can be seen.

use std::collections::HashSet;

use ponko::prelude::*;

use super::View;
use super::gizmo::{self, Ray};
use super::guides::Area;
use crate::document::{Document, Id};
use crate::ids::Ids;
use crate::marks::{Mark, RADIUS};
use crate::places::{Spot, bounds};
use crate::shapes::Hit;
use crate::stage::{Place, Stage};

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
    let lines = super::path::under(view, at).filter(|&id| may(id));
    hits.extend(lines.enumerate().map(|(i, id)| (f32::MIN, i, id)));
    let ids = view.doc.ids();
    if view.is_solid() {
        let ray = view.ray(at);
        for (i, id, spot) in all(view) {
            let Some(body) = &spot.body else { continue };
            // The sphere around it first: it costs next to nothing.
            if ray.sphere(body.center, body.radius).is_some()
                && may(id)
                && let Some(hit) = body.shape.hit(&body.at, ray.from, ray.dir)
            {
                hits.push((hit.distance, i, id));
            }
        }
        let scattered = view.stage.scatter_at(at).filter(|&(_, id)| may(id));
        hits.extend(scattered.map(|(far, id)| (far, 0, id)));
    } else {
        let world = view.world_2d(at);
        let room = BESIDE / view.camera.zoom;
        let mut beside = Vec::new();
        for (i, id, spot) in all(view) {
            let Some(quad) = &spot.quad else { continue };
            if spot.backdrop.is_some() && !view.options.backdrops {
                continue;
            }
            let world = if view.selection.contains(id) {
                world
            } else {
                spot.unmoved(world, view.camera.center)
            };
            let [min, max] = quad.bounds();
            if world.cmplt(min - room).any() || world.cmpgt(max + room).any() || !may(id) {
                continue;
            }
            // Of the same height, the later one is drawn on top.
            let hit = (-quad.z, ids.len() - i, id);
            if quad.hit(world) {
                hits.push(hit);
            } else {
                beside.push((quad, hit, world));
            }
        }
        if hits.is_empty() {
            let around = (0..8).map(|k| Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4) * room);
            let around: Vec<Vec2> = around.collect();
            let near = beside
                .into_iter()
                .filter(|(quad, _, world)| around.iter().any(|off| quad.hit(*world + *off)));
            hits.extend(near.map(|(_, hit, _)| hit));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut seen = HashSet::new();
    let ids = hits.into_iter().map(|(_, _, id)| id);
    ids.filter(|id| seen.insert(*id)).collect()
}

/// The part of instance `id` at point `at` of the view, by its name in the
/// prefab; none if that is its root.
pub fn part(view: &View, at: Vec2, id: Id) -> Option<String> {
    let ray = view.ray(at);
    let world = view.world_2d(at);
    let depth = |spot: &Spot| {
        if view.is_solid() {
            let body = spot.body.as_ref()?;
            Some(body.shape.hit(&body.at, ray.from, ray.dir)?.distance)
        } else {
            spot.quad.as_ref().filter(|quad| quad.hit(world)).map(|quad| -quad.z)
        }
    };
    let root = view.stage.spot(id).and_then(depth).unwrap_or(f32::INFINITY);
    let parts = view.stage.named_parts(id);
    let parts = parts.filter_map(|(name, spot)| Some((depth(spot)?, name)));
    let first = parts.min_by(|a, b| a.0.total_cmp(&b.0))?;
    (first.0 <= root).then(|| first.1.to_string())
}

/// The first surface of what `may` be that `ray` meets, and which way it
/// faces.
pub fn surface(doc: &Document, stage: &Stage, ray: &Ray, may: impl Fn(Id) -> bool) -> Option<(Vec3, Vec3)> {
    let (_, hit) = hit(doc, stage, ray, may)?;
    Some((ray.at(hit.distance), hit.normal))
}

/// How high the terrain is above or below `at`, of those that `may` be.
pub fn terrain(doc: &Document, stage: &Stage, at: Vec3, may: impl Fn(Id) -> bool) -> Option<f32> {
    let down = Ray::new(at.with_y(at.y + 1000.0), Vec3::NEG_Y);
    let ground = |id| doc.component(id, "TerrainFile").is_some() && may(id);
    surface(doc, stage, &down, ground).map(|(at, _)| at.y)
}

/// The first of what `may` be that `ray` meets, and where.
pub fn hit(doc: &Document, stage: &Stage, ray: &Ray, may: impl Fn(Id) -> bool) -> Option<(Id, Hit)> {
    let mut best: Option<(Id, Hit)> = None;
    for &id in doc.ids() {
        for body in stage.shown([id]).filter_map(|spot| spot.body.as_ref()) {
            let near = ray.sphere(body.center, body.radius);
            if near.is_some_and(|near| best.is_none_or(|(_, b)| near < b.distance))
                && may(id)
                && let Some(hit) = body.shape.hit(&body.at, ray.from, ray.dir)
                && best.is_none_or(|(_, b)| hit.distance < b.distance)
            {
                best = Some((id, hit));
            }
        }
    }
    best
}

/// A model with more corners than this counts as its box.
const CORNERS: usize = 50_000;

fn corners_of(spot: &Spot, solid: bool) -> Vec<Vec3> {
    match (&spot.body, &spot.quad) {
        (Some(body), _) if solid && body.shape.corner_count() > CORNERS => body.shape.box_corners(&body.at).to_vec(),
        (Some(body), _) if solid => body.shape.corners(&body.at).collect(),
        (_, Some(quad)) if !solid => quad.corners.iter().map(|p| p.extend(0.0)).collect(),
        _ => Vec::new(),
    }
}

/// The corner nearest to point `at` of the view, at most `reach` points
/// away, of what `may` be. Of several there, the one in front.
pub fn corner(view: &View, at: Vec2, reach: f32, may: impl Fn(Id) -> bool) -> Option<Vec3> {
    let solid = view.is_solid();
    let eye = view.camera.eye();
    let mut best: Option<((f32, f32), Vec3)> = None;
    for (_, id, spot) in all(view) {
        if !may(id) {
            continue;
        }
        if let (true, Some(body)) = (solid && reach.is_finite(), &spot.body) {
            // Far beside the pointer: most of a level.
            let around = body.radius / gizmo::point_size(&view.lens, body.center);
            let middle = view.project_point(body.center);
            if middle.is_some_and(|middle| middle.distance(at) > around * 1.5 + reach) {
                continue;
            }
        }
        let of_tile = if solid {
            None
        } else {
            view.stage.tile_corner(id, view.world_2d(at))
        };
        let of_tile = of_tile.map(|corner| corner.extend(0.0));
        for corner in corners_of(spot, solid).into_iter().chain(of_tile) {
            let Some(there) = view.project_point(corner) else {
                continue;
            };
            let distance = there.distance(at);
            // Within two points of each other, it is the depth that counts.
            let order = (
                (distance / 2.0).floor(),
                if solid { corner.distance(eye) } else { distance },
            );
            if distance <= reach && best.is_none_or(|(b, _)| order < b) {
                best = Some((order, corner));
            }
        }
    }
    best.map(|(_, corner)| corner)
}

/// The nearest point to point `at` of the view on an edge of something, at
/// most `reach` points away. Of those near it the one straight across from
/// `from` comes first: that is how wide a gap is.
pub fn edge(view: &View, at: Vec2, reach: f32, from: Option<Vec3>, may: impl Fn(Vec3) -> bool) -> Option<Vec3> {
    let ray = view.ray(at);
    let mut best: Option<(f32, Vec3)> = None;
    let mut offer = |a: Vec3, b: Vec3| {
        let near = on_line(&ray, view.is_solid(), a, b);
        let across = from.map(|from| nearest_on(from, a, b)).filter(|_| {
            // Not along the edge that is measured from.
            from.is_some_and(|from| nearest_on(from, a, b).distance(from) > 1e-3)
        });
        for (point, more) in [(Some(near), 0.0), (across, reach / 2.0)] {
            let Some(point) = point else { continue };
            let Some(there) = view.project_point(point) else {
                continue;
            };
            let distance = there.distance(at) - more;
            if distance <= reach && best.is_none_or(|(b, _)| distance < b) && may(point) {
                best = Some((distance, point));
            }
        }
    };
    for (.., spot) in all(view) {
        match (&spot.body, &spot.quad) {
            (Some(body), _) if view.is_solid() => {
                let around = body.radius / gizmo::point_size(&view.lens, body.center);
                let middle = view.project_point(body.center);
                if middle.is_some_and(|middle| middle.distance(at) > around * 1.5 + reach) {
                    continue;
                }
                if body.shape.edge_count() <= CORNERS {
                    body.shape.creases(&body.at, &mut offer);
                }
            }
            (_, Some(quad)) if !view.is_solid() => {
                for i in 0..4 {
                    offer(quad.corners[i].extend(0.0), quad.corners[(i + 1) % 4].extend(0.0));
                }
            }
            _ => {}
        }
    }
    best.map(|(_, point)| point)
}

/// The point between `a` and `b` nearest to `point`.
fn nearest_on(point: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let along = b - a;
    let part = (point - a).dot(along) / along.length_squared().max(1e-12);
    a + along * part.clamp(0.0, 1.0)
}

/// The point between `a` and `b` nearest to `ray`.
fn on_line(ray: &Ray, solid: bool, a: Vec3, b: Vec3) -> Vec3 {
    if !solid {
        return nearest_on(ray.from.truncate().extend(0.0), a, b);
    }
    // Seen along the ray, both are flat.
    let flat = |v: Vec3| v - ray.dir * v.dot(ray.dir);
    let (from, to) = (flat(a - ray.from), flat(b - ray.from));
    let part = -from.dot(to - from) / (to - from).length_squared().max(1e-12);
    a + (b - a) * part.clamp(0.0, 1.0)
}

/// How low and how high what is seen of `ids` in 3D reaches.
pub fn heights(stage: &Stage, ids: &Ids) -> Option<[f32; 2]> {
    let corners = stage.shown(ids.iter().copied()).flat_map(|spot| corners_of(spot, true));
    let heights = corners.map(|corner| [corner.y; 2]);
    heights.reduce(|[low, high], [a, b]| [low.min(a), high.max(b)])
}

/// The box around what is seen of `ids` in 2D.
pub fn area(stage: &Stage, ids: impl IntoIterator<Item = Id>) -> Option<Area> {
    let quads = stage.shown(ids).filter_map(|spot| spot.quad.as_ref());
    let corners: Vec<Vec2> = quads.flat_map(|quad| quad.corners).collect();
    let [min, max] = bounds(&corners);
    (!corners.is_empty()).then_some(Area { min, max })
}

/// The boxes around what `may` be and is in sight in 2D.
pub fn areas(view: &View, may: impl Fn(Id) -> bool) -> Vec<Area> {
    let [min, max] = bounds(&[view.world_2d(Vec2::ZERO), view.world_2d(view.size())]);
    let ids = view.doc.ids().iter().copied().filter(|&id| may(id));
    let areas = ids.filter_map(|id| area(view.stage, [id]));
    areas
        .filter(|a| a.min.cmplt(max).all() && a.max.cmpgt(min).all())
        .collect()
}

/// Whether `id` is most of what is seen in 3D, as a ground is.
pub fn fills(view: &View, id: Id) -> bool {
    let size = view.size();
    view.stage
        .shown([id])
        .filter_map(|spot| spot.body.as_ref())
        .any(|body| {
            let corners = body.shape.box_corners(&body.at).map(|p| view.project_point(p));
            // A corner behind the camera: one stands on it, or in it.
            let Some(corners) = corners.into_iter().collect::<Option<Vec<Vec2>>>() else {
                return true;
            };
            let [min, max] = bounds(&corners);
            (max - min).cmpgt(size * 0.6).any()
        })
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
                let reach = body.radius / gizmo::point_size(&view.lens, body.center);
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
                // A backdrop lies under all of it.
                spot.quad.is_some() && spot.backdrop.is_none()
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
