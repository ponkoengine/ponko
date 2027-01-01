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

use ponko_ecs::{Component, DespawnWatch, Entity, World};

use crate::ctx::Ctx;

mod surface;
mod why;
pub use ponko_world::collision::{
    BodyKind, CollisionGroups, CollisionLayer, CollisionLayers, CollisionStarted, CollisionStopped, Excluded,
    JointDrive, JointMotion, SeenLayers, Surface, SurfaceId,
};
#[allow(unused_imports)] // some only with one of the two physics
pub(crate) use ponko_world::collision::{
    HARD, Kin, MOTOR_DAMPING, capsule_half_line, check_max_slope, distance_limits,
};
pub use surface::SurfaceAt;
pub(crate) use why::{Pair, Side};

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
