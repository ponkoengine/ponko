//! The wind that blows over a scene.

use glam::Vec2;

/// The wind across the ground, `ctx.scene3d.wind`: what bends the
/// [`Grass`](https://ponko.dev/guide/grass.html) of a level. A light breeze
/// unless a level's look or the game says otherwise. Rain and snow have a
/// wind of their own ([`Precipitation::wind`](super::Precipitation::wind));
/// a level's weather sets both.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// // A storm from the west.
/// ctx.scene3d.wind = ponko::render::Wind::new(vec2(14.0, 2.0)).with_gusts(0.9);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wind {
    /// How fast it blows along x and z, in metres a second: 2 is a breeze, 8
    /// moves branches, 18 is a storm.
    pub velocity: Vec2,
    /// How uneven it is: 0 blows steadily, 1 in gusts one sees running over
    /// a meadow.
    pub gusts: f32,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            velocity: Vec2::new(2.2, 0.9),
            gusts: 0.6,
        }
    }
}

impl Wind {
    /// Wind of `velocity` metres a second along x and z.
    #[must_use]
    pub fn new(velocity: Vec2) -> Self {
        Self {
            velocity,
            ..Self::default()
        }
    }

    /// The same, as uneven as `gusts` (0 to 1).
    #[must_use]
    pub fn with_gusts(mut self, gusts: f32) -> Self {
        self.gusts = gusts;
        self
    }
}
