//! What the frame's 2D cameras see: sprites, 2D skeletons and particles
//! outside all of it are left out before any work goes into them.

use glam::Vec2;

use super::Camera2D;

/// How far past its edges a camera counts as seeing, as a part of what it
/// shows: a camera moved after the drawing systems ran (in a late system of
/// [`Phase::Draw`](crate::game::Phase::Draw)) still finds what comes into
/// view, unless it jumps farther in that one frame.
const MARGIN: f32 = 0.125;

/// What one 2D camera sees.
#[derive(Debug, Clone, Copy)]
pub(crate) struct View2D {
    min: Vec2,
    max: Vec2,
    layers: u32,
}

impl View2D {
    pub(crate) fn of(camera: &Camera2D) -> Self {
        #[cfg(test)]
        if tests::SEES_ALL.get() {
            return Self {
                min: Vec2::NEG_INFINITY,
                max: Vec2::INFINITY,
                layers: u32::MAX,
            };
        }
        let seen = camera.visible_rect();
        let margin = seen.size().abs() * MARGIN + Vec2::ONE;
        Self {
            min: seen.min - margin,
            max: seen.max + margin,
            layers: camera.layers.0,
        }
    }

    /// Whether the camera draws one of `layers` and sees anything of what
    /// lies between `min` and `max`. What can't be told, as at a place that
    /// isn't a number, counts as seen.
    #[inline]
    pub(crate) fn sees(&self, layers: u32, min: Vec2, max: Vec2) -> bool {
        let outside = max.cmplt(self.min) | min.cmpgt(self.max);
        self.layers & layers != 0 && !outside.any()
    }

    /// [`sees`](Self::sees) for a sprite of `size` with its `pivot` at `at`,
    /// however it is turned: a corner is never farther from the pivot than
    /// the sides that lead to it are long.
    #[inline]
    pub(crate) fn sees_sprite(&self, layers: u32, at: Vec2, size: Vec2, pivot: Vec2) -> bool {
        let reach = reach(size, pivot);
        self.sees(layers, at - reach, at + reach)
    }
}

#[inline]
fn reach(size: Vec2, pivot: Vec2) -> Vec2 {
    let sides = size.abs() * pivot.abs().max((Vec2::ONE - pivot).abs());
    Vec2::splat(sides.x + sides.y)
}

/// What all of the frame's 2D cameras see.
#[derive(Debug, Default)]
pub(crate) struct Seen2D {
    views: Vec<View2D>,
}

