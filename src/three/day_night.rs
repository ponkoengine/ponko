//! A day that goes round: the sun, the moon and the look of the picture by the
//! hour ([`DayNight`]).

use crate::color::Color;
use crate::render::Lighting;

use super::{SceneSettings, Sky, SkyKit};

/// A day and night cycle for the sky kit: moves the sun through the day
/// ([`Sky::sun_direction_at`]), the moon through its phases, and dims the
/// night light with the moon, which lights the nights ([`Sky::moon`]). Hold one in the game and call
/// [`update`](Self::update) each frame (or [`advance`](Self::advance) and
/// [`apply`](Self::apply) to drive it yourself).
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::render::DayNight;
/// let mut day = DayNight::new(7.0); // seven in the morning
/// day.hours_per_second = 0.2; // a day in two minutes
/// Game::new("day", 1280, 720)
///     .system(move |ctx: &mut Ctx| day.update(ctx))
///     .run();
/// ```
///
/// [`apply`](Self::apply) turns the kit on if it is off. Turning
/// [`Lighting::shadow_sun_step`] up a little (0.01) keeps the sun's
/// shadows still between steps while the sun moves.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DayNight {
    /// The time of day, 0 to 24.
    pub hour: f32,
    /// Whole days gone by: the moon's phase moves on each day.
    pub day: u32,
    /// How fast the day goes: game hours per real second. Default 0.1 (a
    /// day in four minutes); 0 holds the time.
    pub hours_per_second: f32,
    /// Days from one new moon to the next. Default 29.5, as the real moon;
    /// fewer shows the phases sooner.
    pub days_per_moon: f32,
    /// The moon's phase on day 0 at midnight (see [`Moon::phase`](crate::render::Moon::phase)).
    /// Default 0.5 (full).
    pub first_phase: f32,
    /// The sun's color (before the atmosphere reddens it near the
    /// horizon). Default as [`Lighting`]'s.
    pub sun_color: Color,
    /// The sun's brightness (before the atmosphere dims it near the
    /// horizon). Default as [`Lighting`]'s.
    pub sun_intensity: f32,
    /// The night's light under a full moon; a new moon leaves a fifth of
    /// it. Default as [`Sky::night_light`].
    pub night_light: Color,
    /// Whether the picture goes with the hour, as the ready-made looks have
    /// it ([`Look`](crate::look::Look)): a longer exposure and more light
    /// from the sky at night, haze and a stronger sun in the evening. It
    /// writes the sun's softness, [`Lighting::ambient_intensity`] and
    /// `ambient_saturation`, [`Sky::haze`],
    /// and [`Post`](crate::d3::Post)'s exposure, bloom, contrast and
    /// saturation. Default on; off leaves all of them to the game.
    pub looks: bool,
}

impl DayNight {
    /// A cycle starting at `hour` o'clock on day 0.
    ///
    /// ```
    /// use ponko::render::DayNight;
    /// let day = DayNight::new(12.0);
    /// assert_eq!((day.hour, day.day), (12.0, 0));
    /// ```
    #[must_use]
    pub fn new(hour: f32) -> Self {
        let lighting = Lighting::default();
        Self {
            hour: hour.rem_euclid(24.0),
            day: 0,
            hours_per_second: 0.1,
            days_per_moon: 29.5,
            first_phase: 0.5,
            sun_color: lighting.sun_color,
            sun_intensity: lighting.sun_intensity,
            night_light: Sky::default().night_light,
            looks: true,
        }
    }

    /// Moves the clock on by `seconds` of real time
    /// ([`hours_per_second`](Self::hours_per_second) each), counting the
    /// days.
    ///
    /// ```
    /// use ponko::render::DayNight;
    /// let mut day = DayNight::new(23.0);
    /// day.hours_per_second = 1.0;
    /// day.advance(2.0);
    /// assert_eq!(day.day, 1);
    /// assert!((day.hour - 1.0).abs() < 1e-4);
    /// ```
    pub fn advance(&mut self, seconds: f32) {
        let hours = self.hour + seconds.max(0.0) * self.hours_per_second.max(0.0);
        if !hours.is_finite() {
            return;
        }
        let days = (hours / 24.0).floor();
        self.day = self.day.saturating_add(days as u32);
        self.hour = hours - days * 24.0;
    }

    /// The moon's phase now (see [`Moon::phase`](crate::render::Moon::phase)).
    ///
    /// ```
    /// use ponko::render::DayNight;
    /// let mut day = DayNight::new(0.0);
    /// day.first_phase = 0.0;
    /// day.days_per_moon = 8.0;
    /// day.day = 4;
    /// assert!((day.moon_phase() - 0.5).abs() < 1e-6, "full after half a cycle");
    /// ```
    #[must_use]
    pub fn moon_phase(&self) -> f32 {
        let days = self.day as f32 + self.hour / 24.0;
        (self.first_phase + days / self.days_per_moon.max(0.01)).rem_euclid(1.0)
    }

