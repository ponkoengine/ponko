//! Heightfields, tiled terrain and streaming helpers.
//!
//! See [Terrain and big worlds](https://ponko.dev/guide/terrain.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `terrain.md`. Game: none. Tests:
//! `tests/terrain_files.rs`, `tests/terrains.rs`, `tests/scatter.rs`, `tests/large_terrain.rs`,
//! `tests/origin.rs`, `tests/streaming.rs`, `tests/planet.rs` and the terrain and planet render
//! tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in the list of
//! checks). Graphics: offscreen render tests, required on Windows (DirectX 12 on the WARP software
//! adapter) and run on Linux and macOS only where a GPU is found.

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
