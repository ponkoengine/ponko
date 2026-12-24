//! What the renderer moves when the game shifts the world origin (see
//! [`ponko::origin`](crate::origin)).
//!
//! The rule for engine state that holds 3D world positions from one frame
//! to the next: it moves here (or in its subsystem's own `shift_origin`,
//! called from `ponko::origin::shift`), in place, by `-delta`.
use crate::gfx::Graphics;
use glam::Vec3;

impl Graphics {
    /// Moves the renderer's world-space state by `-delta`, for
    /// [`origin::shift`](crate::origin::shift): instance
    /// batches and cells (streamed cells still being built too), crowds, the
    /// terrain height map, baked lighting, and what the GPU renderer keeps.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        self.world_origin.moved(delta);
        let a = &mut self.assets3d;
        self.instance_cells.shift_pending(delta);
        let mut moved = false;
        for batch in a.instance_batches.iter_mut().flatten() {
            batch.shift_origin(delta);
            moved = true;
        }
        if moved {
            a.instance_batch_revision = a.instance_batch_revision.wrapping_add(1);
        }
        for crowd in a.crowds.iter_mut().flatten() {
            crowd.shift_origin(delta);
        }
        if let Some(map) = &mut a.terrain_height {
            map.shift_origin(delta);
        }
        // Baked lighting no renderer took yet (one that did moves its own).
        if let Some(Some(baked)) = &mut a.baked_upload {
            std::sync::Arc::make_mut(baked).probe_origin -= delta;
        }
        self.frame3d.shift_origin(delta);
        // GPU-driven batch rows move where they are; no record is uploaded.
        if let Some(r) = self.renderer.as_mut() {
            r.shift_origin(delta, &a.instance_batches);
        }
    }
}
