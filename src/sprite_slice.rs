//! Sprites of any size from one picture: [`SpriteSlice`] keeps the corners
//! and stretches or repeats the rest. Drawn with the other sprites, a few
//! more of them per slice; only the repeats a camera sees are drawn.

use glam::Vec2;
use ponko_ecs::Component;

use crate::camera::Rect;
use crate::ecs::{Sprite, Transform2D};
use crate::render::batch::{DrawList, SpriteInstance, uv_region};
use crate::texture::Resized;

/// On an entity with a [`Sprite`](crate::d2::Sprite): the sprite is `size`
/// big, whatever the size of its picture, and its corners stay as drawn. A
/// platform of any length, a speech bubble, a selection frame, a rope.
///
/// The picture (or the sprite's [`region`](crate::d2::Sprite::region) of it)
/// is cut by its border into nine parts: the corners keep their size, the
/// edges and the middle fill what is between them, stretched or, with
/// [`tiled`](Self::tiled), repeated. Without a border it takes the `corners` that are
/// [said of its picture](crate::import), and without those it is all middle.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, platform: Texture, rope: Texture) {
/// // 480 by 32 from a small image with 8 pixel corners.
/// ctx.world.spawn((
///     d2::Transform::at(vec2(0.0, 300.0)),
///     d2::Sprite::new(platform),
///     d2::SpriteSlice::new(vec2(480.0, 32.0)).border(8.0).repeat(),
/// ));
/// // The whole image over and over.
/// ctx.world.spawn((
///     d2::Transform::at(vec2(90.0, 0.0)),
///     d2::Sprite::new(rope).with_pivot(vec2(0.5, 0.0)),
///     d2::SpriteSlice::new(vec2(8.0, 240.0)).repeat(),
/// ));
/// # }
/// ```
///
/// Change `size` to make it longer. The entity's
/// [`scale`](crate::d2::Transform::scale) scales all of it, corners too: pixel art drawn three
/// times as large takes a `scale` of 3 and a `size` in its own pixels.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default, deny_unknown_fields)]
#[repr(C)] // shared with C/C++ (`PonkoSpriteSlice`)
pub struct SpriteSlice {
    /// How big it is, in world units at a scale of 1: pixels of the picture,
    /// unless something else is [said of that](crate::import).
    #[field(unit = "px")]
    pub size: Vec2,
    /// How much of the picture's left side keeps its width, in its pixels.
    #[field(unit = "px")]
    pub left: f32,
    /// How much of its top keeps its height.
    #[field(unit = "px")]
    pub top: f32,
    /// How much of its right side keeps its width.
    #[field(unit = "px")]
    pub right: f32,
    /// How much of its bottom keeps its height.
    #[field(unit = "px")]
    pub bottom: f32,
    /// The edges and the middle repeat, the last one cut off, instead of
    /// being stretched. Default `false`.
    pub tiled: bool,
}

impl Default for SpriteSlice {
    /// 64 by 64 pixels, no border, stretched.
    fn default() -> Self {
        Self::new(Vec2::splat(64.0))
    }
}

impl SpriteSlice {
    /// The whole picture stretched to `size`, until it gets a
    /// [`border`](Self::border) or is told to [`repeat`](Self::repeat).
    #[must_use]
    pub const fn new(size: Vec2) -> Self {
        Self {
            size,
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            tiled: false,
        }
    }

    /// The same with a border `pixels` wide on every side.
    #[must_use]
    pub const fn border(self, pixels: f32) -> Self {
        self.borders(pixels, pixels, pixels, pixels)
    }

    /// The same with a border of its own on each side.
    #[must_use]
    pub const fn borders(self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
            ..self
        }
    }

    /// The same, its edges and middle repeated instead of stretched.
    #[must_use]
    pub const fn repeat(self) -> Self {
        Self { tiled: true, ..self }
    }

    /// The same, `size` big.
    #[must_use]
    pub const fn with_size(self, size: Vec2) -> Self {
        Self { size, ..self }
    }
}

