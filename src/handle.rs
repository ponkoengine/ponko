//! One lifecycle for every GPU, audio and physics resource handle:
//! [`Handle`], `is_live`, `free` and `live_counts`, on the service that
//! holds the handle ([`Graphics`] for everything drawn,
//! [`Audio`](crate::audio::Audio) for sounds, `Physics3D` for collision
//! meshes) and on [`Ctx`] for any kind.
//!
//! See [Handles](https://ponko.dev/guide/handles.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `handles.md`. Game: none. Tests:
//! `tests/handles.rs`, `tests/handle_layout.rs`, `handle_render_test.rs`. Platforms: Linux, macOS
//! and Windows, headless (the workspace tests in the list of checks). Graphics: offscreen render
//! tests, required on Windows (DirectX 12 on the WARP software adapter) and run on Linux and macOS
//! only where a GPU is found. Missing: a reference game that uses it.
//!
//! A handle is a small `Copy` value naming something the engine holds for
//! the game: a texture, a mesh, a sound. Pass it by value. Every kind is
//! its own type, so a mesh can't be passed where a texture is wanted. Only the engine
//! makes handles: there is no way to turn a number into one, so a handle
//! always names something this game made. Each kind answers the same three
//! questions the same way:
//!
//! - Is it still valid? [`Graphics::is_live`](crate::gfx::Graphics::is_live),
//!   [`Audio::is_live`](crate::audio::Audio::is_live), or [`Ctx::is_live`] for any kind.
//! - Release it: [`Graphics::free`](crate::gfx::Graphics::free),
//!   [`Audio::free`](crate::audio::Audio::free), or [`Ctx::free`]. A freed
//!   handle stays dead for the rest of the run, and freeing it again does
//!   nothing.
//! - An empty handle: [`Handle::NONE`], which is never live.
//!
//! No handle is ever given out twice. Kinds that games make and free all
//! the time (textures and render targets, sounds, fonts, meshes, GPU
//! buffers, instance cells and collision meshes) reuse a freed one's table
//! slot, so their tables stay the size of the most held at once however
//! long the game runs, but under a new handle: it counts how often its
//! slot was given out (up to 4095 times; then the slot is retired rather
//! than counting from zero again, which costs one table entry per 4095
//! makes). The other kinds never reuse a slot.
//!
//! Freeing something others still use is defined: they draw with the
//! default. A model whose mesh was freed draws nothing (as with
#![cfg_attr(
    feature = "3d",
    doc = " [`Mesh::NONE`](crate::render::Mesh::NONE)); a material whose texture was freed"
)]
#![cfg_attr(not(feature = "3d"), doc = " `Mesh::NONE`); a material whose texture was freed")]
//! samples white, as if it had none; a mesh part whose material was freed
//! draws with the default material; text in a freed font uses the built-in
//! one. Nothing is reference counted: freeing is explicit, and handles
//! stay `Copy`.
#![deny(missing_docs)]

use std::hash::Hash;

use crate::ctx::Ctx;
use crate::gfx::Graphics;

mod sealed {
    pub trait Sealed {}
}

