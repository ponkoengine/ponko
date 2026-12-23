//! The level's standing colliders as triangles, for baking a navigation mesh.

use super::streaming::triangles_of;
use super::{BodyKind, Collider3D, RigidBody3D, TerrainCollider, from_rp, rp, to_rp};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::nav::NavSource;
use glam::Vec3;

/// A source for each solid collider that stands still, in the order of the
/// world's entities.
pub(crate) fn level_sources(ctx: &mut Ctx) -> Vec<NavSource> {
    let mut standing: Vec<(Transform3D, Collider3D)> = Vec::new();
    ctx.world
        .query::<(&Transform3D, &Collider3D, Option<&RigidBody3D>)>()
        .for_each(|(t, c, body)| {
            if !c.sensor && body.is_none_or(|b| b.kind == BodyKind::Fixed) {
                standing.push((*t, c.at_scale(t.scale)));
            }
        });
    ctx.world
        .query::<(&Transform3D, &TerrainCollider)>()
        .for_each(|(t, c)| standing.push((*t, Collider3D::scaled_mesh(c.mesh, t.scale))));
    standing
        .into_iter()
        .filter_map(|(t, c)| {
            let (shape, offset) = ctx.physics3d.shape_of(&c)?;
            let offset = c.offset + offset;
            let mut triangles = Vec::new();
            surface(&shape, &|p| t.position + t.rotation * (offset + p), &mut triangles);
            (!triangles.is_empty()).then_some(NavSource { triangles })
        })
        .collect()
}

/// The triangles of `shape`, each corner where `place` puts it.
fn surface(shape: &rp::SharedShape, place: &dyn Fn(Vec3) -> Vec3, out: &mut Vec<[Vec3; 3]>) {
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
    out.extend(faces.iter().map(|f| f.map(|i| place(from_rp(corners[i as usize])))));
}
