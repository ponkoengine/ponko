//! Blend modes and custom shaders for sprites and immediate 2D draws:
//! [`BlendMode`], [`SpriteShader`], [`SpriteMaterial`] and
//! [`SpriteMaterialDesc`], re-exported from `d2` and
//! [`render`](crate::render).

#![deny(missing_docs)]

use crate::texture::Texture;
use glam::Vec4;
use ponko_ecs::Component;

/// How a sprite's pixels combine with what is already drawn behind them.
///
/// Add it to an entity next to its `Sprite`, or pass
/// it with [`DrawParams::with_blend`](crate::texture::DrawParams::with_blend)
/// for an immediate draw. Sprites without one blend by their alpha.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::render::BlendMode;
/// # fn setup(ctx: &mut Ctx, glow: Texture) {
/// ctx.world.spawn((
///     ponko::d2::Transform::at(vec2(200.0, 150.0)),
///     ponko::d2::Sprite::new(glow).with_color(Color::rgb(1.0, 0.6, 0.2)),
///     BlendMode::Additive, // brightens what's behind it
/// ));
/// # }
/// ```
///
/// Every mode works with the built-in look and with a [`SpriteMaterial`]'s
/// shader, on every GPU (WebGL2 included); each mode is its own batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Component)]
#[repr(u32)]
#[non_exhaustive]
pub enum BlendMode {
    /// Covers what's behind by the pixel's alpha (the default).
    #[default]
    Alpha = 0,
    /// Adds the color, weighted by alpha, to what's behind: glows, fire,
    /// sparks, light. Never darkens.
    Additive = 1,
    /// Multiplies what's behind by the color: shadows, tinted glass,
    /// darkening. White leaves it unchanged; transparent pixels too.
    Multiply = 2,
    /// Like `Alpha`, for colors already multiplied by their alpha: textures
    /// exported premultiplied, or shaders that return such colors. The
    /// tint of the built-in look is premultiplied for you.
    Premultiplied = 3,
}

impl BlendMode {
    /// Every mode, in order.
    pub const ALL: [BlendMode; 4] = [
        BlendMode::Alpha,
        BlendMode::Additive,
        BlendMode::Multiply,
        BlendMode::Premultiplied,
    ];

    /// The mode numbered `n` (as `n as u32` gives), or `None`.
    ///
    /// ```
    /// # use ponko::render::BlendMode;
    /// assert_eq!(BlendMode::from_u32(1), Some(BlendMode::Additive));
    /// assert_eq!(BlendMode::from_u32(9), None);
    /// ```
    #[must_use]
    pub fn from_u32(n: u32) -> Option<Self> {
        Self::ALL.get(n as usize).copied()
    }
}

/// A sprite shader: WGSL with a `fragment` hook that decides each pixel's
/// color. Make one with `Graphics::load_sprite_shader` (hot reloaded) or
/// `Graphics::create_sprite_shader`, and use it through a
/// [`SpriteMaterial`].
///
/// The hook is an ordinary function (not an entry point) with exactly this
/// signature (the parameter name is yours):
///
/// ```wgsl
/// fn fragment(p: SpritePixel) -> vec4<f32>
/// ```
///
/// `p.color` is what the built-in shader would draw (texture × tint); `p.texture`,
/// `p.tint`, `p.uv`, `p.local` (0..1 across the sprite) and `p.world` are
/// there too. It returns a linear color with straight alpha (premultiplied
/// for [`BlendMode::Premultiplied`]). It can read `material.params[0..4]`
/// (four `vec4<f32>`) and call `sprite_sample(uv)`, `sprite_texel()`,
/// `material_sample0(uv)` and `material_sample1(uv)` (the material's extra
/// textures, white if missing). All bindings are the engine's: a shader
/// declares no `@group`/`@binding` and no entry points. Shaders are checked
/// against what every supported GPU can run (WebGL2 included), so errors
/// show up on the developer's machine, with lines in the shader's own code
/// (`Graphics::shader_status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)] // shared with C/C++ (`PonkoSpriteShader`)
pub struct SpriteShader {
    #[doc(hidden)]
    pub id: u32,
}

