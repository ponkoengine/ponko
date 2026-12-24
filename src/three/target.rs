//! What `src/three/target.rs` in `crates/ponko_render` leaves to the engine.

use crate::error::OrPanic as _;
#[allow(unused_imports)]
pub use ponko_render::three::target::*;

use crate::gfx::Graphics;
use crate::texture::Texture;

/// # Making render targets
impl Graphics {
    /// A [`RenderTarget`] of `width` x `height` pixels that a [`TargetCamera`] in
    /// [`RenderPasses::target_cameras`](crate::render::RenderPasses::target_cameras) draws the 3D world into (feature `3d`).
    /// Use it in a material like any texture ([`RenderTarget::texture`]); it holds linear HDR light.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let mirror = ctx.gfx.create_render_target(512, 512);
    /// assert_eq!(mirror.width(), 512);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the size is zero or larger than the GPU takes.
    #[track_caller]
    pub fn create_render_target(&mut self, width: u32, height: u32) -> RenderTarget {
        self.try_create_render_target(width, height).or_panic()
    }

    /// [`create_render_target`](Self::create_render_target) with errors as
    /// values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a zero
    /// size, [`Limit`](crate::error::ErrorKind::Limit) for one larger than the
    /// GPU takes.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_render_target(0, 64).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_render_target(&mut self, width: u32, height: u32) -> Result<RenderTarget, crate::error::Error> {
        self.new_render_target(width, height, false)
    }

    /// A [`RenderTarget`] like [`create_render_target`](Self::create_render_target)'s, with a full
    /// chain of mip levels (down to 1 x 1) that the engine makes again from
    /// the first level each frame something wrote it: a target camera (after
    /// its screen effects), a compute pass, a target effect or a UI panel.
    /// A material sampling it from afar, or at a slant, reads the smaller
    /// levels instead of aliasing: a mirror down a corridor, a monitor across
    /// a room, a reflection on rippled water.
    ///
    /// It costs a third more memory than one without levels, and each frame
    /// it is written, one small pass per level (each a quarter of the one
    /// above). Levels written by a target camera, a compute pass or a
    /// texture the CPU wrote are ready for the main view of the same frame;
    /// after a target effect or a UI panel, for the next frame's.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Mirror", 640, 360).run_headless_with(0, |ctx| {
    ///     let mirror = ctx.gfx.create_mipmapped_render_target(512, 512);
    ///     ctx.scene3d.passes.target_cameras.push(ponko::render::TargetCamera::new(ctx.scene3d.camera, mirror));
    ///     let glass = ctx.gfx.create_material(ponko::render::MaterialDesc::default().with_texture(mirror.texture()));
    ///     assert_eq!(mirror.size(), vec2(512.0, 512.0));
    ///     assert!(ctx.is_live(glass));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If the size is zero or larger than the GPU takes.
    #[track_caller]
    pub fn create_mipmapped_render_target(&mut self, width: u32, height: u32) -> RenderTarget {
        self.try_create_mipmapped_render_target(width, height).or_panic()
    }

    /// [`create_mipmapped_render_target`](Self::create_mipmapped_render_target)
    /// with errors as values.
    ///
    /// # Errors
    ///
    /// As [`try_create_render_target`](Self::try_create_render_target)'s.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_mipmapped_render_target(64, 0).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_mipmapped_render_target(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<RenderTarget, crate::error::Error> {
        self.new_render_target(width, height, true)
    }

    /// A render target the game owns, with mip levels or not.
    fn new_render_target(&mut self, width: u32, height: u32, mips: bool) -> Result<RenderTarget, crate::error::Error> {
        let target = self.make_render_target_with(width, height, mips)?;
        self.textures_live.insert(target.texture.id);
        self.asset_ledger
            .made(crate::inventory::AssetClass::RenderTarget, target.texture.id);
        Ok(target)
    }

    /// [`Graphics::try_create_render_target`](crate::gfx::Graphics::try_create_render_target) for the engine's own targets
    /// (reflection probe faces): not the game's to free or count.
    pub(crate) fn make_render_target(&mut self, width: u32, height: u32) -> Result<RenderTarget, crate::error::Error> {
        self.make_render_target_with(width, height, false)
    }

    /// [`make_render_target`](Self::make_render_target), with mip levels or not.
    fn make_render_target_with(
        &mut self,
        width: u32,
        height: u32,
        mips: bool,
    ) -> Result<RenderTarget, crate::error::Error> {
        if width == 0 || height == 0 {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                format!("render target size must not be zero (got {width} x {height})"),
            ));
        }
        let texture = if self.headless {
            Texture::new(self.headless_textures.make("texture"), width, height)
        } else {
            let renderer = self.renderer();
            let max = renderer.max_texture_size();
            if width > max || height > max {
                return Err(crate::error::Error::new(
                    crate::error::ErrorKind::Limit,
                    format!("{width} x {height} is larger than this GPU's maximum texture size ({max})"),
                ));
            }
            Texture::new(renderer.create_render_target(width, height, mips), width, height)
        };
        self.assets3d.render_targets.push(texture);
        Ok(RenderTarget::from_texture(texture))
    }

    /// Whether `texture` is a render target made by this game and not freed
    /// (a [`RenderTarget`]'s [`texture`](RenderTarget::texture)). Only its id is compared.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let target = ctx.gfx.create_render_target(64, 64);
    ///     assert!(ctx.gfx.is_render_target(target.texture()));
    ///     let image = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     assert!(!ctx.gfx.is_render_target(image));
    /// });
    /// ```
    #[must_use]
    pub fn is_render_target(&self, texture: Texture) -> bool {
        self.assets3d.render_targets.iter().any(|t| t.id == texture.id)
    }

    /// Engine side: replaces every texel of `target` with `texels`, RGBA
    /// half floats (8 bytes a texel), for fields the CPU works out where
    /// the GPU can't (the water kit's ripples and spectrum on WebGL2).
    /// Does nothing headless, for a freed target or a wrong length.
    pub(crate) fn write_render_target(&mut self, target: RenderTarget, texels: &[u8]) {
        let (w, h) = (target.width(), target.height());
        if self.headless
            || texels.len() != w as usize * h as usize * 8
            || !self.textures_live.contains(target.texture.id)
        {
            return;
        }
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.write_render_target(target.texture.id, w, h, texels);
        }
    }
}
