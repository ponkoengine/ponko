//! The renderer's side of a world origin shift (see `Graphics::shift_origin`):
//! what it keeps in world space from one frame to the next moves by
//! `-delta` in place.
//!
//! - Static batch rows: GPU-driven ones are moved where they are by a
//!   compute dispatch (`instances/shift.rs`), so no instance record is
//!   uploaded again; CPU-path ones are written again in place.
//! - Crowds: GPU-path records moved where they are, both the frame's and
//!   the last frame's (`crowds/shift.rs`), so their clocks carry on.
//! - The terrain height map, and baked lighting's probe grid.
//! - The cameras kept from earlier frames (TAA's and motion blur's, the
//!   view model's, temporal AO's, the volumetric clouds', the occlusion
//!   grids'): restated
//!   in the moved world, so the next frame is no camera cut and keeps its
//!   temporal history.
//! - The clouds' drift: the weather stays over the same ground.
//! - The shadow cache: every cached map is drawn again.
use super::Renderer3D;
use crate::three::instances::Batch;
use glam::Vec3;

impl Renderer3D {
    /// Moves what the renderer keeps by `-delta`; `batches` are the
    /// engine's static batch rows, moved already.
    pub(crate) fn shift_origin(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        delta: Vec3,
        batches: &[Option<Batch>],
    ) {
        self.shift_instance_batches(device, queue, delta, batches);
        self.shift_crowds(device, queue, delta);
        self.shift_terrain_height(delta);
        self.baked_probes -= delta;
        self.history.shift_origin(delta);
        if let Some(ao) = &mut self.screen.ao {
            ao.shift_origin(delta);
        }
        if let Some(pass) = &mut self.view_model {
            pass.shift_origin(delta);
        }
        if let Some(clouds) = &mut self.clouds {
            clouds.shift_origin(delta);
        }
        self.cloud_drift += glam::Vec2::new(delta.x, delta.z);
        self.billow_drift += glam::Vec2::new(delta.x, delta.z);
        self.occlusion.shift_origin(delta);
        self.shadow_cache.invalidate();
    }
}
