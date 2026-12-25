//! Random numbers that keep simulations reproducible, even on all cores.
//!
//! ```
//! use ponko::prelude::*;
//!
//! #[derive(Component)]
//! struct Heading(f32);
//!
//! fn wander(ctx: &mut Ctx) {
//!     let random = ctx.random();
//!     // Each entity has its own numbers, so the threads don't matter.
//!     ctx.world.query::<(Entity, &mut Heading)>().par_for_each(|(e, h)| {
//!         h.0 += random.of(e).range(-0.2, 0.2);
//!     });
//! }
//! ```
//!
//! See [Randomness and determinism](https://ponko.dev/guide/determinism.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

pub use ponko_base::random::*;
