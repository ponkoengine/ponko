//! Events: messages from one system to others.
//!
//! ```
//! use ponko::prelude::*;
//!
//! struct Died {
//!     at: Vec2,
//! }
//!
//! fn fight(ctx: &mut Ctx) {
//!     ctx.events.send(Died { at: vec2(10.0, 20.0) });
//! }
//!
//! fn explode(ctx: &mut Ctx) {
//!     for died in ctx.events.read::<Died>() {
//!         println!("boom at {}", died.at);
//!     }
//! }
//! ```
//!
//! See [Events](https://ponko.dev/guide/events.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! A system sends with `ctx.events.send(Died { .. })` and others read with
//! `ctx.events.read::<Died>()`. Every system has its own read position, so a
//! system that runs every tick (or every frame) sees each event exactly
//! once: events sent earlier in the same tick right away, later ones on its
//! next run. Old events are dropped automatically.

pub use ponko_world::events::Events;
#[allow(unused_imports)] // some only in debug builds
pub(crate) use ponko_world::events::{BATCH_READER, EventSlot, EventUse, EventsState, Feed, Outbox};
