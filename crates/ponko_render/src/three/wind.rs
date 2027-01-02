//! The wind that blows over a scene.

use glam::Vec2;

/// The wind across the ground, `ctx.scene3d.wind`: what bends the
/// [`Grass`](https://ponko.dev/guide/grass.html) of a level, and its trees
/// and bushes ([`MaterialDesc::sway`](super::MaterialDesc::sway)), all in the
/// same gusts. A light breeze unless a level's look or the game says otherwise. Rain and snow have a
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

/// The wind as this frame's shaders have it: how hard it blows, and how far
/// its gusts have come.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc(hidden)]
pub struct WindNow {
    velocity: Vec2,
    gusts: f32,
    /// How far the gusts have gone, and had in the frame before.
    gone: Vec2,
    gone_before: Vec2,
    /// What to add to the game's x and z for coordinates that stay the same
    /// when the world's origin moves.
    lasting: Vec2,
    /// The frame it was last moved on in.
    frame: Option<u64>,
}

impl WindNow {
    /// Moves the gusts on, once in every `frame` of `dt` seconds.
    pub fn step(&mut self, wind: Wind, lasting: Vec2, frame: u64, dt: f32) {
        self.velocity = if wind.velocity.is_finite() {
            wind.velocity.clamp_length_max(60.0)
        } else {
            Vec2::ZERO
        };
        self.gusts = if wind.gusts.is_finite() {
            wind.gusts.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.lasting = lasting;
        if self.frame.replace(frame) == Some(frame) {
            return;
        }
        self.gone_before = self.gone;
        // Gusts run faster than the air near the ground.
        self.gone += self.velocity * dt * 1.6;
        if self.gone.abs().max_element() > 8192.0 {
            self.gone = Vec2::ZERO;
            self.gone_before = Vec2::ZERO;
        }
    }

    /// `Frame::wind` in `mesh.wgsl`.
    pub fn uniform(&self) -> [[f32; 4]; 3] {
        [
            [self.velocity.x, self.velocity.y, self.gusts, 0.0],
            [self.gone.x, self.gone.y, self.gone_before.x, self.gone_before.y],
            [self.lasting.x, self.lasting.y, 0.0, 0.0],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gusts_move_on_once_a_frame_and_remember_where_they_were() {
        let mut now = WindNow::default();
        let wind = Wind::new(Vec2::new(10.0, 0.0));
        now.step(wind, Vec2::ZERO, 1, 0.1);
        now.step(wind, Vec2::ZERO, 1, 0.1);
        assert_eq!(now.uniform()[1], [1.6, 0.0, 0.0, 0.0]);
        now.step(wind, Vec2::ZERO, 2, 0.1);
        assert_eq!(now.uniform()[1], [3.2, 0.0, 1.6, 0.0]);
    }

    #[test]
    fn wind_that_is_no_number_is_no_wind() {
        let mut now = WindNow::default();
        now.step(Wind::new(Vec2::NAN).with_gusts(f32::NAN), Vec2::ZERO, 1, 0.1);
        assert_eq!(now.uniform(), [[0.0; 4]; 3]);
    }
}
