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
pub use crate::three::{
    FarTerrain, Heightfield, LARGE_TERRAIN_MAX_LEVELS, LargeTerrain, LargeTerrainDesc, LargeTerrainStats,
    LargeTerrainTile, TerrainFile, TerrainHeightMapDesc, TerrainMaterialDesc, TerrainRegion, TerrainTile,
    TerrainTileData, TextureArray, TextureKind,
};

/// Moved: `ponko::streaming::CellStreamer`, next to the asset streaming it
/// works with.
///
/// ```compile_fail
/// #![deny(deprecated)]
/// fn streamer(_: &ponko::terrain::CellStreamer) {}
/// ```
///
/// ```
/// #![allow(deprecated)]
/// fn streamer(_: &ponko::terrain::CellStreamer) {}
/// ```
#[deprecated(since = "0.2.0", note = "use `ponko::streaming::CellStreamer`")]
pub type CellStreamer = crate::streaming::CellStreamer;