impl Seen2D {
    /// Notes what `cameras` see now.
    pub(crate) fn note<'a>(&mut self, cameras: impl Iterator<Item = &'a Camera2D>) {
        self.views.clear();
        self.views.extend(cameras.map(View2D::of));
    }

    /// Whether any camera [sees](View2D::sees) it.
    #[inline]
    pub(crate) fn sees(&self, layers: u32, min: Vec2, max: Vec2) -> bool {
        self.views.iter().any(|view| view.sees(layers, min, max))
    }

    /// Whether any camera [sees](View2D::sees_sprite) the sprite.
    #[inline]
    pub(crate) fn sees_sprite(&self, layers: u32, at: Vec2, size: Vec2, pivot: Vec2) -> bool {
        let reach = reach(size, pivot);
        self.sees(layers, at - reach, at + reach)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::camera::{RenderLayers, Viewport};
    use crate::ctx::Ctx;
    use crate::d2::{ParticleEmitter, ParticleSettings, ParticleShape, Sprite, Transform, View};
    use crate::random::Rng;
    use crate::render::batch::{SpriteInstance, f16_value, view_bit};
    use crate::skeleton2d::{BonePose, MeshVertex, Skeleton, SkeletonData, SkinnedMesh, SpritePart};
    use crate::sprite_material::BlendMode;
    use crate::texture::Texture;
    use crate::tilemap::Parallax;

    thread_local! {
        /// Every camera sees everything: the drawing systems leave nothing out.
        pub(super) static SEES_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A bone with a sprite, and one with a mesh that hangs from both.
    fn puppet() -> Arc<SkeletonData> {
        let mut data = SkeletonData::new();
        let root = data.add_bone("root", None, BonePose::IDENTITY, 0.0);
        let arm = data.add_bone("arm", Some(root), BonePose::at(Vec2::new(60.0, 0.0)), 10.0);
        let body = data.add_slot("body", root);
        let part = SpritePart::new(Texture::new(8, 4, 4)).with_size(Vec2::new(30.0, 12.0));
        data.add_attachment(body, "body", part.with_pivot(Vec2::ZERO));
        let sleeve = data.add_slot("sleeve", root);
        let at = |x: f32, y: f32, on: &[(usize, f32)]| MeshVertex::new(Vec2::new(x, y), Vec2::ZERO, on);
        let vertices = vec![
            at(0.0, 0.0, &[(root, 1.0)]),
            at(90.0, 0.0, &[(arm, 1.0)]),
            at(50.0, 25.0, &[(root, 1.0), (arm, 1.0)]),
        ];
        data.add_attachment(
            sleeve,
            "sleeve",
            SkinnedMesh::new(Texture::new(7, 4, 4), vertices, vec![0, 1, 2]),
        );
        Arc::new(data)
    }

    /// `sprites` plain sprites, some with looks, layers and parallax, and
    /// some skeletons and particles, of all sizes and turned every way, over
    /// a world 40 times as large as the window.
    fn world(sprites: usize) -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(640.0, 360.0));
        ctx.set_headless(true);
        let mut rng = Rng::new(7);
        let mut transform = move || {
            let place = Vec2::new(rng.range(-2000.0, 2000.0), rng.range(-1200.0, 1200.0));
            let scale = Vec2::new(rng.range(-3.0, 3.0), rng.range(0.2, 3.0));
            Transform::at(place).rotated(rng.range(0.0, 6.0)).stretched(scale)
        };
        for i in 0..sprites {
            let z = (i % 3) as f32;
            let sprite = Sprite::new(Texture::new(1 + (i % 2) as u32, 32, 20))
                .with_z(z)
                .with_flip_x(i % 5 == 0)
                .with_pivot([Vec2::splat(0.5), Vec2::new(0.0, 1.0), Vec2::new(1.5, 0.5)][i % 3]);
            let e = ctx.world.spawn((transform(), sprite));
            match i % 16 {
                0 => drop(ctx.world.insert(e, BlendMode::Additive)),
                1 => drop(ctx.world.insert(e, RenderLayers::layer(2))),
                2 => drop(ctx.world.insert(
                    e,
                    Parallax {
                        factor: Vec2::splat(0.4),
                        origin: Vec2::ZERO,
                    },
                )),
                _ => {}
            }
        }
        let puppet = puppet();
        for i in 0..200 {
            let mut skeleton = Skeleton::new(puppet.clone());
            let bent = BonePose::at(Vec2::new(60.0, 0.0)).with_rotation(i as f32);
            skeleton.set_bone_pose(1, bent);
            ctx.world.spawn((transform(), skeleton));
        }
        for i in 0..20 {
            let settings = ParticleSettings::default()
                .with_rate(0.0)
                .with_burst(100)
                .with_shape(ParticleShape::Circle { radius: 600.0 })
                .with_size(4.0, 60.0)
                .with_seed(i);
            let (at, mut emitter) = (transform(), ParticleEmitter::new(settings));
            emitter.update(0.0, &at);
            ctx.world.spawn((at, emitter));
        }
        ctx
    }

    /// What is drawn: each sprite or vertex, its layers, its views, and
    /// whether it is a vertex.
    fn drawn(ctx: &mut Ctx) -> Vec<(SpriteInstance, u32, u32, bool)> {
        ctx.draw_world_sprites();
        ctx.draw_particles2d();
        let (instances, batches) = ctx.gfx.draw_list.finish();
        let all = batches
            .iter()
            .flat_map(|b| (b.start..b.end).map(move |i| (i, b.layers, b.views, b.mesh)));
        let all = all.map(|(i, l, v, m)| (instances[i as usize], l, v, m)).collect();
        ctx.gfx.draw_list.clear();
        all
    }

    /// The box around the real corners of a drawn sprite.
    fn corners(s: &SpriteInstance) -> (Vec2, Vec2) {
        let (at, size) = (Vec2::from(s.pos), Vec2::from(s.size));
        let pivot = Vec2::new(f16_value(s.pivot[0]), f16_value(s.pivot[1]));
        let turn = Vec2::from_angle(s.rotation);
        let corners = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE].map(|c| at + turn.rotate((c - pivot) * size));
        let (first, rest) = (corners[0], &corners[1..]);
        rest.iter().fold((first, first), |(lo, hi), c| (lo.min(*c), hi.max(*c)))
    }

    /// What is left out is in no camera's view, and the rest is drawn as if
    /// nothing were: the same, in the same order.
    fn only_the_unseen_is_left_out(ctx: &mut Ctx, what: &str) {
        SEES_ALL.set(true);
        let all = drawn(ctx);
        SEES_ALL.set(false);
        let kept = drawn(ctx);
        let cameras: Vec<Camera2D> = std::iter::once(ctx.camera)
            .chain(ctx.views2d.iter().map(|v| v.camera))
            .collect();
        let in_view = |(lo, hi): (Vec2, Vec2), layers: u32, views: u32| {
            cameras.iter().enumerate().any(|(i, camera)| {
                let seen = camera.visible_rect();
                view_bit(i) & views != 0
                    && camera.layers.0 & layers != 0
                    && lo.cmplt(seen.max).all()
                    && hi.cmpgt(seen.min).all()
            })
        };
        let mut next = kept.iter().peekable();
        let (mut i, mut needed) = (0, 0);
        while i < all.len() {
            let (first, layers, views, mesh) = &all[i];
            let part = if *mesh { &all[i..i + 3] } else { &all[i..=i] };
            let places = part.iter().map(|p| {
                if *mesh {
                    (p.0.pos.into(), p.0.pos.into())
                } else {
                    corners(first)
                }
            });
            let around = places
                .reduce(|a: (Vec2, Vec2), b| (a.0.min(b.0), a.1.max(b.1)))
                .expect("a corner");
            let seen = in_view(around, *layers, *views);
            needed += if seen { part.len() } else { 0 };
            if next.peek() == Some(&&part[0]) {
                next.by_ref().take(part.len()).for_each(drop);
            } else {
                assert!(!seen, "{what}: {first:?} is in view and was left out");
            }
            i += part.len();
        }
        assert_eq!(next.next(), None, "{what}: the order is another");
        assert!(needed > 100, "{what}: {needed} in view");
        assert!(
            kept.len() < needed * 3 && kept.len() < all.len() / 3,
            "{what}: {} of {} drawn, {needed} in view",
            kept.len(),
            all.len()
        );
    }

    #[test]
    fn whatever_a_camera_sees_is_drawn_as_if_nothing_were_left_out() {
        // The second is enough to be shared out over the cores.
        for sprites in [6000, 30_000] {
            let mut ctx = world(sprites);
            only_the_unseen_is_left_out(&mut ctx, "one camera");
            ctx.camera.position = Vec2::new(700.0, -300.0);
            ctx.camera.zoom = 1.5;
            only_the_unseen_is_left_out(&mut ctx, "moved and zoomed in");
            ctx.gfx.set_y_sort(1.0, true);
            only_the_unseen_is_left_out(&mut ctx, "a depth sorted by y");
            // Split screen, and a map of one layer in the corner. They were
            // added this frame: only drawing tells them the window's size.
            let half = |x: f32| Viewport::new(x, 0.0, 0.5, 1.0);
            ctx.camera.rect = half(0.0);
            let mut second = ctx.camera;
            second.rect = half(0.5);
            second.position = Vec2::new(-1500.0, 600.0);
            ctx.views2d.push(View::new(second));
            let mut map = Camera2D::new(Vec2::ONE);
            map.rect = Viewport::new(0.8, 0.0, 0.2, 0.2);
            map.layers = RenderLayers::layer(2);
            map.zoom = 0.1;
            ctx.views2d.push(View::new(map));
            only_the_unseen_is_left_out(&mut ctx, "split screen and a map");
        }
    }

    /// One camera on layer 1 that shows 100 x 100, and one on layer 2 far
    /// from it.
    fn seen() -> Seen2D {
        let view = |x, layers| View2D {
            min: Vec2::new(x, 0.0),
            max: Vec2::new(x + 100.0, 100.0),
            layers,
        };
        Seen2D {
            views: vec![view(0.0, 1), view(1000.0, 2)],
        }
    }

    #[test]
    fn a_turned_scaled_and_off_centre_sprite_is_seen_as_long_as_a_corner_is() {
        let seen = seen();
        // Its real corners against the view, all around it.
        let (mut inside, mut left_out) = (0, 0);
        for step in 0..4000 {
            let f = step as f32;
            let at = Vec2::new((f * 7.31) % 400.0 - 150.0, (f * 3.77) % 400.0 - 150.0);
            let size = Vec2::new((f * 1.9) % 180.0 - 90.0, (f * 5.3) % 60.0 - 30.0);
            let pivot = Vec2::new((f * 0.37) % 3.0 - 1.0, (f * 0.61) % 1.0);
            let turn = Vec2::from_angle(f * 0.71);
            let corners = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE].map(|c| at + turn.rotate((c - pivot) * size));
            let (min, max) = corners.iter().fold((at, at), |(lo, hi), c| (lo.min(*c), hi.max(*c)));
            let drawn = min.cmple(Vec2::splat(100.0)).all() && max.cmpge(Vec2::ZERO).all();
            let kept = seen.sees_sprite(1, at, size, pivot);
            assert!(
                kept || !drawn,
                "sprite {step} at {at}, {size}, pivot {pivot} is in view"
            );
            inside += usize::from(drawn);
            left_out += usize::from(!kept);
        }
        assert!(inside > 200 && left_out > 200, "{inside} in view, {left_out} left out");
    }

    #[test]
    fn a_camera_sees_only_what_is_on_its_layers() {
        let seen = seen();
        let there = |layers, x: f32| seen.sees_sprite(layers, Vec2::new(x, 50.0), Vec2::ONE, Vec2::splat(0.5));
        assert!(there(1, 50.0) && there(2, 1050.0) && there(3, 50.0));
        assert!(!there(1, 1050.0) && !there(2, 50.0) && !there(3, 500.0));
        assert!(there(1, f32::NAN), "what can't be told is drawn");
    }
}
