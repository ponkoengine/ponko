//! Sprite masks: [`SpriteMask`] and [`MaskedBy`], what is drawn only inside,
//! or only outside, another sprite's picture.

use ponko_ecs::{Component, Entity, With, World};
use serde::{Deserialize, Serialize};

use crate::ctx::Ctx;
use crate::ecs::{Sprite, Transform2D};
use crate::hierarchy::WorldHierarchy as _;
use crate::render::batch::SpriteInstance;
use crate::sprite_slice::SpriteSlice;
use crate::texture::Texture;

/// Makes a sprite a mask: it isn't drawn itself, and what is
/// [`MaskedBy`] it shows only inside (or only outside) its picture.
///
/// ```
/// use ponko::prelude::*;
///
/// # fn setup(ctx: &mut Ctx) {
/// let (circle, face) = (ctx.gfx.load_texture("circle.png"), ctx.gfx.load_texture("face.png"));
/// let middle = d2::Transform::at(vec2(400.0, 300.0));
/// let hole = ctx.world.spawn((middle, d2::Sprite::new(circle), d2::SpriteMask::new()));
/// ctx.world.spawn((middle, d2::Sprite::new(face), d2::MaskedBy::new(hole)));
/// # }
/// ```
///
/// The mask moves, turns, scales and flips with its transform, shows the
/// sprite's [`region`](Sprite::region), and can be animated. Where its picture
/// is see-through, so is what it masks, so a soft edge stays soft; the alpha
/// of the sprite's color counts too. [`hard`](Self::hard) cuts at one alpha
/// instead. A mask that is itself `MaskedBy` another one counts together with
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Component, Serialize, Deserialize)]
#[serde(default)]
#[repr(C)] // shared with C/C++ (`PonkoSpriteMask`)
pub struct SpriteMask {
    /// From which alpha on (0 to 1) the picture counts, and then fully; 0 (the
    /// default) takes the alpha as it is.
    pub cutoff: f32,
    /// The sprite is drawn as well. Default `false`.
    pub shown: bool,
}

impl Default for SpriteMask {
    fn default() -> Self {
        Self::new()
    }
}

impl SpriteMask {
    /// A mask of the sprite's picture as it is, not drawn itself.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cutoff: 0.0,
            shown: false,
        }
    }

    /// The same, with a hard edge where the picture's alpha is `cutoff`.
    #[must_use]
    pub const fn hard(mut self, cutoff: f32) -> Self {
        self.cutoff = cutoff;
        self
    }

    /// The same, with its sprite drawn too: a frame that also cuts.
    #[must_use]
    pub const fn shown(mut self) -> Self {
        self.shown = true;
        self
    }
}

/// Shows an entity, and everything attached to it, only inside a
/// [`SpriteMask`], or only outside of it: sprites with any look, tilemaps,
/// particles, skeletons.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, hole: Entity, fog: Texture) {
/// // Fog everywhere but around the player.
/// let whole = d2::Transform::at(vec2(400.0, 300.0)).scaled(50.0);
/// ctx.world.spawn((whole, d2::Sprite::new(fog), d2::MaskedBy::outside(hole)));
/// # }
/// ```
///
/// Masks add up, at most four: an entity's own, those of what it is attached
/// to, and those the masks are masked by. When the mask is despawned, what
/// it masked shows whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component, Serialize, Deserialize)]
#[repr(C)] // shared with C/C++ (`PonkoMaskedBy`)
pub struct MaskedBy {
    /// The entity with the [`SpriteMask`].
    pub mask: Entity,
    /// Shown outside of the mask instead of inside.
    #[serde(default)]
    pub outside: bool,
}

impl MaskedBy {
    /// Shown inside `mask` only.
    #[must_use]
    pub const fn new(mask: Entity) -> Self {
        Self { mask, outside: false }
    }

    /// Shown everywhere but inside `mask`.
    #[must_use]
    pub const fn outside(mask: Entity) -> Self {
        Self { mask, outside: true }
    }
}

/// What masks an entity this frame: the 1-based index of its [`Chain`]. Kept
/// by [`follow_masks`] on everything a [`MaskedBy`] reaches.
#[derive(Debug, Clone, Copy, Component)]
pub(crate) struct Masked {
    pub chain: u32,
    /// The frame it was found in: older ones are no longer masked.
    frame: u64,
}

/// The most masks one sprite has.
pub(crate) const MOST: usize = 4;

