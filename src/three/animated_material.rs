//! What `src/three/animated_material.rs` in `crates/ponko_render` leaves to the engine.

#[cfg(test)]
use glam::Vec4;
use ponko_ecs::World;
#[allow(unused_imports)]
pub use ponko_render::three::animated_material::*;

use super::clip::any_material_clips;
use super::{AnimatedProperty, Skeleton};
#[cfg(test)]
use super::{Material, MaterialDesc, MaterialProperty, linear};
#[cfg(test)]
use crate::color::Color;
use crate::gfx::Graphics;

impl Graphics {
    /// Puts this frame's animated material values (what the clips sampled
    /// into the world's skeletons) on their materials. Nothing to do while
    /// no live clip animates a material and none was animated.
    pub(crate) fn apply_animated_materials(&mut self, world: &mut World) {
        let files = &mut self.files3d;
        if !any_material_clips() && files.animated_materials.is_empty() {
            return;
        }
        let descs = &self.assets3d.material_descs;
        let factors_of = &files.material_factors;
        let animated = &mut files.animated_materials;
        world.query::<&Skeleton>().for_each(|skeleton| {
            if !skeleton.pose.morphs().keys_materials() {
                return;
            }
            for (target, sum, coverage) in skeleton.pose.morphs().properties() {
                let AnimatedProperty::Material(material, property) = target else {
                    continue;
                };
                let Some(&now) = descs.get(&material.id) else {
                    continue; // freed, or not this game's
                };
                let state = animated.entry(material.id).or_insert_with(|| AnimatedMaterial {
                    material,
                    base: now,
                    factors: factors_of
                        .get(&material.id)
                        .copied()
                        .unwrap_or_else(|| MaterialFactors::of(&now)),
                    written: None,
                    next: None,
                });
                let (desc, factors) = state.next.get_or_insert_with(|| {
                    // Updated by the game since the animation wrote it: the
                    // game's is the new base.
                    if state.written.is_some_and(|w| w != now) || (state.written.is_none() && state.base != now) {
                        state.base = now;
                        state.factors = MaterialFactors::of(&now);
                    }
                    (state.base, state.factors)
                });
                let value = sum + property.value_in(desc, factors) * (1.0 - coverage);
                property.set_in(desc, factors, value);
            }
        });
        let writes = &mut files.animated_writes;
        writes.clear();
        for state in animated.values_mut() {
            let desc = match state.next.take() {
                Some((desc, factors)) => AnimatedMaterial::finished(desc, &factors),
                None if state.written.is_some() => state.base,
                None => continue,
            };
            if state.written.unwrap_or(state.base) != desc {
                writes.push((state.material, desc));
            }
            state.written = (desc != state.base).then_some(desc);
        }
        // Materials back on their base need no state: none is kept for a
        // game whose clips stopped animating materials.
        animated.retain(|_, s| s.written.is_some());
        let mut writes = std::mem::take(&mut self.files3d.animated_writes);
        for (material, desc) in writes.drain(..) {
            // Out-of-range values were clamped; a description the material
            // still refuses keeps what it had.
            let _ = self.try_update_material(material, desc);
        }
        self.files3d.animated_writes = writes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clip tinting `material` from white to blue over a second.
    fn tint(material: Material) -> crate::anim::AnimationClip {
        use crate::anim::{AnimationClip, AnimationTrack, Interpolation, PropertyAnimation};
        let track = AnimationTrack::new(
            vec![0.0, 1.0],
            vec![Vec4::ONE, Vec4::new(0.0, 0.0, 1.0, 1.0)],
            Interpolation::Linear,
        );
        AnimationClip::new("tint", &Skeleton::new(vec![]), vec![]).with_property_tracks(vec![PropertyAnimation::new(
            AnimatedProperty::Material(material, MaterialProperty::Color),
            track,
        )])
    }

    #[test]
    fn sampled_material_values_reach_the_material_and_go_back_after() {
        crate::game::Game::new("tint", 1, 1).run_headless_with(0, |ctx| {
            let red = Color::rgb(1.0, 0.0, 0.0);
            let material = ctx
                .gfx
                .create_material(MaterialDesc::default().with_color(red).with_roughness(0.25));
            let clip = tint(material);
            let mut skeleton = Skeleton::new(vec![]);
            clip.sample(1.0, &mut skeleton);
            let body = ctx.world.spawn((skeleton,));
            let desc = |ctx: &crate::ctx::Ctx| ctx.gfx.assets3d.material_descs[&material.id];
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            assert_eq!(desc(ctx).color, Color::rgb(0.0, 0.0, 1.0));
            assert_eq!(desc(ctx).roughness, 0.25, "what isn't keyed stays");
            // Half way, in linear light: half of white's.
            ctx.world.get_mut::<Skeleton>(body).unwrap().reset_pose();
            clip.sample(0.5, ctx.world.get_mut::<Skeleton>(body).unwrap());
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            let [r, _, b, _] = linear(desc(ctx).color);
            assert!((r - 0.5).abs() < 1e-3 && (b - 1.0).abs() < 1e-3, "{r} {b}");
            // Half the weight: halfway between that and the base's red.
            ctx.world.get_mut::<Skeleton>(body).unwrap().reset_pose();
            clip.sample_blended(1.0, 0.5, ctx.world.get_mut::<Skeleton>(body).unwrap());
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            let [r, g, b, _] = linear(desc(ctx).color);
            assert!(
                (r - 0.5).abs() < 1e-3 && g.abs() < 1e-3 && (b - 0.5).abs() < 1e-3,
                "{r} {g} {b}"
            );
            // Nothing keys it: back to the base, and no state kept.
            ctx.world.get_mut::<Skeleton>(body).unwrap().reset_pose();
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            assert_eq!(desc(ctx).color, red);
            assert!(ctx.gfx.files3d.animated_materials.is_empty());
        });
    }

    #[test]
    fn a_material_the_game_changes_meanwhile_is_the_new_base() {
        crate::game::Game::new("tint", 1, 1).run_headless_with(0, |ctx| {
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let clip = tint(material);
            let mut skeleton = Skeleton::new(vec![]);
            clip.sample_blended(1.0, 0.0, &mut skeleton);
            let body = ctx.world.spawn((skeleton,));
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            let green = MaterialDesc::default().with_color(Color::rgb(0.0, 1.0, 0.0));
            ctx.gfx.update_material(material, green);
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            assert_eq!(
                ctx.gfx.assets3d.material_descs[&material.id].color,
                Color::rgb(0.0, 1.0, 0.0)
            );
            ctx.world.get_mut::<Skeleton>(body).unwrap().reset_pose();
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            assert_eq!(ctx.gfx.assets3d.material_descs[&material.id], green);
        });
    }

    #[test]
    fn a_freed_material_is_left_alone() {
        crate::game::Game::new("tint", 1, 1).run_headless_with(0, |ctx| {
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let clip = tint(material);
            let mut skeleton = Skeleton::new(vec![]);
            clip.sample(1.0, &mut skeleton);
            ctx.world.spawn((skeleton,));
            ctx.free(material);
            ctx.gfx.apply_animated_materials(&mut ctx.world);
            assert!(ctx.gfx.files3d.animated_materials.is_empty());
            assert!(!ctx.gfx.assets3d.material_descs.contains_key(&material.id));
        });
    }
}
