//! Platforms on a fixed way: [`MovingPlatform`].
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::moving_platform::MovingPlatform;
//!
//! let lift = MovingPlatform::new([vec3(0.0, 0.0, 0.0), vec3(0.0, 4.0, 0.0)], 2.0);
//! assert_eq!(lift.at(1.0), vec3(0.0, 2.0, 0.0));
//! ```
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

pub use ponko_world::moving_platform::MovingPlatform;

use ponko_ecs::World;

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