/// A look for sprites: a [`SpriteShader`] (or the built-in look), its
/// parameters and extra textures. Make one with
/// `Graphics::create_sprite_material`, change it with
/// `Graphics::update_sprite_material`.
///
/// Add it to an entity next to its `Sprite`, or pass
/// it with [`DrawParams::with_material`](crate::texture::DrawParams::with_material).
/// Sprites with the same material, texture and [`BlendMode`] in a row are
/// drawn together; each material is its own batch.
///
/// A material file says the same without
/// code: `Ctx::load_sprite_material`.
/// In a level that is `"SpriteMaterial": { "file": "materials/glow.json" }`;
/// one made in code isn't saved.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # use ponko::render::{SpriteMaterial, SpriteMaterialDesc};
/// # fn setup(ctx: &mut Ctx, crab: Texture) {
/// let outline = ctx.gfx.load_sprite_shader("shaders/outline.wgsl");
/// let material = ctx.gfx.create_sprite_material(
///     SpriteMaterialDesc::new(outline).with_param(0, vec4(1.0, 0.9, 0.2, 1.0)),
/// );
/// ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), ponko::d2::Sprite::new(crab), material));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Component)]
#[repr(C)] // shared with C/C++ (`PonkoSpriteMaterial`)
pub struct SpriteMaterial {
    #[doc(hidden)]
    pub id: u32,
}

/// What a [`SpriteMaterial`] is made of.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::render::SpriteMaterialDesc;
/// let desc = SpriteMaterialDesc::default().with_param(1, vec4(0.5, 0.0, 0.0, 0.0));
/// assert_eq!(desc.shader, None);
/// assert_eq!(desc.params[1].x, 0.5);
/// ```
///
/// New fields may be added in any release: start from
/// [`SpriteMaterialDesc::new`] or `Default` and chain the `with_*` methods.
///
/// # Defaults and cost
///
/// [`Default`] has no shader (the built-in look, texture × tint), four zero
/// params and no extra textures. The description holds handles and 64 bytes
/// of params. A shader runs once for every pixel a sprite with the material
/// covers, and sprites drawn with different materials are different batches:
/// consecutive ones with the same material (and texture and blend mode) are
/// one draw call, each change of material starts another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteMaterialDesc {
    /// The shader. `None` (default): the built-in look, texture × tint.
    pub shader: Option<SpriteShader>,
    /// Four values the shader reads as `material.params[0..4]`. Default zero.
    pub params: [Vec4; 4],
    /// Extra textures the shader reads with `material_sample0` and
    /// `material_sample1` (noise, palettes, masks). `None`: white.
    pub textures: [Option<Texture>; 2],
}

impl Default for SpriteMaterialDesc {
    fn default() -> Self {
        Self {
            shader: None,
            params: [Vec4::ZERO; 4],
            textures: [None; 2],
        }
    }
}

impl SpriteMaterialDesc {
    /// A material drawn with `shader`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::SpriteMaterialDesc;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let wobble = ctx.gfx.create_sprite_shader("wobble", "fn fragment(p: SpritePixel) -> vec4<f32> { return p.color; }");
    ///     let desc = SpriteMaterialDesc::new(wobble);
    ///     assert_eq!(desc.shader, Some(wobble));
    /// });
    /// ```
    #[must_use]
    pub fn new(shader: SpriteShader) -> Self {
        Self {
            shader: Some(shader),
            ..Default::default()
        }
    }

    /// The same with `material.params[index]` set to `value`.
    ///
    /// # Panics
    ///
    /// If `index` is 4 or more.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let desc = ponko::render::SpriteMaterialDesc::default().with_param(0, vec4(1.0, 0.5, 0.0, 1.0));
    /// assert_eq!(desc.params[0], vec4(1.0, 0.5, 0.0, 1.0));
    /// assert_eq!(desc.params[3], Vec4::ZERO);
    /// ```
    #[must_use]
    pub fn with_param(mut self, index: usize, value: Vec4) -> Self {
        assert!(index < 4, "ponko: a sprite material has params 0 to 3, not {index}");
        self.params[index] = value;
        self
    }

