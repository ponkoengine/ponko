//! Attachments: entities that follow another entity (health bars, turrets,
//! selection rings, carried things), in 2D ([`Attached`]) and 3D
//! (`Attached3D`, with the `3d` feature): the parent and child links of a
//! scene's hierarchy.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::attach::Attached;
//!
//! fn give_health_bar(ctx: &mut Ctx, crab: Entity, bar: Sprite) {
//!     ctx.world.spawn((d2::Transform::default(), Attached::to(crab).offset(vec2(0.0, -20.0)), bar));
//! }
//! ```
//!
//! See [Attachments](https://ponko.dev/guide/attachments.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

pub use ponko_world::attach::Attached;
#[cfg(feature = "3d")]
pub use ponko_world::attach::Attached3D;
#[cfg(feature = "3d")]
#[allow(unused_imports)]
pub(crate) use ponko_world::attach::{compose3d, place3d, relative3d};

use crate::ctx::Ctx;

/// The system behind [`systems::follow_attachments`](crate::systems::follow_attachments); it keeps
/// this path for its name (`ponko::attach::follow_attachments`). It is the
/// hierarchy's update: see [`crate::hierarchy`].
pub(crate) fn follow_attachments(ctx: &mut Ctx) {
    crate::hierarchy::WorldHierarchy::update_hierarchy(&mut ctx.world);
}