/// One mask as the GPU reads it (`Mask` in `sprite_masked.wgsl`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct MaskShape {
    /// Two rows that turn a place in the world into one in the picture, 0 to
    /// 1 from its top-left corner, with `shift` added.
    turn: [f32; 4],
    shift: [f32; 2],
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
        let pivot = s.pivot.map(crate::render::batch::f16_value);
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
pub(crate) struct Chain {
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
pub(crate) struct MaskTable {
    pub chains: Vec<Chain>,
    /// Whether this frame's masks were looked for.
    followed: bool,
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

/// How far up masks and parents are followed.
const DEPTH: usize = 32;

/// `chain` with the masks of `e`: its own, and those of what it hangs from.
fn masks_of(world: &World, resized: &crate::texture::Resized, e: Entity, mut chain: Chain, depth: usize) -> Chain {
    let mut at = Some(e);
    for _ in 0..DEPTH {
        let Some(e) = at else { break };
        if let Some(by) = world.get::<MaskedBy>(e) {
            chain = with_mask(world, resized, *by, chain, depth);
        }
        at = world.parent(e);
    }
    chain
}

fn with_mask(world: &World, resized: &crate::texture::Resized, by: MaskedBy, chain: Chain, depth: usize) -> Chain {
    let (Some(mask), Some(at), Some(sprite)) = (
        world.get::<SpriteMask>(by.mask),
        world.get::<Transform2D>(by.mask),
        world.get::<Sprite>(by.mask),
    ) else {
        return chain;
    };
    let mut drawn = crate::ctx::sprite_instance(resized, at, sprite);
    if let Some(slice) = world.get::<SpriteSlice>(by.mask) {
        let flip = |size: f32, to: f32| to.copysign(size);
        let size = slice.size * at.scale;
        drawn.size = [flip(drawn.size[0], size.x), flip(drawn.size[1], size.y)];
    }
    let shape = MaskShape::of(&drawn, mask.cutoff, by.outside);
    let chain = chain.with(sprite.texture.id, shape);
    // What the mask is masked by: only inside of that does it let through.
    // Outside of the mask that says nothing.
    if depth == 0 || by.outside {
        return chain;
    }
    masks_of(world, resized, by.mask, chain, depth - 1)
}

impl Ctx {
    /// Finds what is masked this frame, and by what. A game without masks
    /// pays for one count.
    pub(crate) fn follow_masks(&mut self) {
        if std::mem::replace(&mut self.gfx.masks.followed, true) {
            return;
        }
        let mut found = std::mem::take(&mut self.gfx.masked);
        found.clear();
        {
            let mut query = self.world.query::<Entity>().filter::<With<MaskedBy>>();
            if query.count() > 0 {
                query.for_each(|e| found.push(e));
            }
        }
        let frame = self.gfx.frame;
        let resized = &self.gfx.resized;
        for i in 0..found.len() {
            let top = found[i];
            let chain = masks_of(&self.world, resized, top, Chain::default(), MOST);
            let chain = self.gfx.masks.add(chain);
            let from = found.len();
            found.push(top);
            // What hangs from it, down to what has a mask of its own.
            let mut next = from;
            while let Some(&e) = found.get(next) {
                next += 1;
                let own = |child: &Entity| !self.world.has::<MaskedBy>(*child);
                found.extend(self.world.children(e).filter(own));
                let now = Masked { chain, frame };
                match self.world.get_mut::<Masked>(e) {
                    Some(masked) => *masked = now,
                    None => {
                        self.world.insert(e, now);
                    }
                }
            }
            found.truncate(from);
        }
        found.clear();
        let mut query = self.world.query::<(Entity, &Masked)>().include_disabled();
        if query.count() > 0 {
            query.for_each(|(e, masked)| {
                if masked.frame != frame {
                    found.push(e);
                }
            });
        }
        for e in found.drain(..) {
            self.world.remove::<Masked>(e);
        }
        self.gfx.masked = found;
    }
}

/// The part of [`Texture`] `t` a UI node's mask shows: all of it, over
/// `rect`, turned about its middle.
pub(crate) fn ui_mask(t: Texture, rect: crate::camera::Rect, turn: f32) -> (u32, MaskShape) {
    let drawn = SpriteInstance::new(rect.center().into(), rect.size().into(), [0.5, 0.5], turn, [255; 4]);
    (t.id, MaskShape::of(&drawn, 0.0, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Vec2, vec2};

    #[test]
    fn a_mask_knows_where_in_its_picture_a_place_is() {
        // 20 x 10, mirrored, turned a quarter and with its pivot at a corner.
        let quarter = std::f32::consts::FRAC_PI_2;
        let s = SpriteInstance::new([100.0, 50.0], [-20.0, 10.0], [1.0, 0.0], quarter, [255; 4]);
        let m = MaskShape::of(&s, 0.0, false);
        let at = |p: Vec2| {
            vec2(
                m.turn[0] * p.x + m.turn[1] * p.y + m.shift[0],
                m.turn[2] * p.x + m.turn[3] * p.y + m.shift[1],
            )
        };
        assert!(at(vec2(100.0, 50.0)).abs_diff_eq(vec2(1.0, 0.0), 1e-5));
        // Its x axis points down now, its y axis left.
        assert!(at(vec2(95.0, 60.0)).abs_diff_eq(vec2(0.5, 0.5), 1e-5));
        let flat = SpriteInstance::new([0.0; 2], [0.0, 5.0], [0.5; 2], 0.0, [255; 4]);
        assert_eq!(MaskShape::of(&flat, 0.0, false).shift, [-1.0; 2], "covers nothing");
    }
}
