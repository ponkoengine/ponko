//! What the renderer moves when the game shifts the world origin (see
//! [`ponko::origin`](crate::origin)).
//!
//! The rule for engine state that holds 3D world positions from one frame
//! to the next: it moves here (or in its subsystem's own `shift_origin`,
//! called from `Ctx::shift_origin`), in place, by `-delta`.
use crate::gfx::Graphics;
use glam::Vec3;

impl Graphics {
    /// Moves the renderer's world-space state by `-delta`, for
    /// [`Ctx::shift_origin`](crate::prelude::Ctx::shift_origin): instance
    /// batches and cells (streamed cells still being built too), the
    /// terrain height map, and what the GPU renderer keeps.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        let a = &mut self.assets3d;
        a.instance_cells.shift_pending(delta);
        let mut moved = false;
        for (id, slot) in a.instance_batches.iter_mut().enumerate() {
            let Some(batch) = slot else { continue };
            batch.shift_origin(delta);
            moved = true;
            if !batch.suspended
                && let Some(r) = self.renderer.as_mut()
            {
                r.set_instance_batch(id as u32, Some(batch));
            }
        }
        if moved {
            a.instance_batch_revision = a.instance_batch_revision.wrapping_add(1);
        }
        if let Some(map) = &mut a.terrain_height {
            map.shift_origin(delta);
        }
        if let Some(r) = self.renderer.as_mut() {
            r.shift_origin(delta);
        }
    }
}
