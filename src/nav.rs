//! Baking 3D navigation meshes (feature `navmesh`).
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::nav::NavBakeSettings;
//!
//! fn enter(ctx: &mut Ctx, level: &str) -> Result<(), Error> {
//!     ctx.load_scene(level)?;
//!     let settings = NavBakeSettings::default().with_agent_radius(0.5);
//!     let mesh = d3::NavMesh::bake_level(ctx, settings).expect("a level with a floor");
//!     ctx.world.insert_resource(mesh);
//!     Ok(())
//! }
//! ```
//!
//! See [3D navigation](https://ponko.dev/guide/navigation3d.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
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
