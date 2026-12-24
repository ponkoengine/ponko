//! Pictures behind (or in front of) a level that scroll at a speed of their
//! own and fill the view: [`Backdrop`].

use glam::Vec2;
use ponko_ecs::Component;

use crate::camera::Rect;
use crate::ecs::{Sprite, Transform2D};
use crate::render::batch::{DrawList, SpriteInstance, uv_region};
use crate::texture::Resized;

/// On an entity with a [`Sprite`](crate::d2::Sprite): the sprite is a
/// backdrop. It scrolls slower than the camera, repeats, and leaves no gap in
/// a window of any shape: hills, a skyline, clouds.
///
/// Place it where it belongs when the camera is centered on it, as if it were
/// part of the level. From there it follows only
/// [`parallax`](Self::parallax) of the camera's movement.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, hills: Texture, clouds: Texture) {
/// let middle = vec2(160.0, 90.0); // of the first screen
/// ctx.world.spawn((
///     d2::Transform::at(middle),
///     d2::Sprite::new(hills).with_z(-8.0),
///     d2::Backdrop::new(0.35),
/// ));
/// ctx.world.spawn((
///     d2::Transform::at(middle),
///     d2::Sprite::new(clouds).with_z(-9.0),
///     d2::Backdrop::new(0.1).drifting(vec2(-6.0, 0.0)),
/// ));
/// # }
/// ```
///
/// In a [`pixel_art`](crate::game::Game::pixel_art) game it is drawn from whole
/// pixels of the display, so its art stays even and its repeats join without
/// a seam. The sprite's `z`, tint and region, the entity's scale, blend modes
/// and materials work as for any sprite.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default, deny_unknown_fields)]
#[repr(C)] // shared with C/C++ (`PonkoBackdrop`)
pub struct Backdrop {
    /// How much of the camera's movement it follows, sideways and up and
    /// down: 0 stays on the screen as if endlessly far away, 1 moves with the
    /// level, more than 1 is in front of it.
    #[field(range = 0.0..=1.0)]
    pub parallax: Vec2,
    /// How far it moves by itself in a second, in world units: clouds.
    #[field(unit = "px/s")]
    pub drift: Vec2,
    /// It repeats sideways. Default `true`.
    pub repeat_x: bool,
    /// It repeats up and down. Default `false`.
    pub repeat_y: bool,
    /// Where it doesn't repeat, the pixels at its edge go on to the edge of
    /// the view: a sky of one color above, the ground below. Default `true`.
    pub extend: bool,
}

impl Default for Backdrop {
    /// Half the camera's speed, repeated sideways.
    fn default() -> Self {
        Self::new(0.5)
    }
}

impl Backdrop {
    /// Follows `parallax` of the camera's movement both ways, repeated
    /// sideways.
    #[must_use]
    pub const fn new(parallax: f32) -> Self {
        Self {
            parallax: Vec2::splat(parallax),
            drift: Vec2::ZERO,
            repeat_x: true,
            repeat_y: false,
            extend: true,
        }
    }

    /// The same, moving by itself by `speed` world units a second.
    #[must_use]
    pub const fn drifting(self, speed: Vec2) -> Self {
        Self { drift: speed, ..self }
    }

    /// The same, repeated sideways (`x`), up and down (`y`), or both.
    #[must_use]
    pub const fn repeating(self, x: bool, y: bool) -> Self {
        Self {
            repeat_x: x,
            repeat_y: y,
            ..self
        }
    }

    /// How far from its place it is drawn for a camera centered at `center`.
    pub(crate) fn shift(&self, place: Vec2, center: Vec2) -> Vec2 {
        (center - place) * (Vec2::ONE - self.parallax)
    }
}

/// The view a backdrop is drawn for.
pub(crate) struct Seen {
    pub rect: Rect,
    /// The world size of one of the display's pixels, in a pixel-art game.
    pub grid: Option<f32>,
    /// The game's time, in seconds.
    pub time: f64,
}

/// One stretch along an axis: from `from` to `to` of the drawn length,
/// showing the picture from `at` on, `len` pixels of it.
fn spans(
    (size, source): (f32, f32),
    (repeat, extend): (bool, bool),
    [lo, hi]: [f32; 2],
    mut give: impl FnMut([f32; 4]),
) {
    if repeat {
        let (mut i, last) = ((lo / size).floor(), (hi / size).ceil());
        while i < last {
            give([i * size, (i + 1.0) * size, 0.0, source]);
            i += 1.0;
        }
        return;
    }
    if extend && lo < 0.0 {
        give([lo, 0.0, 0.5, 0.0]);
    }
    if lo < size && hi > 0.0 {
        give([0.0, size, 0.0, source]);
    }
    if extend && hi > size {
        give([size, hi, source - 0.5, 0.0]);
    }
}

