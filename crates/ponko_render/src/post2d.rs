//! Full-screen looks for 2D games: [`Post2D`] (`ctx.gfx.post2d`) with bloom,
//! a vignette, a color table and an old television, and a game's own
//! [`ScreenEffect2D`]s. Works without the `3d` feature.

use crate::texture::Texture;
use glam::Vec4;

/// How the finished 2D world is shown: `ctx.gfx.post2d`. Set a field and the
/// next frame has the look; the default changes nothing and costs nothing.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// ctx.gfx.post2d.bloom = 0.5;
/// ctx.gfx.post2d.vignette = 0.3;
/// // On death: fade the color out.
/// ctx.gfx.post2d.saturation = 0.0;
/// // An old television.
/// ctx.gfx.post2d.crt = Some(d2::Crt::default());
/// # }
/// ```
///
/// It runs over everything drawn in the world (sprites, tilemaps, particles,
/// their light, and a 3D scene behind them), once for each camera of a split
/// screen. A camera inside another's picture (a minimap) is part of that
/// picture for the glow, the vignette, the colors and the television;
/// [`effects`](Self::effects) run there with its own view of the world. The UI is drawn on top, untouched, unless
/// [`include_ui`](Self::include_ui) is on. A frame with a look draws the
/// world into an image of the window's size (16-bit float) first, then takes
/// one full-screen pass, one more for each of [`effects`](Self::effects) and
/// about ten small ones for bloom.
#[derive(Debug, Clone, PartialEq)]
pub struct Post2D {
    /// How strongly bright places glow into what is around them. 0 (the
    /// default) is off, 0.5 a soft glow, above 1 a neon sign. Sprites drawn
    /// with [`BlendMode::Additive`](crate::render::BlendMode::Additive) add
    /// up past white and glow the most.
    pub bloom: f32,
    /// How bright a color has to be to glow, 0 to 1 (white). Default 0.7.
    pub bloom_threshold: f32,
    /// How dark the corners get, 0 (the default) to 1.
    pub vignette: f32,
    /// How colorful the picture is: 1 (the default) as drawn, 0 gray, above
    /// 1 more colorful.
    pub saturation: f32,
    /// A color table: a strip of `n` squares of `n` x `n` pixels (for example
    /// 1024 x 32), red across each square, green down it, blue from square to
    /// square; [`neutral_lut`](Self::neutral_lut) makes one that changes
    /// nothing. Paint over a screenshot with a neutral table in it to grade a
    /// level. The same tables work in 3D. Default none.
    pub lut: Option<Texture>,
    /// The look of an old television or arcade screen. Default none.
    pub crt: Option<Crt>,
    /// The game's own effects, run in this order before the looks above.
    pub effects: Vec<ScreenEffect2D>,
    /// The UI and what is drawn on the screen get the look too. Default
    /// `false`. With a [`curve`](Crt::curve) the pointer still points where
    /// it is in the window, a little beside what is shown near the corners.
    pub include_ui: bool,
}

impl Default for Post2D {
    fn default() -> Self {
        Self {
            bloom: 0.0,
            bloom_threshold: 0.7,
            vignette: 0.0,
            saturation: 1.0,
            lut: None,
            crt: None,
            effects: Vec::new(),
            include_ui: false,
        }
    }
}

impl Post2D {
    /// Whether anything here changes the picture.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.bloom > 0.0
            || self.vignette > 0.0
            || self.saturation != 1.0
            || self.lut.is_some()
            || self.crt.is_some()
            || !self.effects.is_empty()
    }

    /// A color table of `n` steps per color (2 to 64) that changes nothing,
    /// as RGBA pixels `n * n` wide and `n` high: the starting point for
    /// [`lut`](Self::lut).
    ///
    /// ```
    /// let (width, height, pixels) = ponko::d2::Post::neutral_lut(16);
    /// assert_eq!((width, height, pixels.len()), (256, 16, 256 * 16 * 4));
    /// ```
    ///
    /// # Panics
    ///
    /// If `n` is not between 2 and 64.
    #[must_use]
    pub fn neutral_lut(n: u32) -> (u32, u32, Vec<u8>) {
        assert!(
            (2..=64).contains(&n),
            "a color table has 2 to 64 steps per color, not {n}"
        );
        let step = |i: u32| ((i * 255 + (n - 1) / 2) / (n - 1)) as u8;
        let mut pixels = Vec::with_capacity((n * n * n * 4) as usize);
        for g in 0..n {
            for b in 0..n {
                pixels.extend((0..n).flat_map(|r| [step(r), step(g), step(b), 255]));
            }
        }
        (n * n, n, pixels)
    }
}

