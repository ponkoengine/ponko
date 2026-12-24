//! Baking 3D navigation meshes (feature `navmesh`).
//!
//! See [3D navigation](https://ponko.dev/guide/navigation3d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `navigation3d.md`. Game: Shard Grove (crawlers on
//! the navmesh), headless only. Tests: `tests/navmesh3d.rs`, `tests/navmesh3d_large.rs`,
//! `tests/nav_links.rs`, `tests/navmesh3d_rebake.rs`. Platforms: Linux, macOS and Windows, headless
//! (the workspace tests in the list of checks). Graphics: not involved. Missing: Shard Grove's
//! package played on each OS.
//!
#![cfg_attr(feature = "3d", doc = " The mesh, its agents and obstacles are in [`d3`](crate::d3)")]
#![cfg_attr(not(feature = "3d"), doc = " The mesh, its agents and obstacles are in `d3`")]
//! (`d3::NavMesh`, `d3::NavAgent`, `d3::NavObstacle`, `d3::NavLink`); this module holds
//! what baking one takes. Grid navigation in 2D is [`flow`](crate::flow);
//! the agent system is `systems::step_navmesh3d`.

#![deny(missing_docs)]

#[cfg(feature = "navmesh")]
pub use crate::nav3d::{
    NavArea, NavBakeError, NavBakeSettings, NavCrowdStats, NavPathError, NavRules, NavSource, NavZone,
};
