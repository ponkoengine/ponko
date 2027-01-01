//! [`SpatialGrid`]: fast "who is near this point?" queries for huge numbers of entities.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn flee(ctx: &mut Ctx) {
//!     let bomb = vec2(100.0, 100.0);
//!     ctx.spatial.for_each_in_radius(bomb, 24.0, |near| {
//!         println!("{:?} is too close", near.entity);
//!     });
//! }
//!
//! let game = Game::new("Crabs", 1280, 720).spatial_grid(24.0).sim_system(flee);
//! ```
//!
//! See [Spatial](https://ponko.dev/guide/spatial.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

pub use ponko_world::spatial::{GridEntry, RawGridView, SpatialGrid, spatial_key};

use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use ponko_world::spatial::SPATIAL_SORT_EVERY;

/// The system behind [`systems::rebuild_spatial_grid`](crate::systems::rebuild_spatial_grid); it keeps
/// this path for its name (`ponko::spatial::rebuild_spatial_grid`).
pub(crate) fn rebuild_spatial_grid(ctx: &mut Ctx) {
    if ctx.time.sim_tick().is_multiple_of(SPATIAL_SORT_EVERY) {
        let cell = ctx.spatial.cell_size();
        ctx.world.sort_by::<Transform2D>(|t| spatial_key(t.position, cell));
    }
    ctx.spatial.rebuild(&mut ctx.world);
}
