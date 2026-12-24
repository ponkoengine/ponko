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

use std::any::TypeId;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use ponko_ecs::{Component, DespawnWatch, Entity, World};

use crate::ctx::Ctx;

mod joint;
mod layers;
mod surface;
mod why;
pub(crate) use joint::{HARD, MOTOR_DAMPING, distance_limits};
pub use joint::{JointDrive, JointMotion};
pub use layers::{CollisionGroups, CollisionLayer, CollisionLayers, SeenLayers};
pub(crate) use surface::Kin;
pub use surface::{Excluded, Surface, SurfaceAt, SurfaceId};
pub(crate) use why::{Pair, Side};

/// Half the straight part of a capsule that is `height` tall from end to end:
/// nothing when it is no taller than its two round ends, which makes a ball.
pub(crate) fn capsule_half_line(height: f32, radius: f32) -> f32 {
    (height * 0.5 - radius).max(0.0)
}

/// Says once that a character's `max_slope` looks like degrees.
pub(crate) fn check_max_slope(max_slope: f32) {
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
/// Which of the two is `a` means nothing. [`Ctx::touched_by`] and
/// [`Ctx::touches`] answer "what did the player touch?" without it; in your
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

/// Lists for [`Touches`], used again so that asking allocates nothing once
/// they have grown.
pub(crate) type SpareTouches = Arc<Mutex<Vec<Vec<(Entity, Entity)>>>>;

/// # What touches what
impl Ctx {
    /// The entities with a `T` that `entity` began to touch, in 2D or 3D,
    /// sensors and solid colliders alike.
    ///
    /// ```
    /// # #[cfg(feature = "physics")] {
    /// # use ponko::prelude::*;
    /// # #[derive(Component)]
    /// # struct Coin;
    /// # struct Player(Entity);
    /// /// Sim system: picks up the coins the player touched.
    /// fn pick_up(ctx: &mut Ctx) {
    ///     let player = ctx.world.resource::<Player>().0;
    ///     for coin in ctx.touched_by::<Coin>(player) {
    ///         ctx.world.despawn(coin);
    ///     }
    /// }
    /// # }
    /// ```
    ///
    /// Like [`Events::read`](crate::events::Events::read), it gives each
    /// system every touch once: what began since the system last ran, which is
    /// this tick for a simulation system after the physics step. Unlike it, a
    /// system may ask several times in one run, for coins and then for
    /// enemies, and gets them all.
    ///
    /// The loop's body may change the world. An entity that is despawned by
    /// then, in this loop or before it, is left out, and so is the rest once
    /// `entity` itself is gone. A despawn queued with
    /// [`commands`](Self::commands) happens after the system, so it leaves
    /// nothing out.
    pub fn touched_by<T: Component>(&mut self, entity: Entity) -> Touched {
        Touched(self.touches_where(|world, a, b, list| {
            for (it, other) in [(a, b), (b, a)] {
                if it == entity && world.has::<T>(other) {
                    list.push((it, other));
                }
            }
        }))
    }

    /// Every pair of an entity with an `A` and one with a `B` that began to
    /// touch, in 2D or 3D, always in this order.
    ///
    /// ```
    /// # #[cfg(feature = "physics")] {
    /// # use ponko::prelude::*;
    /// # #[derive(Component)]
    /// # struct Bullet;
    /// # #[derive(Component)]
    /// # struct Enemy { health: i32 }
    /// /// Sim system: a bullet hurts one enemy and is gone.
    /// fn hits(ctx: &mut Ctx) {
    ///     for (bullet, enemy) in ctx.touches::<Bullet, Enemy>() {
    ///         ctx.world.get_mut::<Enemy>(enemy).unwrap().health -= 1;
    ///         ctx.world.despawn(bullet);
    ///     }
    /// }
    /// # }
    /// ```
    ///
    /// When two entities each have both components, they come in both orders;
    /// with `A` and `B` the same type, once. What a system sees and what
    /// happens to despawned entities is as with
    /// [`touched_by`](Self::touched_by): a pair with an entity that is gone
    /// is left out, so a bullet despawned in the loop hits no second enemy.
    pub fn touches<A: Component, B: Component>(&mut self) -> Touches {
        let same = TypeId::of::<A>() == TypeId::of::<B>();
        self.touches_where(|world, a, b, list| {
            if world.has::<A>(a) && world.has::<B>(b) {
                list.push((a, b));
            }
            if !same && world.has::<A>(b) && world.has::<B>(a) {
                list.push((b, a));
            }
        })
    }

    /// The pairs that `pick` pushes, of those that began to touch: the
    /// bindings' way in, which know components by id.
    #[doc(hidden)]
    pub fn touches_where(&mut self, pick: impl Fn(&World, Entity, Entity, &mut Vec<(Entity, Entity)>)) -> Touches {
        let spare = Arc::clone(&self.spare_touches);
        let mut pairs = lock(&spare).pop().unwrap_or_default();
        for hit in self.events.batch::<CollisionStarted>() {
            if self.world.is_alive(hit.a) && self.world.is_alive(hit.b) {
                pick(&self.world, hit.a, hit.b, &mut pairs);
            }
        }
        Touches {
            pairs,
            next: 0,
            gone: self.world.watch_despawns(),
            spare,
        }
    }
}

fn lock(spare: &SpareTouches) -> MutexGuard<'_, Vec<Vec<(Entity, Entity)>>> {
    spare.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pairs [`Ctx::touches`] found. It doesn't borrow the [`Ctx`].
pub struct Touches {
    pairs: Vec<(Entity, Entity)>,
    next: usize,
    gone: DespawnWatch,
    spare: SpareTouches,
}

impl Iterator for Touches {
    type Item = (Entity, Entity);

    fn next(&mut self) -> Option<(Entity, Entity)> {
        while let Some(&(a, b)) = self.pairs.get(self.next) {
            self.next += 1;
            if !self.gone.is_gone(a) && !self.gone.is_gone(b) {
                return Some((a, b));
            }
        }
        None
    }
}

impl Drop for Touches {
    fn drop(&mut self) {
        let mut pairs = std::mem::take(&mut self.pairs);
        pairs.clear();
        lock(&self.spare).push(pairs);
    }
}

/// The entities [`Ctx::touched_by`] found. It doesn't borrow the [`Ctx`].
pub struct Touched(Touches);

impl Iterator for Touched {
    type Item = Entity;

    fn next(&mut self) -> Option<Entity> {
        self.0.next().map(|(_, other)| other)
    }
}