    /// Sets `scene` to this time: the sun's direction, color and brightness,
    /// the moon's phase (and the kit on, if it was off), the night light for
    /// the moon, and the picture for the hour ([`looks`](Self::looks)).
    ///
    /// ```
    /// use ponko::render::{DayNight, SceneSettings};
    /// let mut scene = SceneSettings::default();
    /// DayNight::new(12.0).apply(&mut scene);
    /// assert!(scene.sky.kit.is_some());
    /// assert!(scene.lighting.sun_direction.y < -0.8, "noon: the sun is high");
    /// ```
    pub fn apply(&self, scene: &mut SceneSettings) {
        let lighting = &mut scene.lighting;
        lighting.sun_direction = Sky::sun_direction_at(self.hour);
        lighting.sun_color = self.sun_color;
        lighting.sun_intensity = self.sun_intensity;
        let sky = &mut scene.sky;
        sky.kit.get_or_insert_with(SkyKit::default);
        sky.moon.phase = self.moon_phase();
        let moonlight = 0.2 + 0.8 * sky.moon.illumination();
        let n = self.night_light;
        sky.night_light = Color::rgba(n.r * moonlight, n.g * moonlight, n.b * moonlight, n.a);
        if self.looks {
            let height = (-lighting.sun_direction.y).clamp(-1.0, 1.0).asin().to_degrees();
            let mood = crate::look::Mood::at(height, self.hour < 12.0);
            lighting.sun_intensity *= mood.sun;
            lighting.shadow_sun_size_degrees = mood.softness;
            lighting.ambient_intensity = mood.light;
            lighting.ambient_saturation = mood.light_tint;
            sky.haze = mood.haze;
            let post = &mut scene.post;
            post.exposure = mood.exposure;
            post.bloom = mood.glow;
            post.contrast = mood.contrast;
            post.saturation = mood.saturation;
        }
    }

    /// [`advance`](Self::advance) by this frame's time, then
    /// [`apply`](Self::apply) to `ctx.scene3d`: the whole cycle, as a system.
    pub fn update(&mut self, ctx: &mut crate::ctx::Ctx) {
        self.advance(ctx.time.dt());
        self.apply(&mut ctx.scene3d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_night_cycle_counts_days_and_moves_the_moon() {
        let mut day = DayNight::new(22.0);
        day.hours_per_second = 2.0;
        day.days_per_moon = 4.0;
        day.first_phase = 0.0;
        let before = day.moon_phase();
        day.advance(2.0); // four hours: 2 o'clock the next day
        assert_eq!(day.day, 1);
        assert!((day.hour - 2.0).abs() < 1e-4);
        assert!(day.moon_phase() > before);
        let mut scene = SceneSettings::default();
        day.apply(&mut scene);
        assert_eq!(scene.lighting.sun_direction, Sky::sun_direction_at(2.0));
        assert!(scene.sky.kit.is_some(), "apply turns the kit on");
        assert_eq!(scene.sky.moon.phase, day.moon_phase());
        // A new moon leaves less night light than a full one.
        let dim = scene.sky.night_light;
        day.first_phase = 0.5 - day.moon_phase();
        day.apply(&mut scene);
        assert!(
            scene.sky.night_light.b > dim.b,
            "{:?} vs {dim:?}",
            scene.sky.night_light
        );
        // Held time.
        day.hours_per_second = 0.0;
        let hour = day.hour;
        day.advance(100.0);
        assert_eq!(day.hour, hour);
    }
    /// Through a whole day the light on the ground goes up and down without a
    /// step, and the shadows turn without a jump while there are any.
    #[test]
    fn a_day_and_a_night_have_no_step_in_light_or_shadow() {
        let mut day = DayNight::new(12.0);
        day.hours_per_second = 1.0 / 240.0; // 15 seconds of the day at a time
        let mut last: Option<(crate::prelude::Vec3, crate::prelude::Vec3, f32)> = None;
        let mut moonlit = 0;
        for _ in 0..24 * 240 {
            let mut scene = SceneSettings::default();
            day.apply(&mut scene);
            let (lighting, sky) = match crate::three::by_moonlight(&scene.lighting, &scene.sky) {
                Some(lit) => {
                    moonlit += 1;
                    lit
                }
                None => (scene.lighting, scene.sky),
            };
            let light = crate::three::SkyLight::new(&lighting, &sky);
            let seen = light.sun * scene.post.exposure;
            let even = light.sky.length() * lighting.ambient_intensity * scene.post.exposure;
            if let Some((direct, direction, around)) = last {
                let hour = day.hour;
                assert!((seen - direct).length() < 0.06, "at {hour}: {direct} to {seen}");
                assert!((even - around).abs() < 0.02, "at {hour}: {around} to {even}");
                if seen.max_element() > 2e-3 && direct.max_element() > 2e-3 {
                    let turned = direction.angle_between(lighting.sun_direction).to_degrees();
                    assert!(turned < 0.2, "at {hour}: the shadows turn by {turned} degrees");
                }
            }
            last = Some((seen, lighting.sun_direction, even));
            day.advance(1.0);
        }
        assert!(moonlit > 8 * 240, "the full moon lights most of the night: {moonlit}");
    }
}
