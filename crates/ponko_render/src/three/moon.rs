//! The moon ([`Moon`]): where it stands, and the light it gives at night.
//! [`by_moonlight`] hands the scene's directional light over to it while the
//! sun is down, so that nights have shadows and a lit side.

use glam::Vec3;

use super::sky_kit::{hour_angle, sky_pole, turned};
use super::{Lighting, Sky, linear};
use crate::color::Color;

/// The sun the sky is drawn for when the scene's directional light is
/// something else ([`Sky::sun`]), such as another planet or a moon of the
/// game's own. The engine does this by itself for [`Sky::moon`].
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::render::{Sky, SkySun};
/// # fn f(ctx: &mut Ctx) {
/// // Two in the morning: a red planet lights the scene and casts the
/// // shadows, the sky stays dark for the sun far below the horizon.
/// ctx.scene3d.lighting.sun_direction = vec3(0.3, -0.8, 0.5).normalize();
/// ctx.scene3d.lighting.sun_color = Color::rgb(1.0, 0.5, 0.4);
/// ctx.scene3d.lighting.sun_intensity = 0.3;
/// ctx.scene3d.sky.sun = Some(SkySun::new(Sky::sun_direction_at(2.0)));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SkySun {
    /// Which way sunlight travels, as [`Lighting::sun_direction`].
    pub direction: Vec3,
    /// The sun's color (before the atmosphere reddens it near the horizon).
    /// Default as [`Lighting`]'s.
    pub color: Color,
    /// The sun's brightness (before the atmosphere dims it near the
    /// horizon). Default as [`Lighting`]'s.
    pub intensity: f32,
}

impl SkySun {
    /// The sun travelling along `direction`, with [`Lighting`]'s default
    /// color and brightness.
    ///
    /// ```
    /// use ponko::render::{Lighting, Sky, SkySun};
    /// let sun = SkySun::new(Sky::sun_direction_at(23.0));
    /// assert_eq!(sun.intensity, Lighting::default().sun_intensity);
    /// ```
    #[must_use]
    pub fn new(direction: Vec3) -> Self {
        let lighting = Lighting::default();
        Self {
            direction,
            color: lighting.sun_color,
            intensity: lighting.sun_intensity,
        }
    }
}

/// The moon of a night sky ([`Sky::moon`]).
///
/// While the sun is down it is the light that casts the shadows: some
/// degrees after sunset the scene's directional light goes over from the sun
/// to the moon, as [`light`](Self::light) says, and takes its color from
/// [`Sky::night_light`]. Less of that light comes from everywhere then, so the
/// shade is darker and what the moon shines on brighter. A new moon, or one
/// below the horizon, leaves the night as it is, without shadows.
///
/// ```
/// use ponko::render::Moon;
/// let full = Moon { phase: 0.5, ..Moon::default() };
/// assert!((full.illumination() - 1.0).abs() < 1e-6);
/// assert!(Moon { phase: 0.0, ..Moon::default() }.illumination() < 1e-6);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moon {
    /// Which way moonlight travels (like [`Lighting::sun_direction`]); `None`
    /// (the default): the moon follows the sun across the sky, as far
    /// behind it as its [`phase`](Self::phase) says (with the sun when new,
    /// opposite it when full).
    pub direction: Option<Vec3>,
    /// Where it is in its cycle: 0 new, 0.25 first quarter (lit on the
    /// right), 0.5 full, 0.75 last quarter, 1 new again. Default 0.5.
    pub phase: f32,
    /// Its size in the sky, in degrees across. Default 2 (the real moon is
    /// about 0.5, which looks small on a screen).
    pub size_degrees: f32,
    /// How bright it is to look at, 0 for no moon. Default 1.
    pub brightness: f32,
    /// How much it lights the scene, with shadows, while the sun is down. At 1
    /// (the default) a full moon makes the open ground about half as bright
    /// again as [`Sky::night_light`] alone; 0 leaves only that, without
    /// shadows.
    pub light: f32,
}

impl Default for Moon {
    fn default() -> Self {
        Self {
            direction: None,
            phase: 0.5,
            size_degrees: 2.0,
            brightness: 1.0,
            light: 1.0,
        }
    }
}

impl Moon {
    /// The share of the moon's face that is lit at its phase: 0 new, 1 full.
    #[must_use]
    pub fn illumination(&self) -> f32 {
        0.5 - 0.5 * (self.phase * std::f32::consts::TAU).cos()
    }

    /// The direction toward the moon, for the sun toward `to_sun`.
    #[doc(hidden)]
    pub fn to_moon(&self, to_sun: Vec3) -> Vec3 {
        match self.direction.and_then(|d| (-d).try_normalize()) {
            Some(d) => d,
            None => turned(to_sun, sky_pole(), -self.phase * std::f32::consts::TAU),
        }
    }
}

