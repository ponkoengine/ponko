//! The component that shows a remote entity from its stream of snapshots.

#[cfg(feature = "3d")]
use ponko_net::parts::{Pose, SnapshotStream};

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
