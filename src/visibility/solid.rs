//! The 3D half of `why_not_visible`: beside the rules of `three/collect.rs`.

use glam::{Vec3, Vec4Swizzles as _};
use ponko_ecs::Entity;

use super::{
    Looks, Unseen, Why, bad_transform, each_view, no_particles, no_transform, number, off_layers, transparent,
};
use crate::camera::{Rect, RenderLayers};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::three::{
    Blend, Camera3D, Decal3D, Line3D, LodGroup, LodPick, Model, ModelFade, ModelMaterial, ModelMaterials,
    ParticleEmitter3D, PointLight3D, ShadowOnly, Skeleton, SkinOf, SpotLight3D, TerrainFile, TerrainTile, Text3D,
    Trail3D,
};
use crate::water::Water;

/// How far around its place something of unknown size may reach, in meters.
const REACH: f32 = 20.0;

impl Ctx {
    pub(super) fn looks_solid(&mut self, e: Entity) -> Option<Looks> {
        let world = &self.world;
        let assets = &self.gfx.assets3d;
        // As far as one looks, or drawn as other entities.
        if world.has::<Water>(e) || world.has::<TerrainFile>(e) {
            return Some(Looks {
                reasons: Vec::new(),
                on_screen: None,
            });
        }
        let model = world.get::<Model>(e).copied();
        let group = world.get::<LodGroup>(e);
        let mut reasons = Vec::new();
        let mut say = |why, text: String| reasons.push(Unseen { why, text, entity: e });
        let terrain = world.has::<TerrainTile>(e);
        let kind = if model.is_some() {
            "Model"
        } else if group.is_some() {
            "LodGroup"
        } else if terrain {
            "TerrainTile"
        } else if let Some(text) = world.get::<Text3D>(e) {
            if text.text.trim().is_empty() {
                say(Why::NoPicture, "its text is empty".into());
            }
            if text.color.a <= 0.0 && text.outline.a <= 0.0 {
                say(Why::Transparent, transparent("Text", "color"));
            }
            "Text"
        } else if let Some(emitter) = world.get::<ParticleEmitter3D>(e) {
            let s = emitter.settings();
            if emitter.particles.is_empty() {
                say(Why::NoParticles, no_particles(s.rate, s.burst));
            }
            "ParticleEmitter"
        } else if world.has::<Decal3D>(e) {
            "Decal"
        } else if world.has::<Line3D>(e) {
            "Line"
        } else if world.has::<Trail3D>(e) {
            "Trail"
        } else {
            return None;
        };
        let transform = world.get::<Transform3D>(e).copied();
        if transform.is_none() {
            let other = world.has::<crate::d2::Transform>(e);
            say(Why::NoTransform, no_transform(kind, "d3", other.then_some("d2")));
        }
        if world.has::<ShadowOnly>(e) {
            say(
                Why::NothingToDraw,
                "only its shadow is drawn: remove its `ShadowOnly`".into(),
            );
        }
        if world.get::<ModelFade>(e).is_some_and(|f| f.0 == 0.0) {
            say(
                Why::Transparent,
                "its `ModelFade` is 0, which draws nothing of it: 1 draws it whole".into(),
            );
        }
        // Around the middle of the mesh, in its own space.
        let mut bounds = None;
        if let Some(m) = &model {
            bounds = assets.live_bounds(m.mesh.id);
            match bounds {
                None => say(
                    Why::NoPicture,
                    "its mesh was freed: keep it while something shows it, or load it again".into(),
                ),
                Some((_, 0.0)) => say(Why::NoPicture, "its mesh has no triangles".into()),
                Some(_) => {}
            }
            let own = world.get::<ModelMaterial>(e).map(|m| m.0);
            let one = assets
                .mesh_slot(m.mesh.id)
                .and_then(|slot| *assets.mesh_materials.get(slot)?);
            // Of a mesh with several materials only the whole counts.
            let material = own.or(one).filter(|_| !world.has::<ModelMaterials>(e));
            let desc = material.and_then(|m| assets.material_descs.get(&m.id));
            if let Some(desc) = desc {
                let through = matches!(desc.blend, Blend::Transparent | Blend::Additive);
                if through && desc.shader.is_none() && desc.color.a * m.color.a <= 0.0 {
                    let what = if m.color.a <= 0.0 { "Model" } else { "material" };
                    say(Why::Transparent, transparent(what, "color"));
                }
                let light = &self.scene3d.lighting;
                let dark = light.sun_intensity <= 0.0
                    && light.ambient_intensity <= 0.0
                    && world.query_ref::<&PointLight3D>().count() == 0
                    && world.query_ref::<&SpotLight3D>().count() == 0;
                let glows = desc.emissive.r + desc.emissive.g + desc.emissive.b > 0.0;
                if dark && !glows && !desc.unlit && desc.shader.is_none() {
                    say(
                        Why::Unlit,
                        "nothing lights it, so it is black: `ctx.scene3d.lighting` has no sun and no ambient light, and \
                         there is no other light"
                            .into(),
                    );
                }
            }
        }
        reasons.extend(bad_transform(world, e));
        let Some(t) = transform.filter(|_| reasons.iter().all(|r| r.why != Why::BadTransform)) else {
            return Some(Looks {
                reasons,
                on_screen: None,
            });
        };
        let largest = t.scale.abs().max_element();
        let (middle, radius) = match (bounds, group) {
            // A pose may reach out of the mesh as it was made.
            (Some((middle, r)), _) if world.has::<Skeleton>(e) || world.has::<SkinOf>(e) => {
                (middle, Some(r * largest * 3.0))
            }
            (Some((middle, r)), _) => (middle, Some(r * largest)),
            (None, Some(g)) => (g.center, Some(g.size * largest)),
            (None, None) => (Vec3::ZERO, None),
        };
        let middle = t.matrix().transform_point3(middle);
        let layers = world.get::<RenderLayers>(e).copied().unwrap_or_default();
        let lod = self.scene3d.lod;
        let views = std::iter::once(&self.scene3d.camera).chain(self.scene3d.views.iter().map(|v| &v.camera));
        let (mut on_layer, mut on_screen, mut outside) = (false, None, Vec::new());
        for camera in views.filter(|c| c.layers.intersects(layers)) {
            on_layer = true;
            if let Some(g) = group
                && matches!(g.pick_for(&t, camera, &lod), LodPick::Culled)
            {
                outside.push((
                    Why::TooSmall,
                    format!(
                        "it is {} m away, past its last level of detail: lower the last `LodLevel`'s height to see it \
                         from there",
                        number(middle.distance(camera.position))
                    ),
                ));
                continue;
            }
            match seen_solid(camera, middle, radius) {
                Ok(rect) => {
                    on_screen = Some(rect);
                    break;
                }
                Err(why) => outside.push(why),
            }
        }
        if !on_layer {
            reasons.push(off_layers(e, layers));
        } else if on_screen.is_none() && !terrain {
            reasons.extend(each_view(e, outside));
        }
        Some(Looks { reasons, on_screen })
    }
}

