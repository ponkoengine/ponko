//! The level's standing colliders as triangles, for baking a navigation mesh.

use super::streaming::triangles_of;
use super::{BodyKind, Collider3D, RigidBody3D, TerrainCollider, from_rp, rp, to_rp};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::nav::{NavArea, NavSource, NavZone};
use glam::{Vec2, Vec3};

/// A source for each solid collider that stands still (for each part of a
/// compound one), in the order of the world's entities, as the kind of ground
/// its entity's [`NavArea`] says. A sensor with one is a zone.
pub(crate) fn level_sources(ctx: &mut Ctx) -> Vec<NavSource> {
    // A block map spawned in this tick is solid only once this has run.
    crate::blocks::follow(ctx);
    let mut standing: Vec<(Transform3D, Collider3D, Option<NavArea>)> = Vec::new();
    ctx.world
        .query::<(&Transform3D, &Collider3D, Option<&RigidBody3D>, Option<&NavArea>)>()
        .for_each(|(t, c, body, area)| {
            if (!c.sensor || area.is_some()) && body.is_none_or(|b| b.kind == BodyKind::Fixed) {
                standing.push((*t, c.at_scale(t.scale), area.copied()));
            }
        });
    ctx.world
        .query::<(&Transform3D, &TerrainCollider, Option<&NavArea>)>()
        .for_each(|(t, c, area)| standing.push((*t, Collider3D::scaled_mesh(c.mesh, t.scale), area.copied())));
    standing
        .into_iter()
        .flat_map(|(t, c, area)| {
            let Some((shape, offset)) = ctx.physics3d.shape_of(&c) else {
                return Vec::new();
            };
            let offset = c.offset + offset;
            let mut parts = Vec::new();
            surface(&shape, &|p| t.position + t.rotation * (offset + p), &mut parts);
            let area = area.unwrap_or_default();
            if c.sensor {
                return zone_around(&parts.concat(), area)
                    .map(NavSource::zone)
                    .into_iter()
                    .collect();
            }
            let source = |triangles| NavSource {
                triangles,
                area,
                zones: Vec::new(),
            };
            parts.into_iter().map(source).collect()
        })
        .collect()
}

/// The zone a sensor of these triangles is.
fn zone_around(triangles: &[[Vec3; 3]], area: NavArea) -> Option<NavZone> {
    let corners = || triangles.iter().flatten();
    let outline: Vec<Vec2> = corners().map(|p| Vec2::new(p.x, p.z)).collect();
    let bottom = corners().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let top = corners().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    NavZone::convex(&outline, bottom, top, area)
}

/// The triangles of `shape`, or of each part of a compound one, each corner
/// where `place` puts it.
fn surface(shape: &rp::SharedShape, place: &dyn Fn(Vec3) -> Vec3, out: &mut Vec<Vec<[Vec3; 3]>>) {
    if let Some(parts) = shape.as_compound() {
        for (pose, part) in parts.shapes() {
            surface(part, &|p| place(from_rp(pose.transform_point(to_rp(p)))), out);
        }
        return;
    }
    let found = match shape.as_heightfield() {
        Some(ground) => Some(ground.to_trimesh()),
        None => triangles_of(shape),
    };
    let Some((corners, faces)) = found else { return };
    let triangle = |f: &[u32; 3]| f.map(|i| place(from_rp(corners[i as usize])));
    out.push(faces.iter().map(triangle).collect());
}