/// What the sky's shaders read of the moon and of the sun the sky is drawn
/// for, for the directional light toward `to_light`: their entries of
/// `SkyKit::frame_params`, the rest zero (the kit off).
pub(crate) fn moon_params(sky: &Sky, to_light: Vec3) -> [[f32; 4]; 8] {
    let moon = &sky.moon;
    let to_sun = sky.sun.and_then(|s| (-s.direction).try_normalize()).unwrap_or(to_light);
    let at = moon.to_moon(to_sun);
    let radius = (moon.size_degrees.clamp(0.05, 30.0) * 0.5).to_radians();
    let mut params = [[0.0; 4]; 8];
    params[0] = [at.x, at.y, at.z, moon.phase.rem_euclid(1.0)];
    params[3] = [0.0, hour_angle(to_sun), radius.cos(), moon.brightness.max(0.0)];
    params[6] = [to_sun.x, to_sun.y, to_sun.z, f32::from(sky.sun.is_some())];
    if let Some(sun) = sky.sun {
        let [r, g, b, _] = linear(sun.color);
        let k = sun.intensity.max(0.0);
        params[7] = [r * k, g * k, b * k, 0.0];
    }
    params
}

/// How high the sun is (degrees) where the moon begins to light the scene,
/// and where it does wholly. The sun's own light ends at the horizon.
const MOON_FROM: f32 = -4.0;
const MOON_WHOLE: f32 = -10.0;
/// How much of the night's even light a full moon takes away, and how much
/// light of its own it gives the level ground for that, as a share of it.
const MOON_TAKES: f32 = 0.6;
const MOON_GIVES: f32 = 1.2;

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `lighting` and `sky` as the renderer draws them while the moon lights the
/// scene: the directional light is the moon's, the sky's sun is the real one
/// ([`Sky::sun`]), and as much less light comes from everywhere as the moon
/// gives. `None` by day, without a moon, and under a sky that isn't the
/// engine's own (a flat one, a sky shader, a [`Sky::sun`] of the game's).
#[doc(hidden)]
pub fn by_moonlight(lighting: &Lighting, sky: &Sky) -> Option<(Lighting, Sky)> {
    let ours = (sky.atmosphere || sky.kit.is_some()) && sky.shader.is_none() && sky.sun.is_none();
    let to_sun = (-lighting.sun_direction).try_normalize()?;
    let sun_height = to_sun.y.clamp(-1.0, 1.0).asin().to_degrees();
    if !ours || sun_height >= MOON_FROM {
        return None;
    }
    let to_moon = sky.moon.to_moon(to_sun);
    let strength = smoothstep(MOON_FROM, MOON_WHOLE, sun_height)
        * smoothstep(0.0, 0.17, to_moon.y)
        * sky.moon.illumination()
        * sky.moon.light.max(0.0);
    let [r, g, b, _] = linear(sky.night_light);
    // What the ground gets from everywhere: half of it is the sky's glow
    // (`ponko_air_and_land` in sky.wgsl).
    let night = Vec3::new(r, g, b) * 0.5 * lighting.ambient_intensity.max(0.0);
    let bright = night.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    if !(strength > 0.0 && bright > 0.0 && strength.is_finite() && bright.is_finite()) {
        return None;
    }
    let mut lit = *lighting;
    lit.sun_direction = -to_moon;
    // Paler than the night: about half way to white. The air takes a fifth.
    let color = (night / bright).lerp(Vec3::ONE, 0.5);
    let most = color.max_element();
    let srgb = (color / most).map(super::to_srgb);
    lit.sun_color = Color::rgb(srgb.x, srgb.y, srgb.z);
    // Measured on level ground; near the horizon that would be a glare on
    // everything upright.
    let up = to_moon.y.max(0.35) * 0.8;
    lit.sun_intensity = std::f32::consts::PI * bright * most * MOON_GIVES * strength / up;
    lit.ambient_intensity *= 1.0 - MOON_TAKES * strength.min(1.0);
    let mut dark = *sky;
    dark.sun = Some(SkySun {
        direction: lighting.sun_direction,
        color: lighting.sun_color,
        intensity: lighting.sun_intensity,
    });
    Some((lit, dark))
}

#[cfg(test)]
mod tests {
    use super::super::SkyLight;
    use super::*;

    fn night(hour: f32, moon: Moon) -> (Lighting, Sky) {
        let lighting = Lighting {
            sun_direction: Sky::sun_direction_at(hour),
            ..Lighting::default()
        };
        let sky = Sky { moon, ..Sky::default() };
        (lighting, sky)
    }

