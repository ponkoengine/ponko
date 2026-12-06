//! The renderer's side of a world origin shift (see `Graphics::shift_origin`):
//! what it keeps in world space from one frame to the next moves by
//! `-delta` in place.
use super::Renderer3D;
use glam::Vec3;

impl Renderer3D {
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        self.shift_terrain_height(delta);
    }
}
