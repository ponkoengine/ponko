//! Platforms on a fixed way: [`MovingPlatform`].
//!
//! **Maturity: tested**, no guide chapter. Game: none. Tests: `tests/net_walk.rs`. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: not
//! involved. Missing: a reference game that uses it.

#![deny(missing_docs)]

use glam::Vec3;
use ponko_ecs::{Component, World};

/// Goes along its points and back, over and over: a platform to ride, a
/// lift, a saw. Put it on an entity with a transform (2D or 3D); the engine
/// moves it.
///
/// ```
/// use ponko::d2;
/// use ponko::prelude::*;
///
/// fn setup(ctx: &mut Ctx) {
///     let way = MovingPlatform::new([vec3(0.0, 80.0, 0.0), vec3(120.0, 80.0, 0.0)], 40.0);
///     let shape = d2::Collider::rect(vec2(48.0, 8.0));
///     ctx.world.spawn((way, d2::Transform::default(), d2::RigidBody::kinematic(), d2::Velocity::default(), shape));
/// }
/// # let mut world = Game::new("t", 1, 1).physics(Vec2::ZERO).run_headless_with(60, setup);
/// # let mut x = 0.0;
/// # world.query::<&d2::Transform>().for_each(|t| x = t.position.x);
/// # assert!((x - 40.0).abs() < 0.01, "{x}");
/// ```
///
/// Where it is depends on nothing but the time ([`at`](Self::at)). So in a
/// network game whose players are predicted in the level
/// ([`predicted_in_level`](crate::net::Replication::predicted_in_level))
/// nobody sends it: every machine knows where it is at the tick its player
/// is ahead, and riding it needs no corrections. In other network games a
/// client counts its own time: spawn the platform on the server only, and
/// replicate its transform.
///
/// Give it a kinematic [`d2::RigidBody`](crate::d2::RigidBody) (or
/// [`d3::RigidBody`](crate::d3::RigidBody)) to stand on, and a
/// [`d2::Velocity`](crate::d2::Velocity) as well to carry crates.
///
/// Reflected as `MovingPlatform`, so levels, prefabs and saves can have it.
#[derive(Debug, Clone, Default, PartialEq, Component, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MovingPlatform {
    /// Its way, from one end to the other. In 2D, `z` isn't used.
    pub points: Vec<Vec3>,
    /// How fast it goes, in units per second.
    pub speed: f32,
}

impl MovingPlatform {
    /// Along `points` and back at `speed` units per second.
    #[must_use]
    pub fn new(points: impl IntoIterator<Item = Vec3>, speed: f32) -> Self {
        Self {
            points: points.into_iter().collect(),
            speed,
        }
    }

    /// Where it is, `time` seconds after it left its first point.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let lift = MovingPlatform::new([Vec3::ZERO, vec3(0.0, 4.0, 0.0)], 2.0);
    /// assert_eq!(lift.at(1.0).y, 2.0);
    /// assert_eq!(lift.at(3.0).y, 2.0); // on its way back
    /// ```
    #[must_use]
    pub fn at(&self, time: f64) -> Vec3 {
        // Only operations that every processor rounds the same way.
        let length = |w: &[Vec3]| f64::from(w[0].distance(w[1]));
        let Some(&first) = self.points.first() else {
            return Vec3::ZERO;
        };
        let total: f64 = self.points.windows(2).map(length).sum();
        let gone = time * f64::from(self.speed.abs());
        if total <= 0.0 || !total.is_finite() || !gone.is_finite() {
            return first;
        }
        let gone = gone.rem_euclid(2.0 * total);
        let mut left = if gone > total { 2.0 * total - gone } else { gone };
        for w in self.points.windows(2) {
            let length = length(w);
            if length > 0.0 && left <= length {
                return w[0] + (w[1] - w[0]) * (left / length) as f32;
            }
            left -= length;
        }
        self.points[self.points.len() - 1]
    }

    /// How fast it moves in the `dt` seconds after `time`.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub(crate) fn velocity(&self, time: f64, dt: f32) -> Vec3 {
        if dt > 0.0 {
            (self.at(time + f64::from(dt)) - self.at(time)) / dt
        } else {
            Vec3::ZERO
        }
    }
}

/// Before the systems of the tick that starts at `time`: what the physics
/// step moves is where it starts and gets its speed; the rest is where it
/// will be.
pub(crate) fn before_tick(world: &mut World, time: f64, dt: f32) {
    let after = time + f64::from(dt);
    #[cfg(feature = "physics")]
    world
        .query::<(
            &MovingPlatform,
            &mut crate::d2::Transform,
            Option<&mut crate::d2::Velocity>,
        )>()
        .for_each(|(way, t, velocity)| {
            t.position = way.at(if velocity.is_some() { time } else { after }).truncate();
            if let Some(velocity) = velocity {
                velocity.linear = way.velocity(time, dt).truncate();
            }
        });
    #[cfg(not(feature = "physics"))]
    world
        .query::<(&MovingPlatform, &mut crate::d2::Transform)>()
        .for_each(|(way, t)| t.position = way.at(after).truncate());
    #[cfg(feature = "physics3d")]
    world
        .query::<(
            &MovingPlatform,
            &mut crate::d3::Transform,
            Option<&mut crate::d3::Velocity>,
        )>()
        .for_each(|(way, t, velocity)| {
            t.position = way.at(if velocity.is_some() { time } else { after });
            if let Some(velocity) = velocity {
                velocity.linear = way.velocity(time, dt);
            }
        });
    #[cfg(all(feature = "3d", not(feature = "physics3d")))]
    world
        .query::<(&MovingPlatform, &mut crate::d3::Transform)>()
        .for_each(|(way, t)| t.position = way.at(after));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_platform_goes_there_and_back_and_stays_on_its_way() {
        let way = MovingPlatform::new([Vec3::ZERO, Vec3::ZERO, Vec3::X * 3.0, Vec3::new(3.0, 1.0, 0.0)], 2.0);
        for (time, place) in [
            (0.0, Vec3::ZERO),
            (1.0, Vec3::X * 2.0),
            (2.0, Vec3::new(3.0, 1.0, 0.0)),
            (4.0, Vec3::ZERO),
        ] {
            assert!(way.at(time).distance(place) < 1e-6, "{time}: {}", way.at(time));
        }
        assert!(way.at(1.0e7).is_finite());
        assert_eq!(MovingPlatform::default().at(5.0), Vec3::ZERO);
        assert_eq!(MovingPlatform::new([Vec3::Y], 3.0).at(5.0), Vec3::Y);
        assert_eq!(MovingPlatform::new([Vec3::Y, Vec3::X], f32::NAN).at(5.0), Vec3::Y);
    }
}
