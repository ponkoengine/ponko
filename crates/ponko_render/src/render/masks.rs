//! The sprite masks of a frame, as the GPU reads them. What is masked by
//! what is worked out in `sprite_mask.rs`.

use super::batch::SpriteInstance;

/// The most masks one sprite has.
#[doc(hidden)]
pub const MOST: usize = 4;

/// One mask as the GPU reads it (`Mask` in `sprite_masked.wgsl`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct MaskShape {
    /// Two rows that turn a place in the world into one in the picture, 0 to
    /// 1 from its top-left corner, with `shift` added.
    pub turn: [f32; 4],
    pub shift: [f32; 2],
    cutoff: f32,
    /// 1: shown outside.
    outside: f32,
    /// The part of the texture: its corner and size, 0 to 1.
    uv: [f32; 4],
    alpha: f32,
    spare: [f32; 3],
}

impl MaskShape {
    /// The mask a sprite pushed as `s` makes.
    pub fn of(s: &SpriteInstance, cutoff: f32, outside: bool) -> Self {
        let (sin, cos) = s.rotation.sin_cos();
        let pivot = s.pivot.map(super::batch::f16_value);
        let mut shape = Self {
            cutoff,
            outside: f32::from(u8::from(outside)),
            uv: s.uv.map(|v| f32::from(v) / 65535.0),
            alpha: f32::from(s.color[3]) / 255.0,
            // Beside the picture, everywhere: what one without a size covers.
            shift: [-1.0; 2],
            ..Self::default()
        };
        if s.size.iter().all(|size| *size != 0.0) {
            let row = |x: f32, y: f32, size: f32| [x / size, y / size];
            let ([a, b], [c, d]) = (row(cos, sin, s.size[0]), row(-sin, cos, s.size[1]));
            shape.turn = [a, b, c, d];
            shape.shift = [
                pivot[0] - (a * s.pos[0] + b * s.pos[1]),
                pivot[1] - (c * s.pos[0] + d * s.pos[1]),
            ];
        }
        shape
    }
}

/// The masks of a sprite: it shows where all of them let it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[doc(hidden)]
pub struct Chain {
    pub shapes: [MaskShape; MOST],
    pub textures: [u32; MOST],
    pub len: usize,
}

impl Chain {
    /// The same with one more mask, unless it is there or there is no room.
    #[must_use]
    pub fn with(mut self, texture: u32, shape: MaskShape) -> Self {
        let there = (0..self.len).any(|i| self.textures[i] == texture && self.shapes[i] == shape);
        if self.len < MOST && !there {
            (self.shapes[self.len], self.textures[self.len]) = (shape, texture);
            self.len += 1;
        }
        self
    }
}

/// The masks this frame's draws name, by 1-based index; 0 is none.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct MaskTable {
    pub chains: Vec<Chain>,
    /// Whether this frame's masks were looked for.
    pub followed: bool,
}

impl MaskTable {
    /// The index of `chain` in what is drawn this frame.
    pub fn add(&mut self, chain: Chain) -> u32 {
        if chain.len == 0 {
            return 0;
        }
        if self.chains.last() != Some(&chain) {
            self.chains.push(chain);
        }
        self.chains.len() as u32
    }

    pub fn clear(&mut self) {
        self.chains.clear();
        self.followed = false;
    }
}
