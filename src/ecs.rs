//! Built-in components and systems. They are ordinary ECS data and code: you
//! can query them, remove the systems, or replace them with your own.

use glam::Vec2;

use crate::camera::Rect;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::texture::Texture;
use ponko_ecs::Component;

/// Where an entity is: position, rotation and scale.
///
/// Positions are in 2D world units. The default camera maps them to logical
/// window pixels, with `(0, 0)` at the top left and y increasing downward.
///
/// ```
/// # use ponko::prelude::*;
/// let t = ponko::d2::Transform::at(vec2(100.0, 50.0)).rotated(0.5);
/// assert_eq!(t.position, vec2(100.0, 50.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
#[repr(C)] // shared with C/C++ (`PonkoTransform2D`)
pub struct Transform2D {
    /// Where the entity is, in 2D world units (window pixels while the
    /// camera is at its default position and zoom).
    pub position: Vec2,
    /// Radians, clockwise on screen.
    #[field(angle)]
    pub rotation: f32,
    /// Size multiplier; negative flips. Default `(1, 1)`.
    pub scale: Vec2,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            rotation: 0.0,
            scale: Vec2::ONE,
        }
    }
}

impl Transform2D {
    /// Places an entity at `position` in 2D world units, with zero rotation
    /// and unit scale.
    ///
    /// ```
    /// use ponko::{d2::Transform, prelude::*};
    ///
    /// let transform = Transform::at(vec2(32.0, 16.0));
    /// assert_eq!(transform.position, vec2(32.0, 16.0));
    /// assert_eq!(transform.scale, Vec2::ONE);
    /// ```
    #[must_use]
    pub fn at(position: Vec2) -> Self {
        Self {
            position,
            ..Default::default()
        }
    }

    /// Same transform, rotated to `rotation` radians.
    #[must_use]
    pub fn rotated(self, rotation: f32) -> Self {
        Self { rotation, ..self }
    }

    /// The same, `scale` times as large as it is made.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d2::Transform::default().scaled(2.0).scale, Vec2::splat(2.0));
    /// ```
    #[must_use]
    pub fn scaled(self, scale: f32) -> Self {
        self.stretched(Vec2::splat(scale))
    }

    /// The same, with its own `scale` along each axis; a negative one mirrors
    /// it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d2::Transform::default().stretched(vec2(-1.0, 1.0)).scale.x, -1.0);
    /// ```
    #[must_use]
    pub fn stretched(self, scale: Vec2) -> Self {
        Self { scale, ..self }
    }

    /// `local`, given as seen from this transform, in the world: turned,
    /// stretched and (by a negative scale) mirrored with it. A muzzle on a
    /// gun, a part of a prefab.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let hero = ponko::d2::Transform::at(vec2(100.0, 0.0)).stretched(vec2(-1.0, 1.0)); // faces left
    /// let muzzle = hero.to_world(&ponko::d2::Transform::at(vec2(20.0, -4.0)).rotated(0.5));
    /// assert_eq!((muzzle.position, muzzle.rotation), (vec2(80.0, -4.0), -0.5));
    /// ```
    #[must_use]
    pub fn to_world(&self, local: &Self) -> Self {
        Self {
            position: self.position + Vec2::from_angle(self.rotation).rotate(local.position * self.scale),
            rotation: self.rotation + self.mirrored(local.rotation),
            scale: self.scale * local.scale,
        }
    }

    /// `world` as seen from this transform: undoes
    /// [`to_world`](Self::to_world), exactly unless a scale is zero, or
    /// uneven and turned.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let tank = ponko::d2::Transform::at(vec2(10.0, 0.0)).scaled(2.0);
    /// let local = tank.to_local(&ponko::d2::Transform::at(vec2(14.0, 0.0)));
    /// assert_eq!(local.position, vec2(2.0, 0.0));
    /// ```
    #[must_use]
    pub fn to_local(&self, world: &Self) -> Self {
        let scale = Vec2::select(self.scale.cmpeq(Vec2::ZERO), Vec2::ONE, self.scale);
        Self {
            position: Vec2::from_angle(-self.rotation).rotate(world.position - self.position) / scale,
            rotation: self.mirrored(world.rotation - self.rotation),
            scale: world.scale / scale,
        }
    }

    /// `turn` as it turns seen through this transform's scale: the other way
    /// round when that flips one axis. Its own inverse.
    fn mirrored(&self, turn: f32) -> f32 {
        if (self.scale.x < 0.0) == (self.scale.y < 0.0) {
            turn
        } else {
            -turn
        }
    }
}

impl From<Vec2> for Transform2D {
    /// [`Transform2D::at`].
    fn from(position: Vec2) -> Self {
        Self::at(position)
    }
}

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
    ctx.draw_world_sprites();
}
