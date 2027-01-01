//! What 2D and 3D physics share: how a body moves, and collision events.
//! With the `physics` or `physics3d` feature.
//!
//! ```
//! use ponko::prelude::*;
//!
//! #[derive(Component)]
//! struct Coin;
//! #[derive(Component)]
//! struct Player;
//!
//! fn collect(ctx: &mut Ctx) {
//!     for (coin, _player) in ctx.touches::<Coin, Player>() {
//!         ctx.commands.despawn(coin);
//!     }
//! }
//! ```
//!
//! See [3D physics](https://ponko.dev/guide/physics3d.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
#![cfg_attr(feature = "3d", doc = " These types are documented here; `d2`, `d3`")]
#![cfg_attr(not(feature = "3d"), doc = " These types are documented here; `d2`, `d3`")]
//! and the prelude re-export them.

use serde::{Deserialize, Serialize};

use ponko_ecs::Entity;

mod joint;
mod layers;
mod surface;
#[doc(hidden)]
pub use joint::{HARD, MOTOR_DAMPING, distance_limits};
pub use joint::{JointDrive, JointMotion};
pub use layers::{CollisionGroups, CollisionLayer, CollisionLayers, SeenLayers};
#[doc(hidden)]
pub use surface::Kin;
pub use surface::{Excluded, Surface, SurfaceId};

/// Half the straight part of a capsule that is `height` tall from end to end:
/// nothing when it is no taller than its two round ends, which makes a ball.
#[doc(hidden)]
pub fn capsule_half_line(height: f32, radius: f32) -> f32 {
    (height * 0.5 - radius).max(0.0)
}

/// Says once that a character's `max_slope` looks like degrees.
#[doc(hidden)]
pub fn check_max_slope(max_slope: f32) {
    static SAID: std::sync::Once = std::sync::Once::new();
    // A bit over, for a quarter turn that was computed.
    if max_slope > std::f32::consts::FRAC_PI_2 + 1e-3 {
        SAID.call_once(|| {
            ponko_base::say!(
                Warn,
                "warning: Character::max_slope is in radians and is {max_slope}, more than a quarter turn, so \
                 the character climbs every wall: use {max_slope}f32.to_radians()"
            )
        });
    }
}

/// How a body moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BodyKind {
    /// Moved by gravity, forces and collisions.
    #[default]
    Dynamic,
    /// Never moves (walls, ground).
    Fixed,
    /// Moved only by you (platforms, lifts, doors); pushes and carries
    /// dynamic bodies but isn't pushed back.
    ///
    /// Set its transform to where it should be after the next step, or its
    /// velocity. Both move it there, with the speed that takes. Put further
    /// away than 64 pixels in 2D or 2 meters in 3D in one step, or turned by
    /// more than a quarter turn, it jumps there and carries nothing.
    Kinematic,
}

/// Event: two colliders started touching (or overlapping, for sensors).
///
/// Which of the two is `a` means nothing. `Ctx::touched_by` and
/// `Ctx::touches` answer "what did the player touch?" without it; in your
/// own loop over `ctx.events.read::<CollisionStarted>()`, ask
/// [`other`](Self::other).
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

macro_rules! pair_methods {
    ($($event:ident),+) => {$(
        impl $event {
            /// The entity on the other side, or `None` if `entity` isn't one
            /// of the two.
            ///
            /// ```
            /// use ponko::prelude::*;
            /// # #[derive(Component)]
            /// # struct Thing;
            /// let mut world = World::new();
            /// let [player, coin, wall] = std::array::from_fn(|_| world.spawn((Thing,)));
            #[doc = concat!("let hit = ", stringify!($event), " { a: coin, b: player, sensor: true };")]
            /// assert_eq!(hit.other(player), Some(coin));
            /// assert_eq!(hit.other(wall), None);
            /// ```
            #[must_use]
            pub fn other(&self, entity: Entity) -> Option<Entity> {
                if self.a == entity {
                    Some(self.b)
                } else if self.b == entity {
                    Some(self.a)
                } else {
                    None
                }
            }

            /// `true` if `entity` is one of the two.
            #[must_use]
            pub fn involves(&self, entity: Entity) -> bool {
                self.a == entity || self.b == entity
            }
        }
    )+};
}
pair_methods!(CollisionStarted, CollisionStopped);
