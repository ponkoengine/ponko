//! Heightfields, tiled terrain and streaming helpers.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::terrain::TerrainFile;
//!
//! fn setup(ctx: &mut Ctx) {
//!     // Made and painted in the editor; the ground's corner is where it stands.
//!     TerrainFile::spawn(ctx, "terrain/hill.json", vec3(-64.0, 0.0, -64.0)).expect("the hill");
//! }
//! ```
//!
//! See [Terrain and big worlds](https://ponko.dev/guide/terrain.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

#![deny(missing_docs)]
#[cfg(feature = "physics3d")]
pub use crate::three::LargeTerrainColliders;
pub use crate::three::{
    FarTerrain, Grass, GrassField, GrassPoint, GridRect, Heightfield, LARGE_TERRAIN_MAX_LEVELS, LargeTerrain,
    LargeTerrainDesc, LargeTerrainStats, LargeTerrainTile, Parts, PushesGrass, ScatterFile, ScatterId, ScatterItem,
    ScatterMap, ScatterPiece, ScatterPlaced, ScatterRules, TerrainFile, TerrainHeightMapDesc, TerrainHit, TerrainLayer,
    TerrainMap, TerrainMaterialDesc, TerrainPatch, TerrainRegion, TerrainRule, TerrainSample, TerrainTile,
    TerrainTileData, TextureArray, TextureKind,
};