/// Where `camera` shows a sphere in the world, or why it doesn't. The
/// planes are the ones the drawing leaves things out by.
fn seen_solid(camera: &Camera3D, middle: Vec3, radius: Option<f32>) -> Result<Rect, (Why, String)> {
    let r = radius.unwrap_or(REACH);
    let planes = crate::three::collect::frustum_planes(camera.view_proj());
    let out = planes.map(|p| -(p.xyz().dot(middle) + p.w) - r);
    let away = (middle - camera.position).dot(camera.forward());
    let place = format!(
        "it is at {}, {}, {}, and the camera at {}, {}, {}",
        number(middle.x),
        number(middle.y),
        number(middle.z),
        number(camera.position.x),
        number(camera.position.y),
        number(camera.position.z),
    );
    if out.iter().any(|o| *o > 0.0) {
        let text = if away < -r {
            format!("it is {} m behind the camera: {place}", number(-away))
        } else if out[4].max(out[5]) > 0.0 && away < camera.near + r {
            format!(
                "it is nearer to the camera than {} m, where the camera begins to see (`near`): {place}",
                number(camera.near)
            )
        } else {
            let mut ways = Vec::new();
            for (far, way) in [
                (out[0], "left of"),
                (out[1], "right of"),
                (out[2], "below"),
                (out[3], "above"),
            ] {
                if far > 0.0 {
                    ways.push(format!("{} m {way}", number(far)));
                }
            }
            if ways.is_empty() {
                format!(
                    "it is {} m away, and the camera sees {} m far (`ctx.scene3d.camera.far`): {place}",
                    number(away),
                    number(camera.far)
                )
            } else {
                format!("it is {} what the camera shows: {place}", ways.join(" and "))
            }
        };
        return Err((Why::OutOfView, text));
    }
    let at = camera.world_to_screen(middle);
    let rect = camera.screen_rect();
    // The camera is in it or beside it.
    let Some(at) = at else { return Ok(rect) };
    let half = radius.map_or(0.0, |r| {
        let pixel = 2.0 * away.max(camera.near) * (camera.fov_y * 0.5).tan() / camera.viewport().y.max(1.0);
        r / pixel.max(f32::MIN_POSITIVE)
    });
    if radius.is_some() && half * 2.0 < 1.0 {
        return Err((
            Why::TooSmall,
            format!("it is smaller than a pixel from {} m away: {place}", number(away)),
        ));
    }
    let half = glam::Vec2::splat(half);
    Ok(Rect {
        min: (at - half).max(rect.min),
        max: (at + half).min(rect.max),
    })
}
