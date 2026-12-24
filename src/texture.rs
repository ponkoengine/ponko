//! Images you can draw as sprites, and parameters for placing, tinting,
//! and filtering them.
//!
//! See [Drawing sprites](https://ponko.dev/guide/drawing.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `drawing.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS). Tests: the 2D render tests
//! (`draw_order_render_test.rs`, `views2d_render_test.rs`, `atlas_render_test.rs`, ...). Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: the
//! packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
//! 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and WebKit on WebGL2;
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: a run on Linux and Windows recorded under
//! `check-results/` for this release (#500, #528); the level is tested until it lands (#474).

#![deny(missing_docs)]

use std::collections::HashMap;

use glam::Vec2;

use crate::camera::Rect;
use crate::color::Color;

/// A handle to an image, with its width and height in pixels when the
/// handle was made. Copies refer to the same image, so freeing it
/// invalidates every copy, and two handles are equal when they name the same
/// image.
///
/// An image loaded from a file can change its size while the game runs, with
/// [hot reload](crate::game::Game::hot_reload): every copy of the handle draws
/// the new image, and
/// [`Graphics::texture_size`](crate::gfx::Graphics::texture_size) is its size
/// now.
///
/// Get one from [`Graphics::load_texture`](crate::gfx::Graphics::load_texture) or
/// [`Graphics::create_texture`](crate::gfx::Graphics::create_texture).
///
/// ```
/// use ponko::prelude::*;
///
/// Game::new("Textures", 1, 1).run_headless_with(0, |ctx| {
///     let stripe = ctx.gfx.create_texture(2, 1, &[255; 8]);
///     assert_eq!(stripe.size(), vec2(2.0, 1.0));
/// });
/// ```
#[derive(Debug, Clone, Copy)]
#[repr(C)] // shared with C/C++ (`PonkoTexture`)
pub struct Texture {
    pub(crate) id: u32,
    width: u32,
    height: u32,
}

impl PartialEq for Texture {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Texture {}

impl std::hash::Hash for Texture {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// The textures whose image got another size after they were made (a file
/// edited while the game runs), with the size it has now. The handles the
/// game holds keep the size they were made with, so whatever turns pixels of
/// a texture into places in it asks here first.
#[derive(Debug, Default)]
pub(crate) struct Resized {
    now: HashMap<u32, Texture>,
    /// What is said of the images that something is said of.
    looks: HashMap<u32, Look>,
    changes: u64,
}

/// How a sprite of an image is drawn where the sprite says nothing else
/// (`import.json`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look {
    /// The size of one of its pixels, in world units.
    pub scale: f32,
    /// The point it hangs from, for a sprite that has its own in the middle.
    pub pivot: Option<Vec2>,
    /// How much of each side isn't stretched, in pixels.
    pub corners: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            scale: 1.0,
            pivot: None,
            corners: 0.0,
        }
    }
}

impl Resized {
    /// `texture` with its size now, if it changed since a handle was made.
    #[inline]
    pub(crate) fn get(&self, texture: Texture) -> Option<Texture> {
        if self.now.is_empty() {
            return None; // nearly every game, every frame
        }
        self.now.get(&texture.id).copied()
    }

    /// `texture` with the size it has now.
    #[inline]
    pub(crate) fn now(&self, texture: Texture) -> Texture {
        self.get(texture).unwrap_or(texture)
    }

    /// The size `region` of `texture` is drawn at, in world units: the region's,
    /// less what the image no longer has, or without one the image's now.
    pub(crate) fn drawn_size(&self, texture: Texture, region: Option<Rect>) -> Vec2 {
        let pixels = match (region, self.get(texture)) {
            (None, now) => now.unwrap_or(texture).size(),
            (Some(r), None) => r.size(),
            (Some(r), Some(now)) => inside(r, now).size(),
        };
        pixels * self.look(texture).scale
    }

    /// What is said of `texture`'s image.
    #[inline]
    pub(crate) fn look(&self, texture: Texture) -> Look {
        if self.looks.is_empty() {
            return Look::default();
        }
        self.looks.get(&texture.id).copied().unwrap_or_default()
    }

    /// The point a sprite of `texture` hangs from whose own is `pivot`: the
    /// middle, which it has unless something else is said, is the image's.
    #[inline]
    pub(crate) fn pivot(&self, texture: Texture, pivot: Vec2) -> Vec2 {
        match self.look(texture).pivot {
            Some(own) if pivot == Vec2::splat(0.5) => own,
            _ => pivot,
        }
    }