/// A handle to a resource the engine holds for the game: [`Texture`](crate::texture::Texture),
/// [`Sound`](crate::audio::Sound), [`Font`](crate::text::Font),
#[cfg_attr(
    feature = "3d",
    doc = " [`SpriteShader`](crate::render::SpriteShader), [`SpriteMaterial`](crate::render::SpriteMaterial), and with the `3d` feature [`Mesh`](crate::render::Mesh),"
)]
#[cfg_attr(
    not(feature = "3d"),
    doc = " [`SpriteShader`](crate::render::SpriteShader), [`SpriteMaterial`](crate::render::SpriteMaterial), and with the `3d` feature `Mesh`,"
)]
#[cfg_attr(
    feature = "3d",
    doc = " [`Material`](crate::render::Material), [`Shader`](crate::render::Shader), `RenderTarget`,"
)]
#[cfg_attr(not(feature = "3d"), doc = " `Material`, `Shader`, `RenderTarget`,")]
#[cfg_attr(
    feature = "3d",
    doc = " [`Compute`](crate::render::Compute), [`Effect`](crate::d3::Effect),"
)]
#[cfg_attr(not(feature = "3d"), doc = " `Compute`, `Effect`,")]
#[cfg_attr(
    feature = "3d",
    doc = " [`GpuBuffer`](crate::render::GpuBuffer), [`InstanceBatch`](crate::render::InstanceBatch),"
)]
#[cfg_attr(not(feature = "3d"), doc = " `GpuBuffer`, `InstanceBatch`,")]
#[cfg_attr(
    feature = "3d",
    doc = " [`TextureArray`](crate::terrain::TextureArray) and [`TerrainTile`](crate::terrain::TerrainTile)"
)]
#[cfg_attr(not(feature = "3d"), doc = " `TextureArray` and `TerrainTile`")]
#[cfg_attr(
    feature = "physics3d",
    doc = " (with `physics3d`, [`CollisionMesh`](crate::d3::CollisionMesh) too)."
)]
#[cfg_attr(not(feature = "physics3d"), doc = " (with `physics3d`, `CollisionMesh` too).")]
///
/// Each kind is its own type, so passing one kind where another is wanted
/// doesn't compile: a mesh is not a texture, and a texture is not a render
/// target (a render target is read as a texture through
/// `RenderTarget::texture`). A handle is its id and nothing more (a
/// texture's and a render target's also carry their size), so they cost
/// what a `u32` costs to copy and compare.
///
/// Check one with [`Ctx::is_live`] and release it with [`Ctx::free`].
/// Implemented by the engine's handle types only.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let pixel = ctx.gfx.create_texture(1, 1, &[255; 4]);
///     assert!(ctx.is_live(pixel));
///     ctx.free(pixel);
///     assert!(!ctx.is_live(pixel));
///     assert!(!ctx.is_live(Texture::NONE));
/// });
/// ```
///
/// Handles come only from the engine: a number can't be turned into one,
/// and a handle doesn't hand out its number.
///
/// ```compile_fail,E0599
/// # use ponko::prelude::*;
/// let forged = Texture::from_id(3);
/// ```
///
/// ```compile_fail,E0599
/// # use ponko::prelude::*;
/// fn number(t: Texture) -> u32 {
///     t.id()
/// }
/// ```
///
/// ```compile_fail,E0603
/// // The engine's own raw-id trait is private to it.
/// use ponko::handle::raw::RawHandle;
/// ```
///
/// One kind is not another:
///
/// ```compile_fail,E0308
/// # use ponko::prelude::*;
/// fn show(ctx: &mut Ctx, image: Texture) {
///     ctx.gfx.draw(image, Vec2::ZERO);
/// }
/// fn f(ctx: &mut Ctx) {
///     let beep = ctx.audio.create(8_000, &[0.0; 80]);
///     show(ctx, beep); // a sound is not a texture
/// }
/// ```
pub trait Handle: Copy + Eq + Hash + std::fmt::Debug + sealed::Sealed {
    /// No resource: never live, and freeing it does nothing. Whatever shows
    /// it draws the default (nothing for a mesh, white for a texture, the
    /// built-in font for text).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.free(Texture::NONE); // does nothing
    ///     assert!(!ctx.is_live(Texture::NONE));
    /// });
    /// ```
    const NONE: Self;

    /// Whether `ctx` holds this resource (see [`Ctx::is_live`]).
    #[doc(hidden)]
    fn live_in(self, ctx: &Ctx) -> bool;

    /// Releases this resource in `ctx` (see [`Ctx::free`]).
    #[doc(hidden)]
    fn free_in(self, ctx: &mut Ctx);
}