    /// The same with extra texture `index` (0 or 1) set to `texture`.
    ///
    /// # Panics
    ///
    /// If `index` is 2 or more.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let noise = ctx.gfx.create_texture(1, 1, &[128; 4]);
    ///     let desc = ponko::render::SpriteMaterialDesc::default().with_texture(1, noise);
    ///     assert_eq!(desc.textures, [None, Some(noise)]);
    /// });
    /// ```
    #[must_use]
    pub fn with_texture(mut self, index: usize, texture: Texture) -> Self {
        assert!(index < 2, "ponko: a sprite material has textures 0 and 1, not {index}");
        self.textures[index] = Some(texture);
        self
    }
}

/// The number the renderer batches a draw's look by: 0 for the built-in
/// look with alpha blending (plain sprites), otherwise the material
/// (`id + 1`, 0 for none) above the blend mode's two bits. Below
/// `batch::MESH` and `batch::CLIPPED`.
#[inline]
#[doc(hidden)]
pub fn style_key(blend: BlendMode, material: Option<SpriteMaterial>) -> u32 {
    let material = material.map_or(0, |m| m.id.wrapping_add(1));
    // Ids that would reach the mesh bit can't happen (a game would have
    // to make a quarter of a billion materials); they draw with the
    // built-in look.
    let material = if material < 1 << 28 { material } else { 0 };
    (material << 2) | blend as u32
}

/// The blend mode and material (`id`, `None` for the built-in look) of a
/// [`style_key`].
#[cfg_attr(not(feature = "window"), allow(dead_code))]
#[inline]
pub(crate) fn split_style(key: u32) -> (BlendMode, Option<u32>) {
    let blend = BlendMode::from_u32(key & 3).unwrap_or_default();
    let material = key >> 2;
    (blend, material.checked_sub(1))
}

/// The game's WGSL between the engine's code: what is compiled.
#[must_use]
#[doc(hidden)]
pub fn compose_sprite_shader(user: &str) -> String {
    let mut out = String::with_capacity(user.len() + 4096);
    out.push_str(include_str!("render/sprite_prelude.wgsl"));
    // The markers are what `render::diagnose` finds the game's code by.
    out.push_str("\n// ---- the game's sprite shader\n");
    out.push_str(user);
    out.push_str("\n// ---- the engine's entry points\n");
    out.push_str(include_str!("render/sprite_entries.wgsl"));
    crate::render::with_image_names(out)
}

/// The variant name in sprite shaders' diagnostics.
#[doc(hidden)]
pub const SPRITE_VARIANT: &str = "sprite";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_keys_round_trip_and_plain_sprites_are_zero() {
        assert_eq!(style_key(BlendMode::Alpha, None), 0);
        for blend in BlendMode::ALL {
            for material in [None, Some(SpriteMaterial { id: 0 }), Some(SpriteMaterial { id: 77 })] {
                let key = style_key(blend, material);
                assert!(key < crate::render::batch::MESH);
                assert_eq!(split_style(key), (blend, material.map(|m| m.id)));
            }
        }
        // The empty handle and ids past the key's room draw the built-in look.
        assert_eq!(style_key(BlendMode::Additive, Some(SpriteMaterial { id: u32::MAX })), 1);
        assert_eq!(style_key(BlendMode::Additive, Some(SpriteMaterial { id: 1 << 30 })), 1);
        assert_eq!(style_key(BlendMode::Additive, Some(SpriteMaterial { id: 1 << 28 })), 1);
    }

    #[test]
    fn the_game_range_of_a_composed_sprite_shader_is_its_code() {
        let user = "fn fragment(p: SpritePixel) -> vec4<f32> { return p.color; }";
        let composed = compose_sprite_shader(user);
        let start = composed.find(user).unwrap();
        assert!(composed[..start].ends_with("// ---- the game's sprite shader\n"));
        assert!(composed[start + user.len()..].starts_with("\n// ---- the engine's entry points\n"));
    }
}
