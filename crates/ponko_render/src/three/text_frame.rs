//! The 3D text the renderer draws: glyph quads, laid out by
//! [`text3d`](super::text3d).

use crate::texture::Texture;

/// One corner of a glyph quad.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct TextVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub outline: [f32; 4],
    /// The outline's reach and the softness, in the atlas' distance units
    /// (0.5 is the full spread).
    pub params: [f32; 2],
}

/// This frame's 3D text: glyph quads (a triangle list), farthest text
/// first, and the atlas they sample.
#[derive(Default)]
#[doc(hidden)]
pub struct TextFrame {
    pub vertices: Vec<TextVertex>,
    /// How many of the last `vertices` are debug labels on top (target
    /// cameras only), drawn after everything else without a depth test.
    pub on_top: usize,
    pub atlas: Option<Texture>,
    /// Scratch: (depth, entity) of each text to draw.
    pub order: Vec<(f32, ponko_ecs::Entity)>,
}

impl TextFrame {
    /// Nothing to draw (keeping the storage and the atlas).
    #[doc(hidden)]
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.on_top = 0;
    }
}