/// A [`Handle`] the graphics service holds: every kind except
/// [`Sound`](crate::audio::Sound) and the collision meshes of 3D physics. Check one with [`Graphics::is_live`] and release
/// it with [`Graphics::free`]. Implemented by the engine's handle types only.
pub trait GfxHandle: Handle {
    /// Whether `gfx` holds this resource (see [`Graphics::is_live`]).
    #[doc(hidden)]
    fn live_in_gfx(self, gfx: &Graphics) -> bool;

    /// Releases this resource in `gfx` (see [`Graphics::free`]).
    #[doc(hidden)]
    fn free_in_gfx(self, gfx: &mut Graphics);
}

/// How many handles of each kind are live, from [`Ctx::live_counts`]: for
/// tests of streaming code and leak checks. Kinds the build doesn't have
/// (without the `3d` or `physics3d` feature) count 0.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let before = ctx.live_counts();
///     let t = ctx.gfx.create_texture(1, 1, &[255; 4]);
///     assert_eq!(ctx.live_counts().textures, before.textures + 1);
///     ctx.free(t);
///     assert_eq!(ctx.live_counts(), before);
/// });
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LiveCounts {
    /// Textures the game made or loaded, render targets included.
    pub textures: usize,
    /// Of `textures`, the render targets.
    pub render_targets: usize,
    /// Meshes (each detail level of a terrain tile is one).
    pub meshes: usize,
    /// Materials, the default one included once it was made.
    pub materials: usize,
    /// Material shaders (not the built-in one).
    pub shaders: usize,
    /// Compute passes.
    pub computes: usize,
    /// Screen effects.
    pub effects: usize,
    /// GPU buffers.
    pub gpu_buffers: usize,
    /// Instance batches.
    pub instance_batches: usize,
    /// Instance cells (parts of instance batches, see
    /// `InstanceCell`).
    pub instance_cells: usize,
    /// Crowds of skinned characters (`Crowd`).
    pub crowds: usize,
    /// Texture arrays.
    pub texture_arrays: usize,
    /// Sounds, streams included.
    pub sounds: usize,
    /// Fonts the game loaded (not the built-in one).
    pub fonts: usize,
    /// Collision meshes (feature `physics3d`).
    pub collision_meshes: usize,
    /// Sprite shaders.
    pub sprite_shaders: usize,
    /// Full-screen effects for 2D.
    pub effects2d: usize,
    /// Sprite materials.
    pub sprite_materials: usize,
    /// Sky shaders.
    pub sky_shaders: usize,
}

/// # Handles: is it still there, free it
impl Ctx {
    /// Whether `handle` names something this game made and hasn't freed.
    /// False for [`Handle::NONE`] and for handles from another game.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let font = Font::DEFAULT;
    ///     assert!(ctx.is_live(font));
    ///     assert!(!ctx.is_live(Font::NONE));
    /// });
    /// ```
    #[must_use]
    pub fn is_live<H: Handle>(&self, handle: H) -> bool {
        handle.live_in(self)
    }

    /// Releases what `handle` names: its GPU memory (or decoded audio, or
    /// collision shape), and the file cache entry if it was loaded, so
    /// loading the file again loads it afresh. No later handle is ever the
    /// same, so the handle stays dead; freeing it again, or freeing
    /// [`Handle::NONE`], does nothing.
    ///
    /// Whatever still uses it draws with the default: models showing a
    /// freed mesh draw nothing, materials sampling a freed texture see
    /// white, mesh parts with a freed material draw with the default
    /// material, a freed shader's materials draw with the built-in shader,
    /// target cameras, compute passes and screen effects using a freed
    /// target, pass or effect are skipped, sounds stop, text in a freed
    /// font uses the built-in font, and colliders keep a freed collision
    /// mesh until they are removed. Despawn or update them to stop that.
    /// The built-in font is never freed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let beep = ctx.audio.create(8_000, &[0.0; 800]);
    ///     ctx.free(beep);
    ///     assert!(!ctx.is_live(beep));
    ///     let again = ctx.audio.create(8_000, &[0.0; 800]);
    ///     assert_ne!(again, beep); // handles are never given out twice
    ///     assert!(!ctx.is_live(beep));
    /// });
    /// ```
    pub fn free<H: Handle>(&mut self, handle: H) {
        handle.free_in(self);
        #[cfg(feature = "3d")]
        self.unlink_freed_gpu_buffers();
    }