    /// Notes what is said of texture `id`'s image.
    pub(crate) fn set_look(&mut self, id: u32, look: Look) {
        let was = if look == Look::default() {
            self.looks.remove(&id)
        } else {
            self.looks.insert(id, look)
        };
        if was.unwrap_or_default() != look {
            self.changes += 1;
        }
    }

    /// Notes the size `texture` has from now on.
    pub(crate) fn set(&mut self, texture: Texture) {
        self.now.insert(texture.id, texture);
        self.changes += 1;
    }

    /// Texture `id` was freed.
    pub(crate) fn forget(&mut self, id: u32) {
        self.now.remove(&id);
        self.looks.remove(&id);
    }

    /// Goes up with every size that changed.
    pub(crate) fn changes(&self) -> u64 {
        self.changes
    }
}

/// The part of `region` that is inside `texture`; empty, at its edge, for
/// one that is all outside.
pub(crate) fn inside(region: Rect, texture: Texture) -> Rect {
    let size = texture.size();
    Rect {
        min: region.min.min(size),
        max: region.max.min(size),
    }
}

impl Texture {
    pub(crate) const fn new(id: u32, width: u32, height: u32) -> Self {
        Self { id, width, height }
    }

    /// Width in pixels when the handle was made. An image edited while the
    /// game runs can have another by now:
    /// [`Graphics::texture_size`](crate::gfx::Graphics::texture_size).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(tex: Texture) {
    /// let w = tex.width();
    /// # }
    /// ```
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels when the handle was made (see [`width`](Self::width)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(tex: Texture) {
    /// let h = tex.height();
    /// # }
    /// ```
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Size in pixels as a vector, when the handle was made (see
    /// [`width`](Self::width)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(tex: Texture) {
    /// let half = tex.size() / 2.0;
    /// # }
    /// ```
    #[must_use]
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width as f32, self.height as f32)
    }
}

/// How a texture looks when drawn bigger or smaller than its pixels:
/// [`Graphics::set_texture_filter`](crate::gfx::Graphics::set_texture_filter).
///
/// ```
/// # use ponko::prelude::*;
/// assert_eq!(TextureFilter::default(), TextureFilter::Linear);
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let tiles = ctx.gfx.create_texture(1, 1, &[255; 4]);
///     ctx.gfx.set_texture_filter(tiles, TextureFilter::Nearest); // crisp pixel art
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureFilter {
    /// Smooth blending between pixels (default): photos, painted art.
    #[default]
    Linear,
    /// Hard pixel edges: pixel art. Neither filter takes color from the
    /// neighboring frames of a sheet, so sheets need no border between
    /// frames.
    Nearest,
}

use crate::draw_space::DrawSpace;

/// Optional settings for [`Graphics::draw_ex`](crate::gfx::Graphics::draw_ex).
/// Start from `DrawParams::default()` and change what you need.
///
/// ```
/// # use ponko::prelude::*;
/// # fn update(ctx: &mut Ctx, tex: Texture) {
/// ctx.gfx.draw_ex(
///     tex,
///     vec2(100.0, 100.0),
///     DrawParams::default().with_rotation(0.5).with_scale(vec2(2.0, 2.0)).with_color(Color::RED),
/// );
/// # }
/// ```
///
/// It is `#[non_exhaustive]`, so later versions can add settings: start
/// from `DrawParams::default()` and chain the `with_*` methods (or set the
/// public fields on a mutable value).
///
/// # Defaults and cost
///
/// [`Default`] draws the whole texture at its own size, unrotated, untinted,
/// at `z` 0, pivoted on its center, in world units through the camera, with
/// alpha blending and the built-in look. Whatever the settings, a sprite
/// uploads 36 bytes per frame. Consecutive sprites (after sorting by `z`)
/// with the same texture, clip, blend mode and material are one instanced
/// draw call, so alternating blend modes or materials between sprites ends a
/// batch and costs another draw call; rotation, scale, tint and pivot are free.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DrawParams {
    /// Size multiplier. Negative values flip the sprite. Default `(1, 1)`.
    pub scale: Vec2,
    /// Rotation in radians, clockwise on screen. Default `0`.
    pub rotation: f32,
    /// Tint multiplied with the texture. Default white (no tint).
    pub color: Color,
    /// Draw order: higher `z` is drawn on top. Sprites with equal `z` are
    /// drawn in the order you call `draw`, or by where they stand
    /// ([`Graphics::set_y_sort`](crate::gfx::Graphics::set_y_sort)). Default
    /// `0`.
    pub z: f32,
    /// Which point of the sprite sits at the draw position and is rotated
    /// around: `(0, 0)` top-left, `(0.5, 0.5)` center (default), `(1, 1)` bottom-right.
    pub pivot: Vec2,
    /// Draw in window pixels, ignoring the camera, on top of the world:
    /// for UI and HUDs. Default `false` (world units, through the camera).
    pub screen: bool,
    /// The part of the texture to draw, in texture pixels (a frame of a
    /// [`SpriteSheet`](crate::sheet::SpriteSheet)). Default `None`: all of it.
    pub region: Option<crate::camera::Rect>,
    /// How it combines with what's behind it. Default [`BlendMode::Alpha`](crate::render::BlendMode::Alpha).
    pub blend: crate::render::BlendMode,
    /// A custom look ([`SpriteMaterial`](crate::render::SpriteMaterial)).
    /// Default `None`: the built-in look, texture × tint.
    pub material: Option<crate::render::SpriteMaterial>,
}

