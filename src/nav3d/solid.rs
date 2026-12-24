//! The inside of solid shapes.
//!
//! The baker knows surfaces only: the floor in a box that is higher than an
//! agent would be a room. Ceilings in it, too low to stand under, close it.

use super::{NavBakeSettings, NavSource};
use glam::{DVec3, Vec3};
use std::f64::consts::PI;

/// A closed shape too high to have no room in it.
struct Solid<'a> {
    source: &'a NavSource,
    bottom: f64,
    top: f64,
}

/// The ceilings for the insides of those of `sources` that are solid, each
/// with the number of the source it is in.
pub(super) fn ceilings(sources: &[NavSource], s: &NavBakeSettings) -> Vec<(usize, [Vec3; 3])> {
    let mut out = Vec::new();
    // One cell less than an agent needs. With one cell, nothing is too low.
    let cells = f64::from((s.agent_height / s.cell_height).ceil()) - 1.0;
    let step = cells * f64::from(s.cell_height);
    if cells < 1.0 {
        return out;
    }
    let boxes: Vec<(Vec3, Vec3)> = sources.iter().map(|source| bounds(&source.triangles)).collect();
    for (i, source) in sources.iter().enumerate() {
        let (min, max) = boxes[i];
        let Some(solid) = Solid::of(source, min, max, step) else {
            continue;
        };
        // Only where there is something to stand on.
        let mut floors = (f64::INFINITY, f64::NEG_INFINITY);
        for (j, (a, b)) in boxes.iter().enumerate() {
            if i != j && a.cmple(max).all() && b.cmpge(min).all() {
                floors = (floors.0.min(a.y.into()), floors.1.max(b.y.into()));
            }
        }
        let first = ((floors.0 - solid.bottom) / step).floor().max(0.0) + 1.0;
        let mut y = solid.bottom + first * step;
        // The lowest may lie on the floor and be one with it, so one more.
        while y < solid.top && y <= floors.1 + 2.0 * step {
            solid.ceiling(y, |triangle| out.push((i, triangle)));
            y += step;
        }
    }
    out
}

fn bounds(triangles: &[[Vec3; 3]]) -> (Vec3, Vec3) {
    let none = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    triangles
        .iter()
        .flatten()
        .fold(none, |(min, max), &p| (min.min(p), max.max(p)))
}

impl<'a> Solid<'a> {
    /// `source` as one, if it is higher than `step` and a closed surface that
    /// can be seen whole from its middle, as every convex shape can. A hall
    /// with a door isn't closed, and a room's walls face its middle.
    fn of(source: &'a NavSource, min: Vec3, max: Vec3, step: f64) -> Option<Self> {
        let (bottom, top) = (f64::from(min.y), f64::from(max.y));
        // Not for no triangles either.
        if top.partial_cmp(&(bottom + step)) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        let corners = source.triangles.as_flattened();
        let middle = corners.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / corners.len() as f64;
        let size = (max - min).max_element();
        let rounding = f64::from(size * 1e-6 + min.abs().max(max.abs()).max_element() * f32::EPSILON * 2.0);
        let least = -rounding * f64::from(size).powi(2);
        // How much of what is around the middle the triangles cover.
        let mut covered = 0.0;
        for triangle in &source.triangles {
            let [a, b, c] = triangle.map(|p| p.as_dvec3() - middle);
            let volume = a.dot(b.cross(c));
            if volume < least {
                return None;
            }
            let (la, lb, lc) = (a.length(), b.length(), c.length());
            let around = la * lb * lc + a.dot(b) * lc + a.dot(c) * lb + b.dot(c) * la;
            covered += 2.0 * volume.atan2(around);
        }
        ((covered - 4.0 * PI).abs() < 1e-4).then_some(Self { source, bottom, top })
    }

    /// The shape's cut at the height `y` as triangles that face down, none
    /// where the cut can't be seen whole from its middle.
    fn ceiling(&self, y: f64, mut out: impl FnMut([Vec3; 3])) {
        // Where the triangles pass through, and which way they face there.
        let mut edges = Vec::new();
        for triangle in &self.source.triangles {
            let p = triangle.map(|p| p.as_dvec3());
            let above = p.map(|p| p.y > y);
            // The corner that is alone on its side.
            let Some(alone) = (0..3).find(|&i| above[i] != above[(i + 1) % 3] && above[i] != above[(i + 2) % 3]) else {
                continue;
            };
            let from = p[alone];
            let at = |to: DVec3| from + (to - from) * ((y - from.y) / (to.y - from.y));
            let out = (p[1] - p[0]).cross(p[2] - p[0]);
            edges.push((at(p[(alone + 1) % 3]), at(p[(alone + 2) % 3]), out));
        }
        let middle = edges.iter().map(|(a, b, _)| a + b).sum::<DVec3>() / (2 * edges.len().max(1)) as f64;
        // From the middle, `None` for a triangle that only touches the cut.
        let facing = |(a, b, out): &(DVec3, DVec3, DVec3)| {
            let out = DVec3::new(out.x, 0.0, out.z);
            (a.distance_squared(*b) > 1e-12).then(|| out.dot(*a - middle) > 0.0)
        };
        if edges.iter().any(|edge| facing(edge) == Some(false)) {
            return;
        }
        for (a, b, _) in edges {
            let up = (a - middle).cross(b - middle).y > 0.0;
            let (a, b) = if up { (b, a) } else { (a, b) };
            out([middle, a, b].map(|p| p.as_vec3()));
        }
    }
}
