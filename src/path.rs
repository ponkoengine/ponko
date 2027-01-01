//! Paths: a line or a curve through points, and things that go along it.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::path::{Path, PathFollower};
//!
//! let mut world = World::new();
//! let lane = world.spawn((
//!     d2::Transform::default(),
//!     Path::smooth([vec2(0.0, 0.0), vec2(120.0, 40.0), vec2(320.0, 0.0)]),
//! ));
//! world.spawn((d2::Transform::default(), PathFollower::new(lane).speed(60.0).turn_along()));
//! ```
//!
//! See [Paths](https://ponko.dev/guide/paths.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

#![deny(missing_docs)]

#[cfg(feature = "3d")]
use glam::Vec3;
use glam::{Vec2, vec2};
use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

use crate::ctx::Ctx;

pub use ponko_anim::path::{Path, PathCurve, PathEnd, PathPlace, PathSpot};

/// Has its entity go along the [`Path`] of another one, at an even speed.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::Transform;
/// # let mut world = Game::new("t", 1, 1).run_headless_with(61, |ctx: &mut Ctx| {
/// let lane = ctx.world.spawn((Transform::default(), Path::smooth([vec2(0.0, 0.0), vec2(90.0, 40.0), vec2(200.0, 0.0)])));
/// ctx.world.spawn((Transform::default(), PathFollower::new(lane).speed(60.0).turn_along()));
/// # });
/// # let mut x = 0.0;
/// # world.query::<(&Transform, &PathFollower)>().for_each(|(t, _)| x = t.position.x);
/// # assert!((40.0..60.0).contains(&x), "{x}");
/// ```
///
/// The engine moves it before every tick's physics. A body (a kinematic one
/// is best) gets a velocity instead of being put somewhere, so it carries
/// what stands on it and pushes what is in the way. At the end of the path
/// a [`PathDone`] is sent.
///
/// Reflected as `PathFollower`, so levels, prefabs and saves can have it.
#[derive(Clone, Copy, Debug, PartialEq, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct PathFollower {
    /// The entity with the [`Path`].
    pub path: Entity,
    /// Units a second along it; negative goes from the end to the start.
    pub speed: f32,
    /// How far along the path it is.
    pub distance: f32,
    /// What it does at the end.
    pub end: PathEnd,
    /// Whether it turns the way the path goes: in 2D its right side goes
    /// first, in 3D its front.
    pub turn: bool,
    /// How far to the right of the path it keeps, seen the way the path
    /// goes; negative for the left.
    pub side: f32,
    /// With [`PathEnd::PingPong`], whether it is on its way back.
    pub back: bool,
}

impl Default for PathFollower {
    fn default() -> Self {
        Self::new(Entity::NOBODY)
    }
}

/// Sent when a [`PathFollower`] comes to the end of its path: each time it
/// starts again or turns round, and once when it stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PathDone {
    /// Who came there.
    pub entity: Entity,
    /// The entity with the path.
    pub path: Entity,
    /// Whether it is the first point it came to and not the last.
    pub at_start: bool,
}

impl PathFollower {
    /// Along the [`Path`] of entity `path`, from its start, 100 units a
    /// second, around and around.
    #[must_use]
    pub fn new(path: Entity) -> Self {
        Self {
            path,
            speed: 100.0,
            distance: 0.0,
            end: PathEnd::Loop,
            turn: false,
            side: 0.0,
            back: false,
        }
    }

    /// The same, at `speed` units a second.
    #[must_use]
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// The same, from `distance` along the path on.
    #[must_use]
    pub fn from(mut self, distance: f32) -> Self {
        self.distance = distance;
        self
    }

    /// The same, turning the way the path goes.
    #[must_use]
    pub fn turn_along(mut self) -> Self {
        self.turn = true;
        self
    }

    /// The same, doing `end` at the end of the path.
    #[must_use]
    pub fn at_end(mut self, end: PathEnd) -> Self {
        self.end = end;
        self
    }

    /// The same, keeping `side` units to the right of the path.
    #[must_use]
    pub fn to_the_side(mut self, side: f32) -> Self {
        self.side = side;
        self
    }

    /// Goes on for `dt` seconds on a path of `length`. The end it came to,
    /// `true` for the start, and whether it is at the other end now.
    fn go(&mut self, length: f32, dt: f32) -> (Option<bool>, bool) {
        let by = self.speed * dt * if self.back { -1.0 } else { 1.0 };
        let to = self.distance + by;
        if by == 0.0 || !to.is_finite() || length <= 0.0 {
            return (None, false);
        }
        // Around and around backwards, the start is passed once.
        if (0.0..length).contains(&to) && (to > 0.0 || by > 0.0 || self.end == PathEnd::Loop) {
            self.distance = to;
            return (None, false);
        }
        let start = to <= 0.0;
        let was = if start {
            self.distance <= 0.0
        } else {
            self.distance >= length
        };
        match self.end {
            PathEnd::Loop => {
                self.distance = to.rem_euclid(length);
                (Some(start), true)
            }
            PathEnd::PingPong => {
                let over = to.rem_euclid(2.0 * length);
                self.distance = if over > length { 2.0 * length - over } else { over };
                self.back = !self.back;
                (Some(start), false)
            }
            // `PathEnd::Stop`.
            _ => {
                self.distance = to.clamp(0.0, length);
                ((!was).then_some(start), false)
            }
        }
    }