/// One stretch of a cut axis: from `from` to `to` of the drawn length, showing
/// the picture from `at` on, `len` pixels of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Piece {
    pub from: f32,
    pub to: f32,
    pub at: f32,
    pub len: f32,
}

/// Whether a picture may repeat every `step` over the part `lo` to `hi` of
/// `size`: so many repeats that they are hardly pixels (one of a pixel over
/// the whole screen) are stretched instead.
pub(crate) fn may_repeat(step: Vec2, size: Vec2, lo: Vec2, hi: Vec2) -> bool {
    const MOST: f32 = 262_144.0;
    let seen = (hi.min(size) - lo.max(Vec2::ZERO)).max(Vec2::ZERO);
    let count = (seen / step).ceil().max(Vec2::ONE);
    count.x * count.y <= MOST
}

/// The pieces along one axis of a picture `source` pixels long drawn `length`
/// long: the borders (`[first, last]`, in the picture; drawn `scale` times
/// their size, less where there is no room), and between them the middle,
/// whole or `tiled`. Of the repeats only those in `seen` are given.
pub(crate) fn pieces(
    length: f32,
    source: f32,
    borders: [f32; 2],
    scale: f32,
    tiled: bool,
    seen: [f32; 2],
    mut piece: impl FnMut(Piece),
) {
    if !(length > 0.0 && source > 0.0 && scale > 0.0) {
        return;
    }
    let sum = borders[0].max(0.0) + borders[1].max(0.0);
    let fit = if sum > source { source / sum } else { 1.0 };
    let cut = borders.map(|b| b.max(0.0) * fit);
    let shown = (cut[0] + cut[1]) * scale;
    let room = if shown > length { length / shown } else { 1.0 };
    let (first, last) = (cut[0] * scale * room, length - cut[1] * scale * room);
    let mut give = |from: f32, to: f32, at: f32, len: f32| {
        if to > from && len > 0.0 {
            piece(Piece { from, to, at, len });
        }
    };
    give(0.0, first, 0.0, cut[0]);
    let middle = source - cut[0] - cut[1];
    let step = middle * scale;
    if tiled && step > 0.0 {
        let count = ((last - first) / step).ceil().max(0.0);
        let from = ((seen[0] - first) / step).floor().clamp(0.0, count);
        let to = ((seen[1] - first) / step).ceil().clamp(from, count);
        let mut i = from;
        while i < to {
            let at = first + i * step;
            let end = (first + (i + 1.0) * step).min(last);
            let len = if end < last { middle } else { (end - at) / scale };
            give(at, end, cut[0], len.min(middle));
            i += 1.0;
        }
    } else {
        give(first, last, cut[0], middle);
    }
    give(last, length, source - cut[1], cut[1]);
}

