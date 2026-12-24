//! Built-in components and systems. They are ordinary ECS data and code: you
//! can query them, remove the systems, or replace them with your own.

use glam::Vec2;

use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::texture::Texture;
use ponko_ecs::Component;

pub use ponko_base::transform::Transform2D;

/// Makes an entity visible: drawn at its [`d2::Transform`](crate::d2::Transform) by the built-in
/// [`draw_sprites`] system.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("Sprites", 800, 600).run_headless_with(0, |ctx| {
///     let pixel = ctx.gfx.create_texture(1, 1, &[255; 4]);
///     let marker = ctx.world.spawn((
///         ponko::d2::Transform::at(vec2(400.0, 300.0)),
///         Sprite::new(pixel).with_color(Color::RED).with_z(1.0),
///     ));
///     assert_eq!(ctx.world.get::<Sprite>(marker).unwrap().z, 1.0);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Component)]
pub struct Sprite {
    /// The image to draw.
    #[field(asset = "image")]
    pub texture: Texture,
    /// Tint multiplied with the texture. Default white (no tint).
    pub color: Color,
    /// Draw order: higher is on top. Default `0`.
    pub z: f32,
    /// Point of the sprite placed at the position: `(0.5, 0.5)` = center (default).
    #[field(range = 0.0..=1.0)]
    pub pivot: Vec2,
    /// The part of the texture to show, in texture pixels (a frame of a
    /// [`SpriteSheet`](crate::sheet::SpriteSheet)). `None` (default) shows all of it.
    #[field(unit = "px")]
    pub region: Option<Rect>,
    /// Mirror the image left to right, in place: the sprite covers the same
    /// rectangle (same pivot, same bounds) and shows its region flipped.
    ///
    /// Unlike a negative [`Transform`](crate::d2::Transform) scale it leaves
    /// attached children and their offsets alone. Default `false`.
    pub flip_x: bool,
    /// Mirror the image top to bottom, in place, like [`flip_x`](Self::flip_x).
    /// Default `false`.
    pub flip_y: bool,
}

impl Sprite {
    /// A sprite showing `texture`, untinted, centered on the position.
    /// A pivot of `(0.5, 0.5)` places the middle of the image at the entity's
    /// transform position.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Sprites", 1, 1).run_headless_with(0, |ctx| {
    ///     let texture = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     let sprite = Sprite::new(texture);
    ///     assert_eq!(sprite.pivot, Vec2::splat(0.5));
    ///     assert_eq!(sprite.color, Color::WHITE);
    /// });
    /// ```
    #[must_use]
    pub fn new(texture: Texture) -> Self {
        Self {
            texture,
            color: Color::WHITE,
            z: 0.0,
            pivot: Vec2::splat(0.5),
            region: None,
            flip_x: false,
            flip_y: false,
        }
    }

    /// Same sprite showing only `region` of its texture (texture pixels).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(tiles: Texture) {
    /// let grass = ponko::d2::Sprite::new(tiles).with_region(Rect::new(16.0, 0.0, 16.0, 16.0));
    /// # }
    /// ```
    #[must_use]
    pub fn with_region(self, region: Rect) -> Self {
        Self {
            region: Some(region),
            ..self
        }
    }

    /// Same sprite with tint `color`.
    #[must_use]
    pub fn with_color(self, color: Color) -> Self {
        Self { color, ..self }
    }

    /// Same sprite with draw order `z` (higher is on top).
    #[must_use]
    pub fn with_z(self, z: f32) -> Self {
        Self { z, ..self }
    }

    /// Same sprite with a different pivot (`(0, 0)` = top-left corner).
    #[must_use]
    pub fn with_pivot(self, pivot: Vec2) -> Self {
        Self { pivot, ..self }
    }

    /// Same sprite, mirrored left to right (`true`) or not, in place: see
    /// [`flip_x`](Self::flip_x). A character turns around by setting the field:
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(hero: Texture, velocity: Vec2) {
    /// let mut sprite = ponko::d2::Sprite::new(hero).with_flip_x(true);
    /// sprite.flip_x = velocity.x < 0.0; // face the way it walks
    /// # }
    /// ```
    #[must_use]
    pub fn with_flip_x(self, flip_x: bool) -> Self {
        Self { flip_x, ..self }
    }

    /// Same sprite, mirrored top to bottom (`true`) or not, in place: see
    /// [`flip_y`](Self::flip_y).
    #[must_use]
    pub fn with_flip_y(self, flip_y: bool) -> Self {
        Self { flip_y, ..self }
    }
}

/// Built-in system: draws every entity that has a [`d2::Transform`](crate::d2::Transform) and a
/// [`Sprite`]. [`Game`](crate::game::Game) runs it every frame by default.
/// Sprites that neither [`ctx.camera`](crate::ctx::Ctx::camera) nor one of
/// [`ctx.views2d`](crate::ctx::Ctx::views2d) sees, as they are placed when it
/// runs, cost next to nothing: they are left out before anything is sorted.
///
/// Replace it with your own renderer like this:
///
/// ```no_run
/// # use ponko::prelude::*;
/// fn my_draw(ctx: &mut Ctx) { /* ... */ }
///
/// Game::new("Custom", 800, 600)
///     .remove(Systems::DRAW_SPRITES)
///     .system(my_draw)
///     .run();
/// ```
pub fn draw_sprites(ctx: &mut Ctx) {
    crate::fog::without_hidden(ctx, |ctx| {
        ctx.draw_world_sprites();
        ctx.draw_world_texts();
    });
}