/// An old television or arcade screen: [`Post2D::crt`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crt {
    /// Bright lines from top to bottom. Default 240, as a console's picture.
    /// A window too low to show them (under three pixels each) gets fewer.
    pub lines: f32,
    /// How dark it is between the lines, 0 to 1. Default 0.45.
    pub scanlines: f32,
    /// How far the glass bulges, 0 (flat) to about 0.3. Default 0.05.
    pub curve: f32,
    /// How far red and blue land beside green toward the edges, in pixels
    /// of a picture 240 lines high. Default 0.4.
    pub fringe: f32,
}

impl Default for Crt {
    fn default() -> Self {
        Self {
            lines: 240.0,
            scanlines: 0.45,
            curve: 0.05,
            fringe: 0.4,
        }
    }
}

/// A game's own full-screen effect for 2D: WGSL with one function,
///
/// ```wgsl
/// // The picture waves like under water; params[0].x is how much.
/// fn effect(p: Pixel) -> vec4<f32> {
///     let wave = sin(p.world.y * 0.05 + p.time * 2.0) * material.params[0].x;
///     return screen_color(p.uv + vec2<f32>(wave, 0.0));
/// }
/// ```
///
/// called for every pixel. `p.color` is the picture there so far, `p.uv` runs
/// from 0 to 1 over the camera's part of the screen, `p.world` is the place
/// in the world, `p.screen` and `p.size` count pixels, and `p.time` the
/// seconds since the game started. `screen_color(uv)` reads the picture
/// anywhere, `world_to_uv(world)` and `uv_to_world(uv)` go between the two;
/// `material.params[0]` to `[3]`, `material_sample0(uv)` and
/// `material_sample1(uv)` read what the [`ScreenEffect2D`] brings. Colors
/// are linear, with 1 as white and more where bloom will glow.
///
/// Load one with `Graphics::load_effect2d`; free it with
/// `Graphics::free`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)] // shared with C/C++ (`PonkoEffect2D`)
pub struct Effect2D {
    #[doc(hidden)]
    pub id: u32,
}

/// One entry of [`Post2D::effects`]: an [`Effect2D`] with its settings.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, at: Vec2, radius: f32) {
/// let wave = ctx.gfx.load_effect2d("shaders/shockwave.wgsl");
/// ctx.gfx.post2d.effects.push(d2::ScreenEffect::new(wave).with_param(0, [at.x, at.y, radius, 1.0]));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenEffect2D {
    /// The shader.
    pub effect: Effect2D,
    /// Four values it reads as `material.params[0]` to `[3]`. Default zero.
    pub params: [Vec4; 4],
    /// Images it reads with `material_sample0` and `material_sample1`
    /// (`None`: white).
    pub textures: [Option<Texture>; 2],
}

impl ScreenEffect2D {
    /// Runs `effect` with every setting zero.
    #[must_use]
    pub fn new(effect: Effect2D) -> Self {
        Self {
            effect,
            params: [Vec4::ZERO; 4],
            textures: [None; 2],
        }
    }

    /// The same with `material.params[index]` set to `value`.
    ///
    /// # Panics
    ///
    /// If `index` is 4 or more.
    #[must_use]
    pub fn with_param(mut self, index: usize, value: impl Into<Vec4>) -> Self {
        assert!(index < 4, "ponko: a screen effect has params 0 to 3, not {index}");
        self.params[index] = value.into();
        self
    }

    /// The same with image `index` (0 or 1) set to `texture`.
    ///
    /// # Panics
    ///
    /// If `index` is 2 or more.
    #[must_use]
    pub fn with_texture(mut self, index: usize, texture: Texture) -> Self {
        assert!(index < 2, "ponko: a screen effect has textures 0 and 1, not {index}");
        self.textures[index] = Some(texture);
        self
    }
}

/// The variant name in 2D effects' diagnostics.
#[doc(hidden)]
pub const VARIANT: &str = "2d effect";

/// The game's WGSL between the engine's code: what is compiled.
#[must_use]
#[doc(hidden)]
pub fn compose(user: &str) -> String {
    // The markers are what `render::diagnose` finds the game's code by.
    let parts = [
        include_str!("render/post2d_prelude.wgsl"),
        "\n// ---- the game's effect\n",
        user,
        "\n// ---- the engine's entry points\n",
        include_str!("render/post2d_effect.wgsl"),
    ];
    crate::render::with_image_names(parts.concat())
}