    /// How many handles of each kind are live now (see [`LiveCounts`]).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.live_counts().sounds, 0);
    /// });
    /// ```
    #[must_use]
    pub fn live_counts(&self) -> LiveCounts {
        LiveCounts {
            sounds: self.audio.live_count(),
            #[cfg(feature = "physics3d")]
            collision_meshes: self.physics3d.live_count(),
            ..self.gfx.live_counts()
        }
    }

    /// Returns freed GPU buffer ids to the pool once the compute passes
    /// that wrote to them are gone, so a pass never reaches the next buffer
    /// given the same id. Runs from [`Ctx::free`] and before each frame's
    /// passes are collected.
    #[cfg(feature = "3d")]
    pub(crate) fn unlink_freed_gpu_buffers(&mut self) {
        let unlinking = &mut self.gfx.assets3d.unlinking_gpu_buffers;
        if unlinking.is_empty() {
            return;
        }
        self.scene3d
            .passes
            .compute
            .retain(|p| p.buffer.is_none_or(|b| !unlinking.contains(&b.id)));
        self.scene3d
            .passes
            .scene_compute
            .retain(|p| p.buffer.is_none_or(|b| !unlinking.contains(&b.id)));
        for id in unlinking.drain(..) {
            self.gfx.assets3d.gpu_buffer_ids.release(id);
        }
    }
}

/// # Freeing assets
///
/// For every handle of `Graphics`: is it still there, free it, and how many live.
impl Graphics {
    /// Whether `handle` names something this game made and hasn't freed:
    /// a texture, render target, font, mesh, material, shader,
    /// compute pass, effect, GPU buffer, instance batch, texture array or
    /// terrain tile (live while all its meshes are).
    /// False for [`Handle::NONE`] and for handles from another game.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let t = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     assert!(ctx.gfx.is_live(t) && ctx.gfx.is_live(Font::DEFAULT));
    ///     assert!(!ctx.gfx.is_live(Texture::NONE));
    /// });
    /// ```
    #[must_use]
    pub fn is_live<H: GfxHandle>(&self, handle: H) -> bool {
        handle.live_in_gfx(self)
    }

    /// Releases what `handle` names, as [`Ctx::free`] describes: whatever
    /// still uses it draws with the default. Freeing it again, or freeing
    /// [`Handle::NONE`], does nothing. Textures, fonts, meshes and GPU
    /// buffers give their table slots to the next ones made under new
    /// handles, so the freed handle stays dead and freeing it again leaves
    /// the new resource alone; a freed buffer's
    /// `compute passes` (and
    /// `scene compute passes`) are removed
    /// before its slot is reused.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let t = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     ctx.gfx.free(t);
    ///     assert!(!ctx.gfx.is_live(t));
    /// });
    /// ```
    pub fn free<H: GfxHandle>(&mut self, handle: H) {
        handle.free_in_gfx(self);
    }

    /// How many graphics handles of each kind are live now (see
    /// [`LiveCounts`]; `sounds` reads 0 here, [`Ctx::live_counts`] fills it).
    #[must_use]
    pub fn live_counts(&self) -> LiveCounts {
        #[cfg_attr(not(feature = "3d"), allow(unused_mut))]
        let mut counts = LiveCounts {
            textures: self.textures_live.len(),
            fonts: self.text.loaded_fonts(),
            sprite_shaders: self.sprites.shaders_live.len(),
            effects2d: self.effects2d.live.len(),
            sprite_materials: self.sprites.materials_live.len(),
            ..LiveCounts::default()
        };
        #[cfg(feature = "3d")]
        self.count_live_3d(&mut counts);
        counts
    }
}