    /// The light on level ground, and on what faces the directional light.
    fn ground(lighting: &Lighting, sky: &Sky) -> (f32, f32) {
        let light = SkyLight::new(lighting, sky);
        let bright = |v: Vec3| v.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        let direct = bright(light.sun) / std::f32::consts::PI;
        // As the environment holds it: half of `SkyLight::sky`'s night.
        let [r, g, b, _] = linear(sky.night_light);
        let even = bright(light.sky - Vec3::new(r, g, b) * 0.5) * lighting.ambient_intensity;
        let up = (-lighting.sun_direction).try_normalize().unwrap_or(Vec3::Y).y.max(0.0);
        (even + direct * up, even + direct)
    }

    #[test]
    fn a_full_moon_rises_as_the_sun_sets_and_a_new_moon_stays_with_the_sun() {
        let mut moon = Moon::default();
        let to_sun = -Sky::sun_direction_at(18.0);
        let full = moon.to_moon(to_sun);
        assert!((full + to_sun).length() < 1e-4, "opposite the sun: {full}");
        moon.phase = 0.0;
        assert!((moon.to_moon(to_sun) - to_sun).length() < 1e-4);
        // First quarter: highest at sunset, a quarter of the sky behind.
        moon.phase = 0.25;
        let quarter = moon.to_moon(to_sun);
        assert!(quarter.y > 0.8, "{quarter}");
        // A direction of its own wins.
        moon.direction = Some(Vec3::new(0.0, -1.0, 0.0));
        assert_eq!(moon.to_moon(to_sun), Vec3::Y);
    }

    #[test]
    fn a_full_moon_lights_one_side_and_the_shade_is_darker_than_without_it() {
        let (lighting, sky) = night(1.0, Moon::default());
        let (lit, dark) = by_moonlight(&lighting, &sky).expect("a full moon high in the sky");
        assert!(lit.sun_direction.y < -0.5, "from above: {}", lit.sun_direction);
        assert_eq!(dark.sun.expect("the real sun").direction, lighting.sun_direction);
        let (before, _) = ground(&lighting, &sky);
        let (level, facing) = ground(&lit, &dark);
        assert!((1.3..1.9).contains(&(level / before)), "{level} instead of {before}");
        let shade = SkyLight::new(&lit, &dark);
        let sun = shade.sun.length();
        assert!(facing > level && sun > 0.0, "{facing} {sun}");
        assert!(
            lit.ambient_intensity < lighting.ambient_intensity * 0.5,
            "shade is darker"
        );
    }

    #[test]
    fn a_new_moon_one_that_is_down_and_one_without_light_leave_the_night_as_it_is() {
        let new = Moon {
            phase: 0.0,
            ..Moon::default()
        };
        let down = Moon {
            direction: Some(Vec3::new(0.3, 1.0, 0.0)),
            ..Moon::default()
        };
        let unlit = Moon {
            light: 0.0,
            ..Moon::default()
        };
        for moon in [new, down, unlit] {
            let (lighting, sky) = night(1.0, moon);
            assert_eq!(by_moonlight(&lighting, &sky), None, "{moon:?}");
        }
        let (lighting, mut sky) = night(12.0, Moon::default());
        assert_eq!(by_moonlight(&lighting, &sky), None, "at noon");
        let (lighting, _) = night(1.0, Moon::default());
        sky.atmosphere = false;
        assert_eq!(by_moonlight(&lighting, &sky), None, "a flat sky");
    }

    /// From minute to minute of a whole day, at every phase, neither the light
    /// jumps nor the shadows turn while there are any.
    #[test]
    fn a_day_has_no_step_in_its_light() {
        for phase in [0.3, 0.5, 0.7] {
            let moon = Moon {
                phase,
                ..Moon::default()
            };
            let mut last: Option<(Vec3, Vec3, f32)> = None;
            let steps = 24 * 60 * 4;
            for step in 0..=steps {
                let (lighting, sky) = night(step as f32 * 24.0 / steps as f32, moon);
                let (lighting, sky) = by_moonlight(&lighting, &sky).unwrap_or((lighting, sky));
                let sun = SkyLight::new(&lighting, &sky).sun;
                let now = (sun, lighting.sun_direction, lighting.ambient_intensity);
                if let Some((light, direction, even)) = last {
                    let hour = step as f32 * 24.0 / steps as f32;
                    // The sun comes up over two dozen of these steps.
                    assert!((sun - light).length() < 0.04, "at {hour}: {light} to {sun}");
                    assert!((now.2 - even).abs() < 0.02, "at {hour}: {even} to {}", now.2);
                    if light.max_element() > 1e-3 && sun.max_element() > 1e-3 {
                        let turned = direction.angle_between(now.1).to_degrees();
                        assert!(turned < 0.2, "at {hour}: the shadows turn by {turned} degrees");
                    }
                }
                last = Some(now);
            }
        }
    }
}