/// Pushes backdrop `b` with sprite `s`: as many of its repeats as `seen` shows.
pub(crate) fn push(
    list: &mut DrawList,
    resized: &Resized,
    (t, s, b): (&Transform2D, &Sprite, &Backdrop),
    style: u32,
    seen: &Seen,
) {
    // So many repeats are hardly pixels.
    const MOST: f32 = 65_536.0;
    let texture = resized.now(s.texture);
    let shown = s.region.unwrap_or(Rect {
        min: Vec2::ZERO,
        max: texture.size(),
    });
    let shown = crate::texture::inside(shown, texture);
    let source = shown.size();
    let size = source * resized.look(s.texture).scale;
    let there = t.position + b.shift(t.position, seen.rect.center());
    if !(t.scale.cmpne(Vec2::ZERO).all() && size.cmpgt(Vec2::ZERO).all() && there.is_finite()) {
        return;
    }
    // A repeated one starts over, so that it is as exact after a day.
    let drift = |speed: f32, period: f32, repeat: bool| {
        let way = f64::from(speed) * seen.time;
        if repeat && t.rotation == 0.0 {
            way.rem_euclid(f64::from(period)) as f32
        } else {
            way as f32
        }
    };
    let period = size * t.scale.abs();
    let mut position = there
        + Vec2::new(
            drift(b.drift.x, period.x, b.repeat_x),
            drift(b.drift.y, period.y, b.repeat_y),
        );
    if let Some(grid) = seen.grid {
        position = seen.rect.min + ((position - seen.rect.min) / grid).round() * grid;
    }
    let mirror = Vec2::new(if s.flip_x { -1.0 } else { 1.0 }, if s.flip_y { -1.0 } else { 1.0 });
    let pivot = resized.pivot(s.texture, s.pivot);
    let pivot = Vec2::select(mirror.cmplt(Vec2::ZERO), Vec2::ONE - pivot, pivot) * size;
    let scale = t.scale * mirror;
    let turn = Vec2::from_angle(t.rotation);
    // The view in its own pixels, and a little more.
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let view = seen.rect;
    for corner in [
        view.min,
        Vec2::new(view.max.x, view.min.y),
        Vec2::new(view.min.x, view.max.y),
        view.max,
    ] {
        let p = Vec2::new(turn.x, -turn.y).rotate(corner - position) / scale + pivot;
        (lo, hi) = (lo.min(p - 1.0), hi.max(p + 1.0));
    }
    if !(lo.is_finite() && hi.is_finite()) {
        return;
    }
    let count = ((hi - lo) / size).ceil() + 1.0;
    let few = count.x * count.y <= MOST;
    let image = texture.size().max(Vec2::ONE);
    let color = s.color.to_rgba8();
    let (x_axis, y_axis) = (
        (b.repeat_x && few, b.extend || b.repeat_x),
        (b.repeat_y && few, b.extend || b.repeat_y),
    );
    spans((size.y, source.y), y_axis, [lo.y, hi.y], |[y0, y1, v, high]| {
        spans((size.x, source.x), x_axis, [lo.x, hi.x], |[x0, x1, u, wide]| {
            let at = position + turn.rotate((Vec2::new(x0, y0) - pivot) * scale);
            let drawn = Vec2::new(x1 - x0, y1 - y0) * scale;
            let uv = uv_region(
                ((shown.min + Vec2::new(u, v)) / image).into(),
                (Vec2::new(wide, high) / image).into(),
            );
            let quad = SpriteInstance::new(at.into(), drawn.into(), [0.0; 2], t.rotation, color).with_uv(uv);
            list.push_styled(s.texture.id, style, s.z, quad);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn along(repeat: bool, extend: bool, seen: [f32; 2]) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        spans((16.0, 16.0), (repeat, extend), seen, |s| out.push(s));
        out
    }

    #[test]
    fn repeats_cover_what_is_seen_and_no_more() {
        assert_eq!(
            along(true, false, [-20.0, 5.0]),
            [
                [-32.0, -16.0, 0.0, 16.0],
                [-16.0, 0.0, 0.0, 16.0],
                [0.0, 16.0, 0.0, 16.0]
            ]
        );
        assert_eq!(along(true, false, [1600.0, 1616.0]).len(), 1);
    }

    #[test]
    fn the_pixels_at_the_edge_go_on_to_the_edge_of_the_view() {
        assert_eq!(
            along(false, true, [-9.0, 30.0]),
            [[-9.0, 0.0, 0.5, 0.0], [0.0, 16.0, 0.0, 16.0], [16.0, 30.0, 15.5, 0.0]]
        );
        assert_eq!(along(false, true, [40.0, 50.0]), [[16.0, 50.0, 15.5, 0.0]]);
        assert!(along(false, false, [40.0, 50.0]).is_empty());
    }
}
