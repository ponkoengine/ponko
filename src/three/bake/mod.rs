//! What `src/three/bake/mod.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::bake::*;
mod level;
mod sources;

use crate::error::OrPanic as _;
pub use albedo::BakeTexture;
#[cfg(all(feature = "window", not(target_arch = "wasm32"), test))]
pub(crate) use gpu::bake_on as bake_lighting_on;
pub(crate) use level::put_level_lightmaps;
pub(crate) use sources::BakeSources;
#[cfg(test)]
pub use sources::Unbaked;

#[cfg(test)]
use glam::{Mat4, Vec2, Vec3};

#[cfg(test)]
use crate::color::Color;
use crate::error::{Error, ErrorKind};
#[cfg(test)]
use crate::three::{Lighting, MaterialDesc, MeshData, PointLight3D, Sky};

/// # Baked lighting
impl crate::gfx::Graphics {
    /// Draws with `baked` lighting from now on (`None`: without any).
    /// Models with a [`Lightmapped`] component take their indirect light
    /// from their lightmap; every other model inside the probe volume takes
    /// it from the probes (where real-time global illumination doesn't
    /// already light it). Each model's material must leave its third
    /// custom texture array empty: that slot (`custom_array2`) carries the
    /// baked lighting, so a material that uses it (terrain) isn't lit by it.
    /// The lightmap pages go in the second slot (`custom_array1`): a
    /// material that sets its own array there takes the probes' light
    /// instead of its lightmap.
    /// Setting new baked lighting replaces the old.
    ///
    /// The probe volume starts where it was baked, in today's coordinates,
    /// and follows the world origin from then on: after
    /// [`origin::shift`](crate::origin::shift) there is nothing to set again.
    /// Set a bake before the first shift, or bake it in the coordinates of
    /// the moment you set it.
    ///
    /// GPU memory: [`BakedLighting::gpu_bytes`]. Works on every GPU tier,
    /// WebGL2 too. Headless, nothing is drawn.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let scene = ponko::render::LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
    ///     let settings = ponko::render::LightBakeSettings::default().with_page_size(64);
    ///     let baked = ponko::render::bake_lighting(&scene, &settings).unwrap();
    ///     ctx.gfx.set_baked_lighting(Some(&baked)).unwrap();
    ///     ctx.gfx.set_baked_lighting(None).unwrap();
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Limit`] when its pages are larger than this GPU's
    /// textures or its tables don't fit its first layer (the message says
    /// which setting to change).
    pub fn set_baked_lighting(&mut self, baked: Option<&BakedLighting>) -> Result<(), Error> {
        let layers = match baked {
            Some(b) => Some(std::sync::Arc::new(b.gpu_layers()?)),
            None => None,
        };
        if let (Some(layers), Some(renderer)) = (&layers, self.renderer.as_ref())
            && !self.headless
        {
            let (max, max_layers) = renderer.max_texture_array_size();
            let pages = layers.layers().1;
            if layers.page_size.max(layers.header_side) > max || pages > max_layers {
                return Err(Error::new(
                    ErrorKind::Limit,
                    format!(
                        "set_baked_lighting: {pages} layers of {} x {} are more than this GPU takes ({max} x {max}, {max_layers} layers); \
                         bake with a smaller page_size",
                        layers.page_size, layers.page_size
                    ),
                ));
            }
        }
        self.assets3d.baked_upload = Some(layers);
        self.upload_baked_lighting();
        Ok(())
    }

    /// Hands baked lighting set with [`set_baked_lighting`](Self::set_baked_lighting)
    /// to the renderer, once there is one.
    pub(crate) fn upload_baked_lighting(&mut self) {
        if self.headless || self.renderer.is_none() {
            return;
        }
        if let (Some(upload), Some(renderer)) = (self.assets3d.baked_upload.take(), self.renderer.as_mut()) {
            renderer.set_baked_lighting(upload.as_deref());
        }
    }

    /// Reads baked lighting saved with [`BakedLighting::to_bytes`] from the
    /// [asset sources](crate::assets::Assets::add_source) or `assets/`, for
    /// [`set_baked_lighting`](Self::set_baked_lighting).
    ///
    /// # Panics
    ///
    /// If the file is missing, can't be read or isn't baked lighting (the
    /// message names it); [`try_load_baked_lighting`](Self::try_load_baked_lighting)
    /// returns the error instead.
    #[must_use]
    #[track_caller]
    pub fn load_baked_lighting(&self, path: &str) -> BakedLighting {
        self.try_load_baked_lighting(path).or_panic()
    }

    /// [`load_baked_lighting`](Self::load_baked_lighting) with errors as
    /// values.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_baked_lighting("no/such.lighting").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`] or [`Io`](ErrorKind::Io) when the file can't
    /// be read, [`Decode`](ErrorKind::Decode) when it isn't baked lighting,
    /// each with the path.
    pub fn try_load_baked_lighting(&self, path: &str) -> Result<BakedLighting, Error> {
        let _loading = crate::slow_frames::loading("load_baked_lighting", path);
        let bytes = self
            .asset_sources
            .find(path)?
            .into_bytes()
            .map_err(|e| e.with_path(path))?;
        BakedLighting::from_bytes(&bytes).map_err(|e| e.with_path(path))
    }
}

#[cfg(test)]
mod tests;