impl crate::audio::Audio {
    /// Whether `sound` names a sound this game made or loaded and hasn't
    /// freed. False for [`Handle::NONE`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let beep = ctx.audio.create(8_000, &[0.0; 80]);
    ///     assert!(ctx.audio.is_live(beep));
    ///     ctx.audio.free(beep);
    ///     assert!(!ctx.audio.is_live(beep));
    /// });
    /// ```
    #[must_use]
    pub fn is_live(&self, sound: crate::audio::Sound) -> bool {
        self.sounds_live.contains(sound.id)
    }

    /// Releases `sound`'s decoded audio and stops its voices; playing it
    /// again does nothing. No later sound is ever the same handle. Freeing
    /// it again does nothing.
    pub fn free(&mut self, sound: crate::audio::Sound) {
        self.free_id(sound.id);
    }

    /// How many sounds are live.
    pub(crate) fn live_count(&self) -> usize {
        self.sounds_live.len()
    }
}

/// `Handle` for a handle type whose only field is `id: u32`.
macro_rules! id_handle {
    ($ty:ty, $live:expr, $free:expr) => {
        impl sealed::Sealed for $ty {}
        impl raw::RawHandle for $ty {
            fn raw_id(self) -> u32 {
                self.id
            }
            fn from_raw_id(id: u32) -> Self {
                Self { id }
            }
        }
        impl Handle for $ty {
            const NONE: Self = Self { id: u32::MAX };
            fn live_in(self, ctx: &Ctx) -> bool {
                ctx.gfx.is_live(self)
            }
            fn free_in(self, ctx: &mut Ctx) {
                ctx.gfx.free(self)
            }
        }
        impl GfxHandle for $ty {
            fn live_in_gfx(self, gfx: &Graphics) -> bool {
                #[allow(clippy::redundant_closure_call)]
                ($live)(gfx, self)
            }
            fn free_in_gfx(self, gfx: &mut Graphics) {
                #[allow(clippy::redundant_closure_call)]
                ($free)(gfx, self)
            }
        }
    };
}

impl sealed::Sealed for crate::texture::Texture {}
impl raw::RawHandle for crate::texture::Texture {
    fn raw_id(self) -> u32 {
        self.id
    }
    fn from_raw_id(id: u32) -> Self {
        crate::texture::Texture::new(id, 0, 0)
    }
}
impl Handle for crate::texture::Texture {
    const NONE: Self = crate::texture::Texture::new(u32::MAX, 0, 0);
    fn live_in(self, ctx: &Ctx) -> bool {
        ctx.gfx.is_live(self)
    }
    fn free_in(self, ctx: &mut Ctx) {
        ctx.gfx.free(self);
    }
}
impl GfxHandle for crate::texture::Texture {
    fn live_in_gfx(self, gfx: &Graphics) -> bool {
        gfx.textures_live.contains(self.id)
    }
    fn free_in_gfx(self, gfx: &mut Graphics) {
        gfx.free_texture_id(self.id);
    }
}

impl sealed::Sealed for crate::audio::Sound {}
impl raw::RawHandle for crate::audio::Sound {
    fn raw_id(self) -> u32 {
        self.id
    }
    fn from_raw_id(id: u32) -> Self {
        crate::audio::Sound::new(id, 0.0)
    }
}
impl Handle for crate::audio::Sound {
    const NONE: Self = crate::audio::Sound::new(u32::MAX, 0.0);
    fn live_in(self, ctx: &Ctx) -> bool {
        ctx.audio.is_live(self)
    }
    fn free_in(self, ctx: &mut Ctx) {
        ctx.audio.free(self);
    }
}

