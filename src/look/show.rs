//! Puts a [`LevelLook`] on the screen.
//!
//! A look writes the same settings code does (`ctx.scene3d`, `ctx.gfx`, the
//! cameras), once. [`Shown`] holds those it can write. What the game had
//! before stays known, so that the next level takes this one's look away; a
//! setting that isn't as the look wrote it was set by code, and is left.

use glam::Vec2;
#[cfg(feature = "3d")]
use glam::{Quat, Vec3};

#[cfg(feature = "3d")]
use super::{FogLook, PictureCurve, PictureLook, SkyKind, SkyLook, StyleLook, SunLook, WeatherKind, WeatherLook};
use super::{LevelLook, WholeLook};
use crate::color::Color;
use crate::ctx::Ctx;
#[cfg(feature = "3d")]
use crate::render::{Outline, Precipitation, PrecipitationKind, Retro, SceneSettings, SkyKit, Tonemap, Toon, Wind};
#[cfg(feature = "3d")]
use crate::texture::Texture;

/// What a load does with the look of the level: see
/// [`Ctx::load_scene_with`](crate::ctx::Ctx::load_scene_with).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookChange {
    /// `None` keeps the look there is.
    pub(crate) seconds: Option<f32>,
}

impl LevelLook {
    /// For [`load_scene_with`](crate::ctx::Ctx::load_scene_with): the light,
    /// the fog and the colours go over to those of the new level in this many
    /// seconds. The camera, and a sky of another kind, change at once.
    #[must_use]
    pub fn fade(seconds: f32) -> LookChange {
        LookChange { seconds: Some(seconds) }
    }

    /// For [`load_scene_with`](crate::ctx::Ctx::load_scene_with): everything
    /// keeps looking as it does, whatever the new level says.
    #[must_use]
    pub fn keep() -> LookChange {
        LookChange { seconds: None }
    }
}

/// The look on the screen.
#[derive(Default)]
pub(crate) struct ShownLook {
    /// Boxed: most games have none, and it is large.
    on: Option<Box<On>>,
    /// What the level's camera never shows past.
    pub(crate) bounds: Option<crate::camera::Rect>,
    pub(super) problems: Vec<String>,
    /// The look with the 2D light by the hour, if it has one.
    hours: Option<Box<LevelLook>>,
    #[cfg(feature = "3d")]
    pub(crate) bake: super::baked::ShownBake,
}

struct On {
    /// What the game had before.
    before: Shown,
    /// What the look comes to.
    wrote: Shown,
    fade: Option<Fade>,
}

struct Fade {
    from: Shown,
    /// What it wrote last.
    last: Shown,
    seconds: f32,
    gone: f32,
}

/// What of a look is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Show {
    /// All of it, as a level begins.
    LookAndCamera,
    /// The camera stays where it is.
    Look,
    /// The same, and what code changed since stays too: its file changed.
    Again,
}

