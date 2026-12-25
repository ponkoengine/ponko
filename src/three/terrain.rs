//! What `src/three/terrain.rs` in `crates/ponko_render` leaves to the engine.

use glam::Vec4;
#[allow(unused_imports)]
pub use ponko_render::three::terrain::*;

use super::{Material, MaterialDesc};
use crate::gfx::Graphics;

/// # Terrain
impl Graphics {
    /// Makes a material for terrain from ground layers and a weight map
    /// (see [`TerrainMaterialDesc`]). It's an ordinary [`Material`]: give
    /// it to [`Graphics::create_terrain_tile`](crate::gfx::Graphics::create_terrain_tile), or to any mesh.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, desc: ponko::terrain::TerrainMaterialDesc, heights: &[f32]) {
    /// let ground = ctx.gfx.create_terrain_material(&desc);
    /// let tile = ctx.gfx.create_terrain_tile(heights, 256.0, ground);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If there are more than [`TerrainTile::LAYERS`](crate::terrain::TerrainTile::LAYERS) layers, too few weight
    /// images or normal maps, a size isn't above 0, or an array comes from
    /// another game.
    pub fn create_terrain_material(&mut self, desc: &TerrainMaterialDesc) -> Material {
        self.try_create_terrain_material(desc)
            .unwrap_or_else(|e| panic!("{}", e.context("create_terrain_material")))
    }

    /// [`create_terrain_material`](Self::create_terrain_material) with errors
    /// as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a
    /// description that doesn't fit together (too many layers, too few weight
    /// images or normal maps, a size not above 0),
    /// [`BadHandle`](crate::error::ErrorKind::BadHandle) for an array this game
    /// didn't make.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{TerrainMaterialDesc, TextureKind};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let pixel: &[u8] = &[255; 4];
    ///     // Five layers need two weight images (four layers each), but there is one.
    ///     let layers = ctx.gfx.create_texture_array(1, 1, &[pixel; 5], TextureKind::Color);
    ///     let weights = ctx.gfx.create_texture_array(1, 1, &[pixel], TextureKind::Data);
    ///     let desc = TerrainMaterialDesc::new(layers, weights, Vec2::ZERO, vec2(64.0, 64.0));
    ///     let err = ctx.gfx.try_create_terrain_material(&desc).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_terrain_material(&mut self, desc: &TerrainMaterialDesc) -> Result<Material, crate::error::Error> {
        let material = self.terrain_material_desc(desc)?;
        Ok(self.create_material(material))
    }

    /// The material `desc` describes, checked, with the terrain shader made
    /// (once): what [`try_create_terrain_material`](Self::try_create_terrain_material)
    /// creates, and what a terrain tile's material is updated to when the
    /// tile moves.
    pub(crate) fn terrain_material_desc(
        &mut self,
        desc: &TerrainMaterialDesc,
    ) -> Result<MaterialDesc, crate::error::Error> {
        desc.check()
            .map_err(|e| crate::error::Error::new(crate::error::ErrorKind::Invalid, e))?;
        let arrays = [Some(desc.layers), desc.normals, Some(desc.weights)];
        if arrays.into_iter().flatten().any(|a| !self.has_texture_array(a)) {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::BadHandle,
                "that texture array wasn't made by this game; create or load it in this game",
            ));
        }
        let shader = match self.files3d.terrain_shader {
            Some(shader) => shader,
            None => {
                let shader = self.try_create_shader(
                    "terrain.wgsl (built in)",
                    include_str!("../../crates/ponko_render/src/three/terrain.wgsl"),
                )?;
                self.files3d.terrain_shader = Some(shader);
                shader
            }
        };
        let inverse = desc.layer_size.map(|s| if s > 0.0 { 1.0 / s } else { 0.0 });
        let custom = [
            Vec4::new(
                desc.layers.layers() as f32,
                desc.normal_strength,
                if desc.normals.is_some() { 1.0 } else { 0.0 },
                desc.varied
                    .iter()
                    .rev()
                    .fold(0.0, |bits, &on| bits * 2.0 + f32::from(on)),
            ),
            Vec4::from_slice(&inverse[..4]),
            Vec4::from_slice(&inverse[4..]),
            Vec4::new(
                desc.weights_corner.x,
                desc.weights_corner.y,
                1.0 / desc.weights_size.x,
                1.0 / desc.weights_size.y,
            ),
        ];
        Ok(literal!(MaterialDesc {
            roughness: desc.roughness,
            weathering: desc.weathering,
            shader: Some(shader),
            custom,
            custom_arrays: arrays,
            ..Default::default()
        }))
    }

    /// Makes a [`TerrainTile`] `size` wide from a square grid of heights
    /// (see [`MeshData::heightfield`](crate::render::MeshData::heightfield): row after row along +Z, NaN for a
    /// hole), drawn with `material`. Neighbouring tiles share their edge
    /// heights, so a tile of n × n heights starts where the last one ended,
    /// `size` further on.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, heights: &[f32], ground: ponko::render::Material) {
    /// let tile = ctx.gfx.create_terrain_tile(heights, 256.0, ground);
    /// ctx.world.spawn((ponko::d3::Transform::at(vec3(256.0, 0.0, 0.0)), tile));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If `heights` isn't a square grid of at least 2 × 2, `size` isn't
    /// above 0, or the material comes from another game.
    pub fn create_terrain_tile(&mut self, heights: &[f32], size: f32, material: Material) -> TerrainTile {
        self.upload_terrain_tile(&TerrainTileData::new(heights, size), material)
    }

    /// Puts a tile's meshes, made by [`TerrainTileData::new`] (on any
    /// thread), on the GPU: the fast half of [`Graphics::create_terrain_tile`](crate::gfx::Graphics::create_terrain_tile),
    /// for tiles streamed in while the game runs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let ground = ctx.gfx.default_material();
    ///     let job = ponko::streaming::Job::spawn(|| ponko::terrain::TerrainTileData::new(&[0.0; 33 * 33], 64.0));
    ///     let tile = ctx.gfx.upload_terrain_tile(&job.wait(), ground);
    ///     assert_eq!(tile.lod_distance(), 64.0);
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If the material comes from another game.
    pub fn upload_terrain_tile(&mut self, data: &TerrainTileData, material: Material) -> TerrainTile {
        let lods = std::array::from_fn(|i| self.create_mesh(&data.lods[i], material));
        TerrainTile {
            lods,
            lod_distance: data.size(),
        }
    }
}
