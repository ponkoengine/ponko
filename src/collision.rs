//! What 2D and 3D physics share: how a body moves, and collision events.
//! With the `physics` or `physics3d` feature.
//!
//! See [3D physics](https://ponko.dev/guide/physics3d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `physics3d.md`. Game: Shard Grove (character
//! controller), headless only. Tests: `tests/physics3d*.rs`, `tests/vehicle3d.rs`,
//! `tests/joints3d.rs`, `tests/ragdoll3d.rs`. Platforms: Linux, macOS and Windows, headless (the
//! workspace tests in the list of checks). Graphics: not involved. Missing: Shard Grove's package
//! played on each OS.
//!
#![cfg_attr(
    feature = "3d",
    doc = " These types are documented here; [`d2`](crate::d2), [`d3`](crate::d3)"
)]
#![cfg_attr(
    not(feature = "3d"),
    doc = " These types are documented here; [`d2`](crate::d2), `d3`"
)]
//! and the [prelude](crate::prelude) re-export them.

use serde::{Deserialize, Serialize};

use ponko_ecs::Entity;

/// How a body moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BodyKind {
    /// Moved by gravity, forces and collisions.
    #[default]
    Dynamic,
    /// Never moves (walls, ground).
    Fixed,
    /// Moved only by you (through its transform or velocity); pushes
    /// dynamic bodies but isn't pushed back (platforms, doors).
    Kinematic,
}

/// Event: two colliders started touching (or overlapping, for sensors).
/// Read with `ctx.events.read::<CollisionStarted>()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)] // C reads these in place as PonkoCollision.
pub struct CollisionStarted {
    /// One of the two entities.
    pub a: Entity,
    /// The other one.
    pub b: Entity,
    /// One of them is a sensor.
    pub sensor: bool,
}

/// Event: two colliders stopped touching: they moved apart, their
/// collision groups no longer agree, or one of them was despawned or lost its
/// body or collider. So an entity in it may be gone already: look it up with
/// [`World::get`](ponko_ecs::World::get), which returns `None` then.
///
/// Loading a world or scene replaces every entity and sends none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct CollisionStopped {
    /// One of the two entities.
    pub a: Entity,
    /// The other one.
    pub b: Entity,
    /// One of them is a sensor.
    pub sensor: bool,
}