/// Defines [`Shown`]: each setting with how it is read and written.
macro_rules! shown {
    ($c:ident, $v:ident; $($(#[$on:meta])* $name:ident: $ty:ty { $get:expr } { $set:expr })*) => {
        /// Every setting a look can change, as it is at one time.
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct Shown { $($(#[$on])* $name: $ty,)* }

        impl Shown {
            fn of($c: &Ctx) -> Self {
                Self { $($(#[$on])* $name: $get,)* }
            }

            /// Writes what differs from `now`.
            fn write(&self, now: &Self, $c: &mut Ctx) {
                $($(#[$on])* if self.$name != now.$name {
                    let $v = self.$name;
                    $set;
                })*
            }

            /// This one, but `other` where this is as `wrote`.
            fn or_where(&self, wrote: &Self, other: &Self) -> Self {
                Self { $($(#[$on])* $name: if self.$name == wrote.$name { other.$name } else { self.$name },)* }
            }

            /// From `a` (0) to `b` (1).
            fn between(a: &Self, b: &Self, t: f32) -> Self {
                Self { $($(#[$on])* $name: Blend::blend(a.$name, b.$name, t),)* }
            }
        }
    };
}

shown! { c, v;
    background: Color { c.gfx.clear_color } { c.gfx.clear_color = v }
    light_2d: Option<Color> { c.gfx.lights2d.ambient } { c.gfx.lights2d.ambient = v }
    // The zoom first: what is in the middle depends on it.
    view_2d: View2D { View2D { center: c.camera.center(), zoom: c.camera.zoom } }
        { { c.camera.zoom = v.zoom; c.camera.look_at(v.center); } }
    #[cfg(feature = "3d")]
    place: Place { Place { position: c.scene3d.camera.position, rotation: c.scene3d.camera.rotation } }
        { { c.scene3d.camera.position = v.position; c.scene3d.camera.rotation = v.rotation; } }
    #[cfg(feature = "3d")]
    view: AtOnce<f32> { AtOnce(c.scene3d.camera.fov_y) } { c.scene3d.camera.fov_y = v.0 }
    #[cfg(feature = "3d")]
    sun: Direction { Direction(c.scene3d.lighting.sun_direction) } { c.scene3d.lighting.sun_direction = v.0 }
    #[cfg(feature = "3d")]
    sun_color: Color { c.scene3d.lighting.sun_color } { c.scene3d.lighting.sun_color = v }
    #[cfg(feature = "3d")]
    sun_strength: f32 { c.scene3d.lighting.sun_intensity } { c.scene3d.lighting.sun_intensity = v }
    #[cfg(feature = "3d")]
    sun_shadows: f32 { c.scene3d.lighting.shadow_strength } { c.scene3d.lighting.shadow_strength = v }
    #[cfg(feature = "3d")]
    sun_softness: f32 { c.scene3d.lighting.shadow_sun_size_degrees } { c.scene3d.lighting.shadow_sun_size_degrees = v }
    #[cfg(feature = "3d")]
    sky_tint: f32 { c.scene3d.lighting.ambient_saturation } { c.scene3d.lighting.ambient_saturation = v }
    #[cfg(feature = "3d")]
    sky_light: f32 { c.scene3d.lighting.ambient_intensity } { c.scene3d.lighting.ambient_intensity = v }
    #[cfg(feature = "3d")]
    sky_indoors: f32 { c.scene3d.lighting.gi.sky_indoors } { c.scene3d.lighting.gi.sky_indoors = v }
    #[cfg(feature = "3d")]
    atmosphere: bool { c.scene3d.sky.atmosphere } { c.scene3d.sky.atmosphere = v }
    #[cfg(feature = "3d")]
    clouds: Option<CloudsShown> { CloudsShown::of(c.scene3d.sky.kit.as_ref()) }
        { CloudsShown::write(v, &mut c.scene3d.sky.kit) }
    #[cfg(feature = "3d")]
    haze: f32 { c.scene3d.sky.haze } { c.scene3d.sky.haze = v }
    #[cfg(feature = "3d")]
    sun_size_degrees: f32 { c.scene3d.sky.sun_size_degrees } { c.scene3d.sky.sun_size_degrees = v }
    #[cfg(feature = "3d")]
    stars: f32 { c.scene3d.sky.stars } { c.scene3d.sky.stars = v }
    #[cfg(feature = "3d")]
    moon: AtOnce<f32> { AtOnce(c.scene3d.sky.moon.phase) } { c.scene3d.sky.moon.phase = v.0 }
    #[cfg(feature = "3d")]
    moonlight: f32 { c.scene3d.sky.moon.light } { c.scene3d.sky.moon.light = v }
    #[cfg(feature = "3d")]
    night_light: Color { c.scene3d.sky.night_light } { c.scene3d.sky.night_light = v }
    #[cfg(feature = "3d")]
    land: Color { c.scene3d.sky.land_color } { c.scene3d.sky.land_color = v }
    #[cfg(feature = "3d")]
    above: Color { c.scene3d.sky.sky_color } { c.scene3d.sky.sky_color = v }
    #[cfg(feature = "3d")]
    around: Option<Color> { c.scene3d.sky.equator_color } { c.scene3d.sky.equator_color = v }
    #[cfg(feature = "3d")]
    below: Color { c.scene3d.sky.ground_color } { c.scene3d.sky.ground_color = v }
    #[cfg(feature = "3d")]
    fog: FogShown { FogShown::of(&c.scene3d.sky) } { v.write(&mut c.scene3d.sky) }
    #[cfg(feature = "3d")]
    fog_glow: f32 { c.scene3d.sky.fog_sun_glow } { c.scene3d.sky.fog_sun_glow = v }
    #[cfg(feature = "3d")]
    beams: f32 { c.scene3d.sky.light_shafts } { c.scene3d.sky.light_shafts = v }
    #[cfg(feature = "3d")]
    weather: WeatherShown { WeatherShown::of(&c.scene3d) }
        { v.write(&mut c.scene3d) }
    #[cfg(feature = "3d")]
    exposure: f32 { c.scene3d.post.exposure } { c.scene3d.post.exposure = v }
    #[cfg(feature = "3d")]
    auto_exposure: bool { c.scene3d.post.auto_exposure.enabled } { c.scene3d.post.auto_exposure.enabled = v }
    #[cfg(feature = "3d")]
    curve: AtOnce<Tonemap> { AtOnce(c.scene3d.post.tonemap) } { c.scene3d.post.tonemap = v.0 }
    #[cfg(feature = "3d")]
    glow: f32 { c.scene3d.post.bloom } { c.scene3d.post.bloom = v }
    #[cfg(feature = "3d")]
    contrast: f32 { c.scene3d.post.contrast } { c.scene3d.post.contrast = v }
    #[cfg(feature = "3d")]
    saturation: f32 { c.scene3d.post.saturation } { c.scene3d.post.saturation = v }
    #[cfg(feature = "3d")]
    temperature: f32 { c.scene3d.post.temperature } { c.scene3d.post.temperature = v }
    #[cfg(feature = "3d")]
    tint: f32 { c.scene3d.post.tint } { c.scene3d.post.tint = v }
    #[cfg(feature = "3d")]
    vignette: f32 { c.scene3d.post.vignette } { c.scene3d.post.vignette = v }
    #[cfg(feature = "3d")]
    grain: f32 { c.scene3d.post.film_grain } { c.scene3d.post.film_grain = v }
    #[cfg(feature = "3d")]
    toon: AtOnce<Option<Toon>> { AtOnce(c.scene3d.lighting.toon) } { c.scene3d.lighting.toon = v.0 }
    #[cfg(feature = "3d")]
    outline: Option<Outline> { c.scene3d.post.outline } { c.scene3d.post.outline = v }
    #[cfg(feature = "3d")]
    retro: AtOnce<Option<Retro>> { AtOnce(c.scene3d.post.retro) } { c.scene3d.post.retro = v.0 }
    #[cfg(feature = "3d")]
    colors: AtOnce<Option<Texture>> { AtOnce(c.scene3d.post.lut) } { c.scene3d.post.lut = v.0 }
}

/// What a fade shows between two values.
trait Blend: Copy {
    fn blend(a: Self, b: Self, t: f32) -> Self;
}

impl Blend for f32 {
    fn blend(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }
}

impl Blend for bool {
    fn blend(_: bool, b: bool, _: f32) -> bool {
        b
    }
}

impl Blend for Color {
    fn blend(a: Color, b: Color, t: f32) -> Color {
        a.lerp(b, t)
    }
}

#[cfg(feature = "3d")]
impl Blend for Option<Outline> {
    fn blend(a: Self, b: Self, t: f32) -> Self {
        Outline::between(a, b, t)
    }
}

impl Blend for Option<Color> {
    fn blend(a: Self, b: Self, t: f32) -> Self {
        match (a, b) {
            (Some(a), Some(b)) => Some(a.lerp(b, t)),
            _ => b,
        }
    }
}

/// The 2D camera.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View2D {
    center: Vec2,
    zoom: f32,
}

impl Blend for View2D {
    fn blend(_: Self, b: Self, _: f32) -> Self {
        b
    }
}

#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    position: Vec3,
    rotation: Quat,
}

#[cfg(feature = "3d")]
impl Blend for Place {
    fn blend(_: Self, b: Self, _: f32) -> Self {
        b
    }
}

/// Something with nothing between two values.
#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct AtOnce<T>(T);

#[cfg(feature = "3d")]
impl<T: Copy> Blend for AtOnce<T> {
    fn blend(_: Self, b: Self, _: f32) -> Self {
        b
    }
}

/// The way the sunlight goes: it turns instead of growing shorter.
#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Direction(Vec3);

#[cfg(feature = "3d")]
impl Blend for Direction {
    fn blend(a: Self, b: Self, t: f32) -> Self {
        let (Some(from), Some(to)) = (a.0.try_normalize(), b.0.try_normalize()) else {
            return b;
        };
        Self(Quat::IDENTITY.slerp(Quat::from_rotation_arc(from, to), t) * from)
    }
}

/// What a look sets of a sky with clouds. How finely they are drawn is the
/// quality settings'.
#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct CloudsShown {
    cover: f32,
    height: f32,
    wind: Vec2,
}

#[cfg(feature = "3d")]
impl CloudsShown {
    fn of(kit: Option<&SkyKit>) -> Option<Self> {
        kit.map(|kit| Self {
            cover: kit.clouds.coverage,
            height: kit.clouds.kind,
            wind: kit.clouds.wind,
        })
    }

    fn write(this: Option<Self>, kit: &mut Option<SkyKit>) {
        let Some(this) = this else {
            *kit = None;
            return;
        };
        let kit = kit.get_or_insert_default();
        kit.clouds.coverage = this.cover;
        kit.clouds.kind = this.height;
        kit.clouds.wind = this.wind;
    }
}

#[cfg(feature = "3d")]
impl Blend for Option<CloudsShown> {
    fn blend(a: Self, b: Self, t: f32) -> Self {
        // A sky without clouds is one with none yet.
        let clear = |like: CloudsShown| CloudsShown { cover: 0.0, ..like };
        let (a, b) = match (a, b) {
            (None, None) => return None,
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, clear(a)),
            (None, Some(b)) => (clear(b), b),
        };
        Some(CloudsShown {
            cover: f32::blend(a.cover, b.cover, t),
            height: f32::blend(a.height, b.height, t),
            // Clouds drift by the wind and the time: another wind jumps.
            wind: b.wind,
        })
    }
}

/// Fog, blended as a whole: where there was none, its height and colour
/// don't matter.
#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct FogShown {
    density: f32,
    height: f32,
    falloff: f32,
    start: f32,
    end: f32,
    color: Color,
}

#[cfg(feature = "3d")]
impl FogShown {
    fn of(sky: &crate::render::Sky) -> Self {
        Self {
            density: sky.fog_density,
            height: sky.fog_height,
            falloff: sky.fog_falloff,
            start: sky.fog_start,
            end: sky.fog_end,
            color: sky.fog_color,
        }
    }

    fn write(self, sky: &mut crate::render::Sky) {
        sky.fog_density = self.density;
        sky.fog_height = self.height;
        sky.fog_falloff = self.falloff;
        sky.fog_start = self.start;
        sky.fog_end = self.end;
        sky.fog_color = self.color;
    }

    fn far(&self) -> bool {
        self.end > self.start
    }

    /// This one, shaped like `other` where it has no fog.
    fn shaped(mut self, other: &Self) -> Self {
        if self.density <= 0.0 {
            (self.height, self.falloff) = (other.height, other.falloff);
            if !self.far() {
                self.color = other.color;
            }
        }
        if !self.far() && other.far() {
            // So far away that it hides nothing yet.
            (self.start, self.end) = (other.end, other.end * 8.0);
        }
        self
    }
}

#[cfg(feature = "3d")]
impl Blend for FogShown {
    fn blend(a: Self, b: Self, t: f32) -> Self {
        let (a, b) = (a.shaped(&b), b.shaped(&a));
        let mix = |a: f32, b: f32| f32::blend(a, b, t);
        Self {
            density: mix(a.density, b.density),
            height: mix(a.height, b.height),
            falloff: mix(a.falloff, b.falloff),
            start: mix(a.start, b.start),
            end: mix(a.end, b.end),
            color: a.color.lerp(b.color, t),
        }
    }
}

#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
struct WeatherShown {
    kind: WeatherKind,
    strength: f32,
    wind: Vec2,
    gusts: f32,
}

#[cfg(feature = "3d")]
impl WeatherShown {
    fn of(scene: &SceneSettings) -> Self {
        let gusts = scene.wind.gusts;
        scene.precipitation.as_ref().map_or(
            Self {
                kind: WeatherKind::Dry,
                strength: 1.0,
                wind: scene.wind.velocity,
                gusts,
            },
            |p| Self {
                kind: match p.kind {
                    PrecipitationKind::Snow => WeatherKind::Snow,
                    _ => WeatherKind::Rain,
                },
                strength: p.intensity,
                wind: p.wind,
                gusts,
            },
        )
    }

    fn write(self, scene: &mut SceneSettings) {
        scene.wind = Wind::new(self.wind).with_gusts(self.gusts);
        let falls = &mut scene.precipitation;
        let (fresh, kind) = match self.kind {
            WeatherKind::Dry => {
                *falls = None;
                return;
            }
            WeatherKind::Rain => (Precipitation::rain(), PrecipitationKind::Rain),
            WeatherKind::Snow => (Precipitation::snow(), PrecipitationKind::Snow),
        };
        // What else code gave it (a roof, a map) stays.
        let falls = match falls {
            Some(p) if p.kind == kind => p,
            _ => falls.insert(fresh),
        };
        falls.intensity = self.strength;
        falls.wind = self.wind;
    }

    /// How hard it falls, how wet the ground is and how much snow lies when
    /// it has been like this for a while.
    fn settled(self) -> [f32; 3] {
        let ground = if self.strength > 0.0 { 1.0 } else { 0.0 };
        match self.kind {
            WeatherKind::Dry => [0.0; 3],
            WeatherKind::Rain => [self.strength, ground, 0.0],
            WeatherKind::Snow => [self.strength, 0.0, ground],
        }
    }
}

#[cfg(feature = "3d")]
impl Blend for WeatherShown {
    fn blend(a: Self, b: Self, t: f32) -> Self {
        if a.kind == b.kind {
            return Self {
                kind: b.kind,
                strength: f32::blend(a.strength, b.strength, t),
                wind: a.wind.lerp(b.wind, t),
                gusts: f32::blend(a.gusts, b.gusts, t),
            };
        }
        if a.kind == WeatherKind::Dry {
            return Self {
                strength: b.strength * t,
                ..b
            };
        }
        if b.kind == WeatherKind::Dry {
            return Self {
                strength: a.strength * (1.0 - t),
                ..a
            };
        }
        // One stops, then the other begins.
        let (falls, much) = if t < 0.5 {
            (a, 1.0 - 2.0 * t)
        } else {
            (b, 2.0 * t - 1.0)
        };
        Self {
            strength: falls.strength * much,
            ..falls
        }
    }
}

impl Shown {
    /// This one with what `look` says.
    #[cfg_attr(not(feature = "3d"), allow(unused_variables, clippy::ptr_arg))]
    fn with(mut self, look: &LevelLook, c: &mut Ctx, problems: &mut Vec<String>) -> Self {
        fn set<T: Copy>(place: &mut T, said: Option<T>) {
            if let Some(said) = said {
                *place = said;
            }
        }
        set(&mut self.background, look.background);
        let light = look.light_2d_at(c.hour_of_day());
        if light.is_some() {
            self.light_2d = light;
        }
        set(&mut self.view_2d.center, look.camera_2d.center);
        if let Some(zoom) = look.camera_2d.zoom.filter(|z| *z > 0.0) {
            self.view_2d.zoom = zoom * c.camera.whole_zoom();
        }
        #[cfg(feature = "3d")]
        self.with_3d(look, c, problems);
        self
    }

    /// `said`, which this shows, with what it leaves out.
    #[cfg_attr(not(feature = "3d"), allow(unused_mut))]
    fn filled(&self, mut said: LevelLook) -> LevelLook {
        #[cfg(feature = "3d")]
        self.fill_3d(&mut said);
        LevelLook {
            background: Some(self.background),
            // By the hour it is another every moment.
            light_2d: if said.hours_2d.is_empty() {
                self.light_2d
            } else {
                said.light_2d
            },
            ..said
        }
    }

    #[cfg(feature = "3d")]
    fn fill_3d(&self, look: &mut LevelLook) {
        let (height, turn) = sun_angles(self.sun.0);
        look.sun = SunLook {
            // Worked out from a direction these are never quite round.
            height: look.sun.height.or(Some(height)),
            turn: look.sun.turn.or(Some(turn)),
            color: Some(self.sun_color),
            strength: Some(self.sun_strength),
            shadows: Some(self.sun_shadows),
            softness_degrees: Some(self.sun_softness),
        };
        let clouds = self.clouds.or(CloudsShown::of(Some(&SkyKit::default())));
        let sky = &look.sky;
        look.sky = SkyLook {
            kind: Some(match (self.atmosphere, self.clouds) {
                (false, _) => SkyKind::Flat,
                (true, None) => SkyKind::Clear,
                (true, Some(_)) => SkyKind::Clouds,
            }),
            light: Some(self.sky_light),
            light_tint: Some(self.sky_tint),
            indoors: Some(self.sky_indoors),
            haze: Some(self.haze),
            sun_size_degrees: Some(self.sun_size_degrees),
            stars: Some(self.stars),
            moon: Some(self.moon.0),
            moonlight: Some(self.moonlight),
            night_light: Some(self.night_light),
            land: Some(self.land),
            // Said for a sky without clouds they aren't in `self`.
            clouds: sky.clouds.or(clouds.map(|c| c.cover)),
            cloud_height: sky.cloud_height.or(clouds.map(|c| c.height)),
            cloud_wind: sky.cloud_wind.or(clouds.map(|c| c.wind)),
            above: Some(self.above),
            around: self.around,
            below: Some(self.below),
        };
        look.fog = FogLook {
            density: Some(self.fog.density),
            height: Some(self.fog.height),
            falloff: Some(self.fog.falloff),
            start: Some(self.fog.start),
            end: Some(self.fog.end),
            color: Some(self.fog.color),
            sun_glow: Some(self.fog_glow),
            beams: Some(self.beams),
        };
        look.weather = WeatherLook {
            kind: Some(self.weather.kind),
            strength: Some(self.weather.strength),
            wind: Some(self.weather.wind),
            gusts: Some(self.weather.gusts),
        };
        look.picture = PictureLook {
            exposure: Some(self.exposure),
            auto_exposure: Some(self.auto_exposure),
            curve: Some(match self.curve.0 {
                Tonemap::Aces => PictureCurve::Aces,
                Tonemap::AgX => PictureCurve::Agx,
                Tonemap::Neutral => PictureCurve::Neutral,
                Tonemap::HuePreserving => PictureCurve::HuePreserving,
                // `Tonemap::None`.
                _ => PictureCurve::None,
            }),
            glow: Some(self.glow),
            contrast: Some(self.contrast),
            saturation: Some(self.saturation),
            temperature: Some(self.temperature),
            tint: Some(self.tint),
            vignette: Some(self.vignette),
            grain: Some(self.grain),
            colors: look.picture.colors.take(),
        };
        let toon = self.toon.0.unwrap_or(Toon::OFF);
        let line = self.outline.unwrap_or(Outline::new(Outline::default().color, 0.0));
        let retro = self.retro.0.unwrap_or(Retro::lines(0));
        look.style = StyleLook {
            light_steps: Some(toon.steps),
            rim: look.style.rim.or(Some(toon.rim)),
            outline: Some(line.width),
            outline_color: look.style.outline_color.or(Some(line.color)),
            pixel_lines: Some(retro.lines),
            pixel_colors: look.style.pixel_colors.or(Some(retro.colors)),
            dither: look.style.dither.or(Some(retro.dither)),
            wobble: look.style.wobble.or(Some(retro.wobble)),
        };
    }

    #[cfg(feature = "3d")]
    fn with_3d(&mut self, look: &LevelLook, c: &mut Ctx, problems: &mut Vec<String>) {
        fn set<T: Copy>(place: &mut T, said: Option<T>) {
            if let Some(said) = said {
                *place = said;
            }
        }
        let LevelLook {
            sun,
            sky,
            fog,
            weather,
            picture,
            style,
            camera,
            ..
        } = look;
        set(&mut self.place.position, camera.position);
        if let Some(at) = camera.look_at {
            self.place.rotation = crate::three::look_rotation(at - self.place.position);
        }
        set(&mut self.view.0, camera.view.map(f32::to_radians));

        if sun.height.is_some() || sun.turn.is_some() {
            let (height, turn) = sun_angles(self.sun.0);
            self.sun.0 = sun_direction(sun.height.unwrap_or(height), sun.turn.unwrap_or(turn));
        }
        set(&mut self.sun_color, sun.color);
        set(&mut self.sun_strength, sun.strength);
        set(&mut self.sun_shadows, sun.shadows);
        set(&mut self.sun_softness, sun.softness_degrees);

        set(&mut self.sky_light, sky.light);
        set(&mut self.sky_tint, sky.light_tint);
        set(&mut self.sky_indoors, sky.indoors);
        set(&mut self.haze, sky.haze);
        set(&mut self.sun_size_degrees, sky.sun_size_degrees);
        set(&mut self.stars, sky.stars);
        set(&mut self.moon.0, sky.moon);
        set(&mut self.moonlight, sky.moonlight);
        set(&mut self.night_light, sky.night_light);
        set(&mut self.land, sky.land);
        set(&mut self.above, sky.above);
        set(&mut self.below, sky.below);
        if sky.around.is_some() {
            self.around = sky.around;
        }
        if let Some(kind) = sky.kind {
            self.atmosphere = kind != SkyKind::Flat;
            self.clouds = match kind {
                SkyKind::Clouds => self.clouds.or(CloudsShown::of(Some(&SkyKit::default()))),
                _ => None,
            };
        }
        if let Some(clouds) = &mut self.clouds {
            set(&mut clouds.cover, sky.clouds);
            set(&mut clouds.height, sky.cloud_height);
            set(&mut clouds.wind, sky.cloud_wind);
        }

        set(&mut self.fog.density, fog.density);
        set(&mut self.fog.height, fog.height);
        set(&mut self.fog.falloff, fog.falloff);
        set(&mut self.fog.start, fog.start);
        set(&mut self.fog.end, fog.end);
        set(&mut self.fog.color, fog.color);
        set(&mut self.fog_glow, fog.sun_glow);
        set(&mut self.beams, fog.beams);

        set(&mut self.weather.kind, weather.kind);
        set(&mut self.weather.strength, weather.strength);
        set(&mut self.weather.wind, weather.wind);
        set(&mut self.weather.gusts, weather.gusts);

        set(&mut self.exposure, picture.exposure);
        set(&mut self.auto_exposure, picture.auto_exposure);
        set(&mut self.glow, picture.glow);
        set(&mut self.contrast, picture.contrast);
        set(&mut self.saturation, picture.saturation);
        set(&mut self.temperature, picture.temperature);
        set(&mut self.tint, picture.tint);
        set(&mut self.vignette, picture.vignette);
        set(&mut self.grain, picture.grain);
        if let Some(curve) = picture.curve {
            self.curve.0 = match curve {
                PictureCurve::Aces => Tonemap::Aces,
                PictureCurve::Agx => Tonemap::AgX,
                PictureCurve::Neutral => Tonemap::Neutral,
                PictureCurve::HuePreserving => Tonemap::HuePreserving,
                PictureCurve::None => Tonemap::None,
            };
        }
        if let Some(steps) = style.light_steps {
            self.toon.0 = (steps > 1).then(|| {
                let mut toon = self.toon.0.unwrap_or_default();
                toon.steps = steps;
                toon
            });
        }
        if let Some(toon) = &mut self.toon.0 {
            set(&mut toon.rim, style.rim);
        }
        if let Some(width) = style.outline {
            self.outline = (width > 0.0).then(|| {
                let mut line = self.outline.unwrap_or_default();
                line.width = width;
                line
            });
        }
        if let Some(line) = &mut self.outline {
            set(&mut line.color, style.outline_color);
        }
        if let Some(lines) = style.pixel_lines {
            self.retro.0 = (lines > 0).then(|| {
                let mut retro = self.retro.0.unwrap_or_default();
                retro.lines = lines;
                retro
            });
        }
        if let Some(retro) = &mut self.retro.0 {
            set(&mut retro.colors, style.pixel_colors);
            set(&mut retro.dither, style.dither);
            set(&mut retro.wobble, style.wobble);
        }
        if let Some(name) = &picture.colors {
            match c.gfx.try_load_texture(name) {
                Ok(table) => self.colors.0 = Some(table),
                Err(e) => problems.push(format!("\"colors\": {e}")),
            }
        }
    }
}

/// How high the sun stands and which way, in degrees, for light that goes
/// this way.
#[cfg(feature = "3d")]
fn sun_angles(direction: Vec3) -> (f32, f32) {
    let sun = -direction.try_normalize().unwrap_or(Vec3::NEG_Y);
    let turn = sun.x.atan2(-sun.z).to_degrees();
    (sun.y.clamp(-1.0, 1.0).asin().to_degrees(), turn.rem_euclid(360.0))
}

/// The other way round.
#[cfg(feature = "3d")]
fn sun_direction(height: f32, turn: f32) -> Vec3 {
    let (up, flat) = height.to_radians().sin_cos();
    let (x, z) = turn.to_radians().sin_cos();
    -Vec3::new(x * flat, up, -z * flat)
}

/// # Looks
impl Ctx {
    /// Shows `look` now, without loading a level: the evening
    /// ([`Look::Evening`](crate::look::Look)), or a [`LevelLook`] of your
    /// own, such as a storm that comes up. The light, the fog and the colours go there in `seconds`; 0
    /// is at once. The camera stays where it is.
    ///
    /// It takes the place of the level's own look, and is saved with the
    /// world.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.show_look(Look::Evening, 20.0);
    /// # }
    /// ```
    pub fn show_look(&mut self, look: impl Into<LevelLook>, seconds: f32) {
        self.world.insert_resource::<LevelLook>(look.into());
        self.change_look(seconds, Show::Look);
    }

    /// `look` with every setting it leaves out as it would be shown: as the
    /// look it is [based on](LevelLook::based_on) has it, else as the game
    /// had it before the look on the screen. For tools that show all of a
    /// look. Where the camera starts, and a colour of the sky the engine
    /// works out itself, stay left out.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let evening = ctx.fill_look(&LevelLook::based_on("look:evening"));
    /// assert_eq!(evening.sun.height, Some(7.0));
    /// # }
    /// ```
    #[must_use]
    pub fn fill_look(&mut self, look: &LevelLook) -> LevelLook {
        let mut said = self.whole_look(look.clone()).look;
        let now = Shown::of(self);
        let before = self.look.on.as_ref().map_or(now, |on| {
            let wrote = on.fade.as_ref().map_or(on.wrote, |f| f.last);
            now.or_where(&wrote, &on.before)
        });
        // Its file isn't needed for this.
        let colors = said.picture.colors.take();
        let shown = before.with(&said, self, &mut Vec::new());
        said.picture.colors = colors;
        shown.filled(said)
    }

    /// What is wrong in the look on the screen: a look file it is based on
    /// that is missing, a key no look has. None of it stops a level.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// for problem in ctx.look_problems() {
    ///     eprintln!("look: {problem}");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn look_problems(&self) -> &[String] {
        &self.look.problems
    }

    /// Goes over to the [`LevelLook`] of the world, or to what the game had
    /// before if it has none.
    pub(crate) fn change_look(&mut self, seconds: f32, show: Show) {
        let camera = show == Show::LookAndCamera;
        let said = self.world.get_resource::<LevelLook>().cloned();
        if said.is_none() && self.look.on.is_none() {
            return;
        }
        let mut whole = said.map(|look| self.whole_look(look)).unwrap_or_default();
        if !camera {
            whole.look.camera = Default::default();
            whole.look.camera_2d.center = None;
            whole.look.camera_2d.zoom = None;
        }
        let now = Shown::of(self);
        let (wrote, before) = match &self.look.on {
            Some(on) => {
                let wrote = on.fade.as_ref().map_or(on.wrote, |f| f.last);
                (wrote, now.or_where(&wrote, &on.before))
            }
            None => (now, now),
        };
        let mut to = before.with(&whole.look, self, &mut whole.problems);
        if !camera {
            to.view_2d = now.view_2d;
            #[cfg(feature = "3d")]
            {
                to.place = now.place;
                to.view = now.view;
            }
        }
        if show == Show::Again {
            to = now.or_where(&wrote, &to);
        }
        self.look.bounds = whole.look.camera_2d.bounds;
        self.look.hours = (!whole.look.hours_2d.is_empty()).then(|| {
            Box::new(LevelLook {
                light_2d: whole.look.light_2d,
                hours_2d: std::mem::take(&mut whole.look.hours_2d),
                ..LevelLook::default()
            })
        });
        #[cfg(feature = "3d")]
        {
            let baked = whole.look.baked.take();
            whole.files.extend(baked.clone());
            self.look.bake.want(baked, whole.look.baked_on);
        }
        self.keep_look_files(whole);
        let mut on = On {
            before,
            wrote: to,
            fade: None,
        };
        if seconds > 0.0 {
            on.fade = Some(Fade {
                from: now,
                last: now,
                seconds,
                gone: 0.0,
            });
            self.look.on = Some(Box::new(on));
            self.fade_look(0.0);
            return;
        }
        to.write(&now, self);
        #[cfg(feature = "3d")]
        if to.weather != now.weather {
            // As if it had been like this for a while.
            let weather = &mut self.scene3d.weather;
            [weather.intensity, weather.wetness, weather.snow_cover] = to.weather.settled();
        }
        let gone = self.world.get_resource::<LevelLook>().is_none();
        self.look.on = (!gone).then(|| Box::new(on));
    }

    /// The hour the 2D light is that of: noon without a clock.
    fn hour_of_day(&self) -> f32 {
        let clock = self.world.get_resource::<crate::day::DayClock>();
        clock.map_or(12.0, |clock| clock.hour as f32)
    }

    /// Has the 2D light be that of the hour, unless code set another.
    pub(crate) fn follow_hours(&mut self) {
        let hour = self.hour_of_day();
        let Some(light) = self.look.hours.as_ref().map(|look| look.light_2d_at(hour)) else {
            return;
        };
        let Some(on) = &mut self.look.on else { return };
        let was = std::mem::replace(&mut on.wrote.light_2d, light);
        // A fade goes there by itself.
        if on.fade.is_none() && self.gfx.lights2d.ambient == was {
            self.gfx.lights2d.ambient = light;
        }
    }

    /// Goes on with a fade.
    pub(crate) fn fade_look(&mut self, dt: f32) {
        let Some(mut on) = self.look.on.take_if(|on| on.fade.is_some()) else {
            return;
        };
        let Some(mut fade) = on.fade.take() else { return };
        fade.gone += dt;
        let t = (fade.gone / fade.seconds).clamp(0.0, 1.0);
        let now = Shown::of(self);
        let next = if t < 1.0 {
            // Slow at both ends.
            Shown::between(&fade.from, &on.wrote, t * t * (3.0 - 2.0 * t))
        } else {
            on.wrote
        };
        // What isn't as the fade left it was set by code since, and stays.
        now.or_where(&fade.last, &next).write(&now, self);
        #[cfg(feature = "3d")]
        if on.wrote.weather != fade.from.weather {
            // The ground dries or gets wet as fast as the light changes.
            let settled = on.wrote.weather.settled();
            let share = if t < 1.0 {
                dt / (fade.seconds - fade.gone + dt)
            } else {
                1.0
            };
            let weather = &mut self.scene3d.weather;
            weather.wetness += (settled[1] - weather.wetness) * share;
            weather.snow_cover += (settled[2] - weather.snow_cover) * share;
            if t >= 1.0 {
                weather.intensity = settled[0];
            }
        }
        if t < 1.0 {
            fade.last = next;
            on.fade = Some(fade);
        } else if self.world.get_resource::<LevelLook>().is_none() {
            return; // the last look is gone
        }
        self.look.on = Some(on);
    }

    /// Reads the look again when one of its files changed.
    pub(crate) fn reload_look(&mut self) {
        self.change_look(0.0, Show::Again);
    }

    fn whole_look(&self, look: LevelLook) -> WholeLook {
        super::whole(look, &|name| self.gfx.asset_sources.find(name)?.into_text(name))
    }

    fn keep_look_files(&mut self, whole: WholeLook) {
        for problem in &whole.problems {
            ponko_base::say!(Warn, "the level's look: {problem}");
        }
        let places = whole.files.iter().filter_map(|name| self.gfx.place_of(name)).collect();
        self.gfx
            .watcher
            .watch_files("LevelLook", places, crate::hot_reload::Asset::Look);
        self.look.problems = whole.problems;
    }
}