    /// Whether it goes towards the start.
    fn is_backwards(&self) -> bool {
        (self.speed < 0.0) != self.back
    }
}

/// Before the systems of a tick of `dt` seconds: what the physics step moves
/// gets its speed, the rest is where it will be.
pub(crate) fn before_tick(ctx: &mut Ctx, dt: f32) {
    if ctx.world.query::<&PathFollower>().is_empty() {
        return;
    }
    let mut list = std::mem::take(&mut ctx.followers);
    list.clear();
    list.extend(ctx.world.query::<(Entity, &PathFollower)>().iter().map(|(e, _)| e));
    for &entity in &list {
        if let Some(done) = go_on(&mut ctx.world, entity, dt) {
            ctx.events.send(done);
        }
    }
    ctx.followers = list;
}

/// Takes one follower a tick further.
fn go_on(world: &mut World, entity: Entity, dt: f32) -> Option<PathDone> {
    let mut follower = *world.get::<PathFollower>(entity)?;
    let path = world.get::<Path>(follower.path)?;
    let from = path.at(follower.distance);
    let (done, jumped) = follower.go(path.length(), dt);
    let jumped = jumped && !path.is_closed();
    let to = path.at(follower.distance);
    // Going back it faces the other way, but keeps to the same side.
    let way = if follower.is_backwards() { -1.0 } else { 1.0 };
    let (of, side, turn) = (follower.path, follower.side, follower.turn);
    if let Some(own) = world.get_mut::<PathFollower>(entity) {
        *own = follower;
    }
    let speed = if jumped { follower.speed.abs() } else { 0.0 };
    if world.get::<crate::d2::Transform>(entity).is_some() {
        let base = world.get::<crate::d2::Transform>(of).copied().unwrap_or_default();
        let place = |spot: &PathSpot| {
            let along = spot.direction.truncate();
            let local = spot.position.truncate() + vec2(-along.y, along.x) * side;
            let position = base.to_world(&crate::d2::Transform::at(local)).position;
            let ahead = base.to_world(&crate::d2::Transform::at(local + along * way)).position;
            let ahead = ahead - position;
            let rotation = (turn && ahead != Vec2::ZERO).then(|| ponko_base::same_maths::atan2(ahead.y, ahead.x));
            (position, rotation, ahead.normalize_or_zero())
        };
        let (now, next) = (place(&from), place(&to));
        #[cfg(feature = "physics")]
        if dt > 0.0
            && let Some(velocity) = world.get_mut::<crate::d2::Velocity>(entity)
        {
            velocity.linear = if jumped { now.2 * speed } else { (next.0 - now.0) / dt };
            if let (Some(a), Some(b), false) = (now.1, next.1, jumped) {
                let turn = std::f32::consts::TAU;
                velocity.angular = ((b - a + turn / 2.0).rem_euclid(turn) - turn / 2.0) / dt;
            }
            put2d(world, entity, now.0, now.1);
            return done.map(|at_start| PathDone {
                entity,
                path: of,
                at_start,
            });
        }
        let _ = (speed, now);
        put2d(world, entity, next.0, next.1);
        return done.map(|at_start| PathDone {
            entity,
            path: of,
            at_start,
        });
    }
    #[cfg(feature = "3d")]
    if world.get::<crate::d3::Transform>(entity).is_some() {
        let base = world.get::<crate::d3::Transform>(of).copied().unwrap_or_default();
        let place = |spot: &PathSpot| {
            let right = spot.direction.cross(Vec3::Y).normalize_or_zero();
            let at = |local: Vec3| base.to_world(&crate::d3::Transform::at(local)).position;
            let local = spot.position + right * side;
            let position = at(local);
            let ahead = at(local + spot.direction * way) - position;
            let rotation = (turn && ahead != Vec3::ZERO).then(|| ponko_base::transform::look_rotation(ahead));
            (position, rotation, ahead.normalize_or_zero())
        };
        let next = place(&to);
        #[cfg(feature = "physics3d")]
        if dt > 0.0
            && let Some(velocity) = world.get_mut::<crate::d3::Velocity>(entity)
        {
            let now = place(&from);
            velocity.linear = if jumped { now.2 * speed } else { (next.0 - now.0) / dt };
            if let (Some(a), Some(b), false) = (now.1, next.1, jumped) {
                let by: glam::Quat = b * a.inverse();
                let by = if by.w < 0.0 { -by } else { by };
                velocity.angular = by.to_scaled_axis() / dt;
            }
            put3d(world, entity, now.0, now.1);
            return done.map(|at_start| PathDone {
                entity,
                path: of,
                at_start,
            });
        }
        put3d(world, entity, next.0, next.1);
        return done.map(|at_start| PathDone {
            entity,
            path: of,
            at_start,
        });
    }
    None
}

fn put2d(world: &mut World, entity: Entity, position: Vec2, rotation: Option<f32>) {
    if let Some(own) = world.get_mut::<crate::d2::Transform>(entity) {
        own.position = position;
        own.rotation = rotation.unwrap_or(own.rotation);
    }
}

#[cfg(feature = "3d")]
fn put3d(world: &mut World, entity: Entity, position: Vec3, rotation: Option<glam::Quat>) {
    if let Some(own) = world.get_mut::<crate::d3::Transform>(entity) {
        own.position = position;
        own.rotation = rotation.unwrap_or(own.rotation);
    }
}
