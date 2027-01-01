//! The level's standing colliders as triangles, for baking a navigation mesh.

use super::{Collider3D, RigidBody3D, TerrainCollider};
use crate::collision::BodyKind;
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
            let parts = ctx.physics3d.surface_of(&c, t.position, t.rotation);
            if parts.is_empty() {
                return Vec::new();
            }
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