impl Default for DrawParams {
    fn default() -> Self {
        Self {
            scale: Vec2::ONE,
            rotation: 0.0,
            color: Color::WHITE,
            z: 0.0,
            pivot: Vec2::splat(0.5),
            screen: false,
            region: None,
            blend: crate::render::BlendMode::Alpha,
            material: None,
        }
    }
}

impl DrawParams {
    /// Same settings with size multiplier `scale` (negative flips).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mirrored = DrawParams::default().with_scale(vec2(-1.0, 1.0));
    /// assert_eq!(mirrored.scale, vec2(-1.0, 1.0));
    /// ```
    #[must_use]
    pub fn with_scale(self, scale: Vec2) -> Self {
        Self { scale, ..self }
    }
    /// Same settings rotated `rotation` radians, clockwise on screen.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let quarter_turn = DrawParams::default().with_rotation(std::f32::consts::FRAC_PI_2);
    /// assert_eq!(quarter_turn.rotation, std::f32::consts::FRAC_PI_2);
    /// ```
    #[must_use]
    pub fn with_rotation(self, rotation: f32) -> Self {
        Self { rotation, ..self }
    }
    /// Same settings with tint `color`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let hurt = DrawParams::default().with_color(Color::RED);
    /// assert_eq!(hurt.color, Color::RED);
    /// ```
    #[must_use]
    pub fn with_color(self, color: Color) -> Self {
        Self { color, ..self }
    }
    /// Same settings with draw order `z` (higher is on top).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(DrawParams::default().with_z(5.0).z > DrawParams::default().z);
    /// ```
    #[must_use]
    pub fn with_z(self, z: f32) -> Self {
        Self { z, ..self }
    }
    /// Same settings with a different pivot (`(0, 0)` = top-left corner).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// // Rotate a door around its hinge instead of its middle.
    /// let door = DrawParams::default().with_pivot(vec2(0.0, 0.5)).with_rotation(0.3);
    /// assert_eq!(door.pivot, vec2(0.0, 0.5));
    /// ```
    #[must_use]
    pub fn with_pivot(self, pivot: Vec2) -> Self {
        Self { pivot, ..self }
    }
    /// Selects world units through the camera or window pixels for a HUD.
    #[must_use]
    pub fn with_space(self, space: DrawSpace) -> Self {
        Self {
            screen: matches!(space, DrawSpace::Screen),
            ..self
        }
    }
    /// Same settings drawing only `region` of the texture (texture pixels).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let p = DrawParams::default().with_region(Rect::new(16.0, 0.0, 16.0, 16.0)).with_z(2.0);
    /// assert_eq!(p.region, Some(Rect::new(16.0, 0.0, 16.0, 16.0)));
    /// assert_eq!((p.z, p.scale), (2.0, Vec2::ONE));
    /// ```
    #[must_use]
    pub fn with_region(self, region: crate::camera::Rect) -> Self {
        Self {
            region: Some(region),
            ..self
        }
    }
    /// Same settings with blend mode `blend`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::BlendMode;
    /// # fn update(ctx: &mut Ctx, spark: Texture) {
    /// ctx.gfx.draw_ex(spark, vec2(50.0, 50.0), DrawParams::default().with_blend(BlendMode::Additive));
    /// # }
    /// ```
    #[must_use]
    pub fn with_blend(self, blend: crate::render::BlendMode) -> Self {
        Self { blend, ..self }
    }
    /// Same settings drawn with sprite material `material`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, glow: ponko::render::SpriteMaterial) {
    /// let params = DrawParams::default().with_material(glow);
    /// assert_eq!(params.material, Some(glow));
    /// # }
    /// ```
    #[must_use]
    pub fn with_material(self, material: crate::render::SpriteMaterial) -> Self {
        Self {
            material: Some(material),
            ..self
        }
    }
}
