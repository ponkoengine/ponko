//! Lines around models as they are drawn: in their pose, with the holes
//! between leaves, and one around all of it. Each color has a camera that
//! sees only its models and notes how far away they are. What lies beside
//! them in that picture is the line.

use ponko::camera::RenderLayers;
use ponko::d3::{Effect, ScreenEffect};
use ponko::prelude::*;
use ponko::render::{
    Blend, Material, MaterialDesc, ModelMaterial, RenderTarget, SpriteMaterial, SpriteMaterialDesc, SpriteShader,
    TargetCamera, TargetEffect,
};

use super::rooms::LEFT_OUT;
use crate::document::Id;

/// How wide a line is, in points.
const WIDTH: f32 = 2.0;
/// How much of it is left where something stands before the model.
const BEHIND: f32 = 0.3;
/// The widest a line gets, in pixels: as far as the shaders look.
const MOST: f32 = 6.0;

/// How far away each model is, 0 beside them.
const FAR: &str = "
fn effect(p: Pixel) -> vec3<f32> {
    return vec3<f32>(select(p.distance, 0.0, p.sky));
}";

/// How many pixels to the left or right the nearest model is, and whether
/// something stands before it there.
const ACROSS: &str = "
fn effect(p: Pixel) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(custom_texture0));
    let at = vec2<i32>(p.screen);
    let reach = i32(ceil(material.custom[0].x)) + 1;
    var best = vec3<f32>(100.0, 0.0, 0.0);
    for (var i = 0; i <= reach * 2; i++) {
        // 0, -1, 1, -2, 2: the nearest first.
        let off = select(i / 2, -(i + 1) / 2, i % 2 == 1);
        let there = vec2<i32>(at.x + off, at.y);
        if there.x < 0 || there.x >= size.x {
            continue;
        }
        let far = textureLoad(custom_texture0, there, 0).x;
        if far > 0.0 {
            let seen = distance(scene_position(vec2<f32>(there) + 0.5), frame.camera.xyz);
            best = vec3<f32>(abs(f32(off)), select(0.0, 1.0, seen < far * 0.99 - 0.01), 0.0);
            break;
        }
    }
    return best;
}";

/// The same up and down: with both, how far the nearest model is.
const LINE: &str = "
fn fragment(p: SpritePixel) -> vec4<f32> {
    let width = material.params[0].x;
    let reach = i32(ceil(width)) + 1;
    let texel = sprite_texel();
    let at = (floor(p.uv / texel) + 0.5) * texel;
    var near = 100.0;
    var behind = 0.0;
    for (var i = -reach; i <= reach; i++) {
        let there = at + vec2<f32>(0.0, f32(i) * texel.y);
        if there.y < 0.0 || there.y > 1.0 {
            continue;
        }
        let across = sprite_sample(there);
        let away = length(vec2<f32>(across.x, f32(i)));
        if away < near {
            near = away;
            behind = across.y;
        }
    }
    // On the model itself there is none.
    let line = select(0.0, clamp(width + 1.0 - near, 0.0, 1.0), near > 0.5);
    return vec4<f32>(p.tint.rgb, p.tint.a * line * mix(1.0, material.params[0].y, behind));
}";

struct Shaders {
    far: Effect,
    across: Effect,
    line: SpriteShader,
}

/// What draws the lines of one color.
struct Ring {
    far: RenderTarget,
    across: RenderTarget,
    reads: Material,
    line: SpriteMaterial,
}

/// Draws lines around models.
#[derive(Default)]
pub struct Rings {
    shaders: Option<Shaders>,
    /// One for each color; they stay, as most often something is selected.
    made: Vec<Ring>,
    /// The layers each model is on besides, until the picture is drawn.
    borrowed: Vec<(Entity, Option<RenderLayers>)>,
}

/// Whether a line around the picture of `id` can be drawn: it has a model
/// that something else can't be seen through.
pub fn is_drawn(ctx: &Ctx, id: Id) -> bool {
    let entity = Entity::from_bits(id);
    let Some(model) = ctx.world.get::<Model>(entity) else {
        return false;
    };
    let own = ctx.world.get::<ModelMaterial>(entity).map(|m| m.0);
    let material = own.or_else(|| ctx.gfx.mesh_material(model.mesh));
    let desc = material.and_then(|m| ctx.gfx.material_desc(m));
    desc.is_none_or(|desc| matches!(desc.blend, Blend::Opaque | Blend::Cutout))
}

