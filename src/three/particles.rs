//! What `src/three/particles.rs` in `crates/ponko_render` leaves to the engine.

use super::{Camera3D, Transform3D};
use crate::camera::RenderLayers;
use crate::color::Color;
use crate::render::{InstanceBatch, InstanceBatchOptions, Mesh};
use glam::Mat4;
use ponko_ecs::World;
#[allow(unused_imports)]
pub use ponko_render::three::particles::*;
/// All particles that show one model, in one batch that is filled again
/// every frame.
struct ModelBatch {
    mesh: Mesh,
    /// Made with the first particle.
    batch: Option<InstanceBatch>,
    transforms: Vec<Mat4>,
    colors: Vec<Color>,
}

/// The models of the particles that are models.
#[derive(Default)]
pub(crate) struct ModelParticles(Vec<ModelBatch>);

impl ModelParticles {
    /// Puts the models of every emitter where its particles are. Those on
    /// none of the layers of `camera`, the world's, are on a held item: the
    /// view model draws them (`Frame3D::model_particles`).
    pub fn follow(&mut self, world: &World, gfx: &mut crate::gfx::Graphics, camera: &Camera3D) {
        for of in &mut self.0 {
            of.transforms.clear();
            of.colors.clear();
        }
        let emitters = world.query_ref::<(&ParticleEmitter3D, &Transform3D, Option<&RenderLayers>)>();
        for (emitter, t, layers) in emitters.filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>().iter() {
            let Some(mesh) = emitter
                .settings
                .mesh
                .filter(|_| !emitter.particles.is_empty() && camera.draws(layers))
            else {
                continue;
            };
            let at = self.0.iter().position(|of| of.mesh == mesh).unwrap_or_else(|| {
                self.0.push(ModelBatch {
                    mesh,
                    batch: None,
                    transforms: Vec::new(),
                    colors: Vec::new(),
                });
                self.0.len() - 1
            });
            let of = &mut self.0[at];
            for p in &emitter.particles {
                let (at, color) = emitter.model_at(p, t);
                of.transforms.push(at);
                of.colors.push(color);
            }
        }
        self.0.retain_mut(|of| {
            let batch = match of.batch {
                Some(batch) => batch,
                None if !gfx.can_be_a_particle(of.mesh) => return false,
                None => {
                    let options = InstanceBatchOptions::default().with_cell_size(1000.0);
                    *of.batch.insert(gfx.create_instance_batch(of.mesh, &[], options))
                }
            };
            if of.transforms.is_empty() && gfx.instance_batch_len(batch) == Some(0) {
                return true;
            }
            let there = gfx.update_instance_batch_colors(batch, &of.transforms, &of.colors);
            if !there {
                // The game freed the model.
                gfx.free(batch);
            }
            there
        });
    }
}

impl crate::gfx::Graphics {
    /// Whether `mesh` is there and has no skeleton.
    fn can_be_a_particle(&self, mesh: Mesh) -> bool {
        let skin = self.assets3d.skins.get(mesh.slot() as usize);
        skin.is_none_or(Option::is_none) && self.assets3d.live_bounds(mesh.id).is_some()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_headless_skips_visual_frame_simulation() {
        let mut world = crate::game::Game::new("particles test", 1, 1).run_headless_with(2, |ctx| {
            ctx.world.spawn((
                Transform3D::default(),
                ParticleEmitter3D::new(literal!(ParticleSettings3D {
                    rate: 0.0,
                    burst: 3,
                    ..Default::default()
                })),
            ));
        });
        let mut count = 0;
        world
            .query::<&ParticleEmitter3D>()
            .for_each(|e| count += e.live_count());
        assert_eq!(count, 0);
    }
}