impl sealed::Sealed for crate::text::Font {}
impl raw::RawHandle for crate::text::Font {
    fn raw_id(self) -> u32 {
        self.0
    }
    fn from_raw_id(id: u32) -> Self {
        crate::text::Font(id)
    }
}
impl Handle for crate::text::Font {
    const NONE: Self = crate::text::Font(u32::MAX);
    fn live_in(self, ctx: &Ctx) -> bool {
        ctx.gfx.is_live(self)
    }
    fn free_in(self, ctx: &mut Ctx) {
        ctx.gfx.free(self);
    }
}
impl GfxHandle for crate::text::Font {
    fn live_in_gfx(self, gfx: &Graphics) -> bool {
        gfx.text.has_font(self)
    }
    fn free_in_gfx(self, gfx: &mut Graphics) {
        gfx.free_font_id(self.0);
    }
}

id_handle!(
    crate::sprite_material::SpriteShader,
    |g: &Graphics, h: crate::sprite_material::SpriteShader| g.sprites.shaders_live.contains(h.id),
    |g: &mut Graphics, h: crate::sprite_material::SpriteShader| g.free_sprite_shader_id(h.id)
);
id_handle!(
    crate::post2d::Effect2D,
    |g: &Graphics, h: crate::post2d::Effect2D| g.effects2d.live.contains(h.id),
    |g: &mut Graphics, h: crate::post2d::Effect2D| g.free_effect2d_id(h.id)
);
id_handle!(
    crate::sprite_material::SpriteMaterial,
    |g: &Graphics, h: crate::sprite_material::SpriteMaterial| g.sprites.materials_live.contains(h.id),
    |g: &mut Graphics, h: crate::sprite_material::SpriteMaterial| g.free_sprite_material_id(h.id)
);

#[cfg(feature = "3d")]
mod three {
    use super::*;
    use crate::d3::Effect;
    use crate::render::Compute;
    use crate::render::Crowd;
    use crate::render::GpuBuffer;
    use crate::render::InstanceBatch;
    use crate::render::InstanceCell;
    use crate::render::Material;
    use crate::render::Mesh;
    use crate::render::RenderTarget;
    use crate::render::Shader;
    use crate::terrain::{TerrainTile, TextureArray};

    // A render target is a texture the game can only draw into through
    // passes: live while its texture is a live render target, freed as its
    // texture is.
    impl sealed::Sealed for RenderTarget {}
    impl raw::RawHandle for RenderTarget {
        fn raw_id(self) -> u32 {
            self.texture.id
        }
        fn from_raw_id(id: u32) -> Self {
            RenderTarget::from_texture(crate::texture::Texture::new(id, 0, 0))
        }
    }
    impl Handle for RenderTarget {
        const NONE: Self = RenderTarget::from_texture(<crate::texture::Texture as Handle>::NONE);
        fn live_in(self, ctx: &Ctx) -> bool {
            ctx.gfx.is_live(self)
        }
        fn free_in(self, ctx: &mut Ctx) {
            ctx.gfx.free(self);
        }
    }
    impl GfxHandle for RenderTarget {
        fn live_in_gfx(self, gfx: &Graphics) -> bool {
            gfx.textures_live.contains(self.texture.id) && gfx.is_render_target(self.texture)
        }
        fn free_in_gfx(self, gfx: &mut Graphics) {
            if gfx.is_render_target(self.texture) {
                gfx.free_texture_id(self.texture.id);
            }
        }
    }

