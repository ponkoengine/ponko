//! Heightfields, tiled terrain and streaming helpers.
//!
//! See [3D worlds](https://ponko.dev/guide/3d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `3d.md`. Game: Shard Grove, played headless by
//! `tests/shard_grove.rs`; its package is played headless in the list of checks. Tests:
//! `tests/three.rs`, `tests/lights.rs`, `tests/morph3d.rs` and the 3D render tests. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics:
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: Shard Grove's frame-time baseline for the
//! `baseline` and `webgl2` tiers (`desktop` is recorded on Windows and macOS), and its web build
//! and window played by a person on a real GPU of each OS (#454).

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