/// Pushes sprite `s` at `t` cut by `slice`: only what of it can be seen in
/// `view` (a rectangle in the world).
pub(crate) fn push(
    list: &mut DrawList,
    resized: &Resized,
    (t, s, slice): (&Transform2D, &Sprite, &SpriteSlice),
    style: u32,
    view: Rect,
) {
    let texture = resized.now(s.texture);
    let shown = s.region.unwrap_or(Rect {
        min: Vec2::ZERO,
        max: texture.size(),
    });
    let shown = crate::texture::inside(shown, texture);
    let source = shown.size();
    let size = slice.size.max(Vec2::ZERO);
    if !(t.scale.cmpne(Vec2::ZERO).all() && source.cmpgt(Vec2::ZERO).all() && size.is_finite()) {
        return;
    }
    // From the slice's own pixels to the world. Mirrored in place, it runs
    // the other way from its other side.
    let mirror = Vec2::new(if s.flip_x { -1.0 } else { 1.0 }, if s.flip_y { -1.0 } else { 1.0 });
    let pivot = resized.pivot(s.texture, s.pivot);
    let pivot = Vec2::select(mirror.cmplt(Vec2::ZERO), Vec2::ONE - pivot, pivot) * size;
    let scale = t.scale * mirror;
    let turn = Vec2::from_angle(t.rotation);
    let place = |p: Vec2| t.position + turn.rotate((p - pivot) * scale);
    // The view in its own pixels.
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for corner in [
        view.min,
        Vec2::new(view.max.x, view.min.y),
        Vec2::new(view.min.x, view.max.y),
        view.max,
    ] {
        let p = Vec2::new(turn.x, -turn.y).rotate(corner - t.position) / scale + pivot;
        (lo, hi) = (lo.min(p), hi.max(p));
    }
    if hi.cmplt(Vec2::ZERO).any() || lo.cmpgt(size).any() {
        return;
    }
    let image = texture.size().max(Vec2::ONE);
    let color = s.color.to_rgba8();
    let look = resized.look(s.texture);
    let own = [slice.left, slice.right, slice.top, slice.bottom];
    let [left, right, top, bottom] = if own == [0.0; 4] { [look.corners; 4] } else { own };
    let (left_right, top_bottom) = ([left, right], [top, bottom]);
    let middle = (source - Vec2::new(left + right, top + bottom)) * look.scale;
    let tiled = slice.tiled && may_repeat(middle, size, lo, hi);
    pieces(size.y, source.y, top_bottom, look.scale, tiled, [lo.y, hi.y], |y| {
        pieces(size.x, source.x, left_right, look.scale, tiled, [lo.x, hi.x], |x| {
            let at = place(Vec2::new(x.from, y.from));
            let drawn = Vec2::new(x.to - x.from, y.to - y.from) * scale;
            let uv = uv_region(
                ((shown.min + Vec2::new(x.at, y.at)) / image).into(),
                (Vec2::new(x.len, y.len) / image).into(),
            );
            let quad = SpriteInstance::new(at.into(), drawn.into(), [0.0; 2], t.rotation, color).with_uv(uv);
            list.push_styled(s.texture.id, style, s.z, quad);
        });
    });
}

/// What sprite `s` covers around its entity, at a scale of 1: as much as its
/// slice says, or its picture.
pub(crate) fn sprite_box(resized: &Resized, s: &Sprite, slice: Option<&SpriteSlice>) -> Rect {
    let size = slice.map_or_else(|| resized.drawn_size(s.texture, s.region), |slice| slice.size);
    let min = -size * resized.pivot(s.texture, s.pivot);
    Rect { min, max: min + size }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(length: f32, borders: [f32; 2], tiled: bool, seen: [f32; 2]) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        pieces(length, 16.0, borders, 1.0, tiled, seen, |p| {
            out.push([p.from, p.to, p.at, p.len])
        });
        out
    }

    #[test]
    fn borders_keep_their_size_and_the_middle_fills_the_rest() {
        let all = [0.0, 1000.0];
        assert_eq!(
            cut(100.0, [4.0, 6.0], false, all),
            [[0.0, 4.0, 0.0, 4.0], [4.0, 94.0, 4.0, 6.0], [94.0, 100.0, 10.0, 6.0]]
        );
        // Repeated: whole tiles, the last one cut.
        let tiles = cut(25.0, [4.0, 6.0], true, all);
        assert_eq!(
            tiles[1..4],
            [[4.0, 10.0, 4.0, 6.0], [10.0, 16.0, 4.0, 6.0], [16.0, 19.0, 4.0, 3.0]]
        );
        // No room for the borders: they share it.
        assert_eq!(
            cut(5.0, [4.0, 6.0], false, all),
            [[0.0, 2.0, 0.0, 4.0], [2.0, 5.0, 10.0, 6.0]]
        );
    }

    #[test]
    fn only_the_repeats_in_view_are_drawn() {
        let tiles = cut(1.0e6, [0.0, 0.0], true, [500_000.0, 500_100.0]);
        assert!(tiles.len() <= 8, "{}", tiles.len());
        assert!(tiles[0][0] <= 500_000.0 && tiles[tiles.len() - 1][1] >= 500_100.0);
    }
}