    id_handle!(
        Mesh,
        |g: &Graphics, h: Mesh| g.assets3d.live_bounds(h.id).is_some(),
        |g: &mut Graphics, h: Mesh| g.free_mesh_id(h.id)
    );
    id_handle!(
        Material,
        |g: &Graphics, h: Material| g.assets3d.materials_live.contains(h.id),
        |g: &mut Graphics, h: Material| g.free_material_id(h.id)
    );
    id_handle!(
        Shader,
        |g: &Graphics, h: Shader| g.assets3d.shaders_live.contains(h.id),
        |g: &mut Graphics, h: Shader| g.free_shader_id(h.id)
    );
    id_handle!(
        crate::render::SkyShader,
        |g: &Graphics, h: crate::render::SkyShader| g.assets3d.sky_shaders_live.contains(h.id),
        |g: &mut Graphics, h: crate::render::SkyShader| g.free_sky_shader_id(h.id)
    );
    id_handle!(
        Compute,
        |g: &Graphics, h: Compute| g.assets3d.computes_live.contains(h.id),
        |g: &mut Graphics, h: Compute| g.free_compute_id(h.id)
    );
    id_handle!(
        Effect,
        |g: &Graphics, h: Effect| g.assets3d.effects_live.contains(h.id),
        |g: &mut Graphics, h: Effect| g.free_effect_id(h.id)
    );
    // The buffer's id waits in `unlinking_gpu_buffers` until the compute
    // passes writing to it are removed (`Ctx::unlink_freed_gpu_buffers`).
    id_handle!(
        GpuBuffer,
        |g: &Graphics, h: GpuBuffer| g.gpu_buffer_len(h).is_some(),
        |g: &mut Graphics, h: GpuBuffer| g.free_gpu_buffer(h)
    );
    id_handle!(
        InstanceBatch,
        |g: &Graphics, h: InstanceBatch| g.instance_batch_len(h).is_some(),
        |g: &mut Graphics, h: InstanceBatch| g.free_instance_batch_id(h.id)
    );
    id_handle!(
        Crowd,
        |g: &Graphics, h: Crowd| g.crowd_len(h).is_some(),
        |g: &mut Graphics, h: Crowd| g.free_crowd_id(h.id)
    );
    // A cell's slot goes to the next cell, under a new handle.
    id_handle!(
        InstanceCell,
        |g: &Graphics, h: InstanceCell| g.instance_cell_len(h).is_some(),
        |g: &mut Graphics, h: InstanceCell| g.free_instance_cell(h)
    );

    impl sealed::Sealed for TextureArray {}
    impl raw::RawHandle for TextureArray {
        fn raw_id(self) -> u32 {
            self.id
        }
        fn from_raw_id(id: u32) -> Self {
            TextureArray {
                id,
                width: 0,
                height: 0,
                layers: 0,
            }
        }
    }
    impl Handle for TextureArray {
        const NONE: Self = TextureArray {
            id: u32::MAX,
            width: 0,
            height: 0,
            layers: 0,
        };
        fn live_in(self, ctx: &Ctx) -> bool {
            ctx.gfx.is_live(self)
        }
        fn free_in(self, ctx: &mut Ctx) {
            ctx.gfx.free(self);
        }
    }
    impl GfxHandle for TextureArray {
        fn live_in_gfx(self, gfx: &Graphics) -> bool {
            gfx.assets3d.arrays_live.contains(self.id)
        }
        fn free_in_gfx(self, gfx: &mut Graphics) {
            gfx.free_texture_array_id(self.id);
        }
    }

    // A tile is live while all its detail levels are; freeing it frees them all.
    impl sealed::Sealed for TerrainTile {}
    impl Handle for TerrainTile {
        const NONE: Self = TerrainTile {
            lods: [Mesh::NONE; TerrainTile::LODS],
            lod_distance: 0.0,
        };
        fn live_in(self, ctx: &Ctx) -> bool {
            ctx.gfx.is_live(self)
        }
        fn free_in(self, ctx: &mut Ctx) {
            ctx.gfx.free(self);
        }
    }
    impl GfxHandle for TerrainTile {
        fn live_in_gfx(self, gfx: &Graphics) -> bool {
            self.lods.iter().all(|&mesh| gfx.is_live(mesh))
        }
        fn free_in_gfx(self, gfx: &mut Graphics) {
            for mesh in self.lods {
                gfx.free(mesh);
            }
        }
    }
}

#[cfg(feature = "physics3d")]
mod collision {
    use super::*;
    use crate::physics3d_impl::CollisionMesh;

