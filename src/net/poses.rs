//! Snapshots of the engine's transforms: how they blend, and the component
//! that shows a remote entity from its stream.

use ponko_net::internal::turn;
#[cfg(feature = "3d")]
use ponko_net::parts::{Pose, SnapshotStream};

use super::Interpolate;

/// Position and scale move in straight lines, the rotation the short way
/// round; extrapolation keeps the last speed and spin.
/// ```
/// use ponko::net::Interpolate;
/// use ponko::prelude::*;
/// let a = ponko::d2::Transform::at(vec2(0.0, 0.0)).rotated(3.0);
/// let b = ponko::d2::Transform::at(vec2(10.0, 0.0)).rotated(-3.0);
/// let mid = ponko::d2::Transform::interpolate(&a, &b, 1.0, 0.5);
/// assert_eq!(mid.position, vec2(5.0, 0.0));
/// assert!((mid.rotation - std::f32::consts::PI).abs() < 1e-5, "through π, not through 0");
/// ```
impl Interpolate for crate::d2::Transform {
    fn interpolate(a: &Self, b: &Self, _span: f32, t: f32) -> Self {
        Self {
            position: a.position.lerp(b.position, t),
            rotation: a.rotation + turn(a.rotation, b.rotation) * t,
            scale: a.scale.lerp(b.scale, t),
        }
    }

    fn extrapolate(prev: &Self, last: &Self, span: f32, ahead: f32) -> Self {
        if span <= 0.0 {
            return *last;
        }
        Self {
            position: last.position + (last.position - prev.position) / span * ahead,
            rotation: last.rotation + turn(prev.rotation, last.rotation) / span * ahead,
            scale: last.scale,
        }
    }
}

/// Position and scale move in straight lines, the rotation along the
/// shortest arc; extrapolation keeps the last speed (not the spin).
/// ```
/// use ponko::net::Interpolate;
/// use ponko::prelude::*;
/// let a = ponko::d3::Transform::at(vec3(0.0, 0.0, 0.0));
/// let b = ponko::d3::Transform::at(vec3(0.0, 4.0, 0.0));
/// assert_eq!(ponko::d3::Transform::interpolate(&a, &b, 1.0, 0.25).position, vec3(0.0, 1.0, 0.0));
/// ```
#[cfg(feature = "3d")]
impl Interpolate for crate::d3::Transform {
    fn interpolate(a: &Self, b: &Self, _span: f32, t: f32) -> Self {
        Self {
            position: a.position.lerp(b.position, t),
            rotation: a.rotation.slerp(b.rotation, t).normalize(),
            scale: a.scale.lerp(b.scale, t),
        }
    }

    fn extrapolate(prev: &Self, last: &Self, span: f32, ahead: f32) -> Self {
        if span <= 0.0 {
            return *last;
        }
        Self {
            position: last.position + (last.position - prev.position) / span * ahead,
            ..*last
        }
    }
}

/// Component: a remote entity's incoming [`Pose`] snapshots, applied to its
/// `d3::Transform` by [`apply_net_poses`]. Push each
/// decoded update from your message handler with `ctx.time.elapsed()` as the
/// arrival time.
///
/// ```
///
/// use ponko::prelude::*;
/// let world = Game::new("remote", 1, 1)
///     .system(systems::apply_net_poses)
///     .run_headless_with(60, |ctx| {
///         let mut pose = ponko::net::parts::NetPose::default();
///         pose.stream.push(0.0, 0.0, ponko::net::parts::Pose::at(vec3(0.0, 0.0, 0.0)));
///         pose.stream.push(1.0, 1.0, ponko::net::parts::Pose::at(vec3(100.0, 0.0, 0.0)));
///         ctx.world.spawn((ponko::d3::Transform::default(), pose));
///     });
/// # let _ = world;
/// ```
#[cfg(feature = "3d")]
#[derive(Clone, Debug, Default, ponko_ecs::Component)]
pub struct NetPose {
    /// The buffered snapshots and clock estimate.
    pub stream: SnapshotStream<Pose>,
}

/// System: sets the `d3::Transform` position and rotation
/// of every entity with a [`NetPose`] from its stream, sampled at
/// `ctx.time.elapsed()` (scale is left alone). Entities without snapshots stay
/// where they are. Add it with `Game::system`, so entities
/// move every frame whatever the simulation does; the stream's timestamps are matched against
/// `ctx.time.elapsed()`, so push with that clock.
///
/// ```
///
/// use ponko::prelude::*;
/// let _ = Game::new("remote", 1, 1).system(systems::apply_net_poses);
/// ```
#[cfg(feature = "3d")]
pub fn apply_net_poses(ctx: &mut crate::ctx::Ctx) {
    let now = ctx.time.elapsed();
    ctx.world
        .query::<(&NetPose, &mut crate::d3::Transform)>()
        .for_each(|(pose, transform)| {
            if let Some(sample) = pose.stream.sample(now) {
                transform.position = sample.value.position;
                transform.rotation = sample.value.rotation;
            }
        });
}