impl Rings {
    /// Has lines be drawn around `ids`, each color with a line around all
    /// that have it, the last one on top, in a picture of `size` pixels with
    /// `scale` pixels to a point. [`give_back`](Self::give_back) is due
    /// after the frame.
    pub fn draw(&mut self, ctx: &mut Ctx, colors: &[(Color, Vec<Id>)], size: [u32; 2], scale: f32) {
        ctx.scene3d.passes.target_cameras.clear();
        ctx.scene3d.passes.target_effects.clear();
        let free = free_layers(ctx, colors.len());
        let width = (WIDTH * scale).clamp(1.0, MOST);
        for (i, ((color, ids), layer)) in colors.iter().zip(free).enumerate() {
            if i == self.made.len() {
                let Some(ring) = self.ring(ctx, size) else { return };
                self.made.push(ring);
            } else if self.made[i].far.size() != vec2(size[0] as f32, size[1] as f32) {
                let Some(ring) = self.ring(ctx, size) else { return };
                let old = std::mem::replace(&mut self.made[i], ring);
                old.free(ctx);
            }
            let (ring, Some(shaders)) = (&self.made[i], &self.shaders) else {
                return;
            };
            for &id in ids {
                let entity = Entity::from_bits(id);
                let on = ctx.world.get::<RenderLayers>(entity).copied();
                if on == Some(LEFT_OUT) {
                    // It stands before a room: nothing of it is drawn.
                    continue;
                }
                let with = RenderLayers(on.unwrap_or_default().0 | layer.0);
                ctx.world.insert(entity, with);
                self.borrowed.push((entity, on));
            }
            let mut camera = ctx.scene3d.camera;
            camera.layers = layer;
            camera.debug_draw = Some(false);
            camera.particles = false;
            let camera = TargetCamera::new(camera, ring.far)
                .with_clear(Color::rgba(0.0, 0.0, 0.0, 0.0))
                .with_effect(ScreenEffect::new(shaders.far));
            ctx.scene3d.passes.target_cameras.push(camera);
            let desc = MaterialDesc::default()
                .with_custom([Vec4::splat(width), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO])
                .with_custom_textures([Some(ring.far.texture()), None]);
            ctx.gfx.update_material(ring.reads, desc);
            let across = TargetEffect::new(shaders.across, ring.across).with_material(ring.reads);
            ctx.scene3d.passes.target_effects.push(across);
            let desc = SpriteMaterialDesc::new(shaders.line).with_param(0, vec4(width, BEHIND, 0.0, 0.0));
            ctx.gfx.update_sprite_material(ring.line, desc);
            let params = DrawParams {
                pivot: Vec2::ZERO,
                screen: true,
                scale: Vec2::splat(1.0 / scale),
                color: *color,
                material: Some(ring.line),
                ..DrawParams::default()
            };
            ctx.gfx.draw_ex(ring.across.texture(), Vec2::ZERO, params);
        }
    }

    /// Puts the models back on the layers that they were on.
    pub fn give_back(&mut self, world: &mut World) {
        // One that has two colors was on its own layers before the first.
        for (entity, on) in self.borrowed.drain(..).rev() {
            match on {
                Some(on) => drop(world.insert(entity, on)),
                None => drop(world.remove::<RenderLayers>(entity)),
            }
        }
    }

    fn ring(&mut self, ctx: &mut Ctx, size: [u32; 2]) -> Option<Ring> {
        if self.shaders.is_none() {
            self.shaders = Some(Shaders {
                far: ctx.gfx.try_create_effect("editor: how far", FAR).ok()?,
                across: ctx.gfx.try_create_effect("editor: beside", ACROSS).ok()?,
                line: ctx.gfx.try_create_sprite_shader("editor: line", LINE).ok()?,
            });
        }
        Some(Ring {
            far: ctx.gfx.try_create_render_target(size[0], size[1]).ok()?,
            across: ctx.gfx.try_create_render_target(size[0], size[1]).ok()?,
            reads: ctx.gfx.create_material(MaterialDesc::default()),
            line: ctx.gfx.create_sprite_material(SpriteMaterialDesc::default()),
        })
    }
}

impl Ring {
    fn free(self, ctx: &mut Ctx) {
        ctx.free(self.far);
        ctx.free(self.across);
        ctx.free(self.reads);
        ctx.free(self.line);
    }
}

/// As many layers that nothing in the world is on, from the last.
fn free_layers(ctx: &mut Ctx, count: usize) -> Vec<RenderLayers> {
    let seen = ctx.world.query::<&RenderLayers>().iter().fold(1, |all, on| all | on.0);
    // The rooms have the last two.
    let free = (0..30).rev().filter(|layer| seen & (1 << layer) == 0);
    free.take(count).map(RenderLayers::layer).collect()
}