    impl sealed::Sealed for CollisionMesh {}
    impl raw::RawHandle for CollisionMesh {
        fn raw_id(self) -> u32 {
            self.id
        }
        fn from_raw_id(id: u32) -> Self {
            Self { id }
        }
    }
    impl Handle for CollisionMesh {
        const NONE: Self = Self { id: u32::MAX };
        fn live_in(self, ctx: &Ctx) -> bool {
            ctx.physics3d.is_live(self)
        }
        fn free_in(self, ctx: &mut Ctx) {
            ctx.physics3d.free(self);
        }
    }
}

/// The raw-id trait behind [`crate::__ffi`]. The trait is `pub` only so
/// `__ffi`'s functions can take it as a bound; this module is private to
/// the crate, so no path outside it (and so no compiler hint) names it.
pub(crate) mod raw {
    /// The id inside a handle of one id, and a handle from an id.
    // Not `id`/`from_id`: a compiler hint for `handle.id()` mustn't point here.
    pub trait RawHandle: super::Handle {
        /// The handle's id.
        fn raw_id(self) -> u32;
        /// A handle from an id from [`raw_id`](Self::raw_id).
        fn from_raw_id(id: u32) -> Self;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko_base::slots::INDEX_MASK;

    /// Made, freed and made again 200 000 times: textures (headless) and
    /// sounds take one slot per 4095 makes (each slot is given out 4095
    /// times, then retired), in the id tables, the live-handle tables and
    /// the audio backend's sound table, and never give an id out twice.
    #[test]
    fn two_hundred_thousand_texture_and_sound_cycles_reuse_their_slots() {
        const CYCLES: usize = 200_000;
        let most = CYCLES / 4095 + 2;
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let mut ids = std::collections::HashSet::new();
            let mut last = None;
            for _ in 0..CYCLES {
                let texture = ctx.gfx.create_texture(1, 1, &[255; 4]);
                let sound = ctx.audio.create(8_000, &[0.0; 8]);
                assert!(ids.insert((texture.id, sound.id)), "an id given out twice");
                if let Some((texture, sound)) = last {
                    assert!(
                        !ctx.is_live(texture) && !ctx.is_live(sound),
                        "a freed handle stays dead"
                    );
                }
                ctx.free(texture);
                ctx.free(sound);
                last = Some((texture, sound));
            }
            let slots = [
                ctx.gfx.headless_textures.slots(),
                ctx.gfx.textures_live.slots(),
                ctx.audio.sounds_live.slots(),
                ctx.audio.backend.slots(),
            ];
            assert!(slots.iter().all(|&n| n <= most), "slots (at most {most}): {slots:?}");
            assert_eq!(ctx.live_counts(), LiveCounts::default());
        });
    }

    /// A handle kept past `free` never reaches what its slot holds next:
    /// it isn't live, freeing it again leaves the new one alone, and
    /// updating it changes nothing.
    #[test]
    fn a_freed_handle_stays_dead_after_its_slot_is_reused() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let old = ctx.gfx.create_texture(1, 1, &[255; 4]);
            ctx.free(old);
            let new = ctx.gfx.create_texture(1, 1, &[255; 4]);
            assert_eq!(new.id & INDEX_MASK, old.id & INDEX_MASK, "the same slot");
            assert_ne!(new, old);
            ctx.free(old);
            ctx.gfx.update_texture(old, &[0; 4]);
            assert!(ctx.is_live(new) && !ctx.is_live(old));
            assert_eq!(ctx.live_counts().textures, 1);

            let old = ctx.audio.create(8_000, &[0.0; 8]);
            ctx.free(old);
            let new = ctx.audio.create(8_000, &[0.0; 8]);
            assert_eq!(new.id & INDEX_MASK, old.id & INDEX_MASK, "the same slot");
            ctx.free(old);
            assert!(ctx.is_live(new) && !ctx.is_live(old));
            assert_eq!(ctx.live_counts().sounds, 1);
        });
    }
}
