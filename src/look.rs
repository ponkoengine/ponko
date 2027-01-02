//! A level's look ([`LevelLook`]): its sun, sky, fog, weather, picture and
//! start camera, saved with the level as a reflected resource. This is what
//! it can say, the looks it can be [based on](LevelLook::based_on), and the
//! reading of a look file. [`Ctx::show_look`](crate::ctx::Ctx::show_look) puts it on the screen.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::look::{LevelLook, Look};
//!
//! fn setup(ctx: &mut Ctx) {
//!     ctx.show_look(Look::Evening, 0.0);
//! }
//!
//! fn storm(ctx: &mut Ctx) {
//!     let mut storm = LevelLook::based_on("overcast");
//!     storm.picture.exposure = Some(0.7);
//!     ctx.show_look(storm, 20.0); // it comes up in 20 seconds
//! }
//! ```
//!
//! See [The look of a level](https://ponko.dev/guide/looks.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::camera::Rect;
use crate::color::Color;
use crate::error::{Error, ErrorKind};
use crate::material_file::hex;
use crate::project::QualityLevel;
use crate::reflect::parts::Part;
use crate::reflect::{Form, schema_item};

#[cfg(feature = "3d")]
pub(crate) mod baked;
pub(crate) mod show;
#[cfg(feature = "3d")]
#[doc(hidden)]
pub use baked::{bake_file, light_mark};
pub use show::LookChange;

/// What a file says first, to be known as a look.
pub(crate) const FORMAT: &str = "ponko-look";
const VERSION: u64 = 1;

::inventory::submit! { Part::File(|| schema_item(FORMAT, None, Some(Form::of::<LevelLook>()))) }
// How a level looks is each player's own: one may fade to another.
::inventory::submit! { Part::Unhashed(std::any::type_name::<LevelLook>) }

/// How many looks may be based on each other in a row.
const MAX_BASES: usize = 16;

/// The looks that need no file.
const READY: [(&str, &str); 8] = [
    ("look:sunny_day", include_str!("look/sunny_day.json")),
    ("look:morning", include_str!("look/morning.json")),
    ("look:evening", include_str!("look/evening.json")),
    ("look:night", include_str!("look/night.json")),
    ("look:overcast", include_str!("look/overcast.json")),
    ("look:indoors", include_str!("look/indoors.json")),
    ("look:studio", include_str!("look/studio.json")),
    ("look:flat", include_str!("look/flat.json")),
];

/// A whole look in a word: sun, sky, fog and picture with values that fit
/// each other.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// ctx.show_look(Look::Evening, 0.0); // now; or in so many seconds
/// # }
/// ```
///
/// To change something, start a [`LevelLook`] from it:
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let mut look = LevelLook::from(Look::Evening);
/// look.sun.turn = Some(250.0);
/// look.fog.density = Some(0.01);
/// ctx.show_look(look, 0.0);
/// # }
/// ```
///
/// A look never makes the game slower: how fine shadows and clouds are
/// drawn is up to the player's
/// [quality settings](crate::render::GraphicsQuality).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Look {
    /// A clear day with a high sun: `look:sunny_day`. What a new 3D project
    /// starts with.
    SunnyDay,
    /// A low sun in thin mist: `look:morning`.
    Morning,
    /// Warm light just above the horizon and long shadows: `look:evening`.
    Evening,
    /// Dark blue under stars, light enough to play in: `look:night`.
    Night,
    /// Clouds everywhere, soft grey light and hardly a shadow:
    /// `look:overcast`.
    Overcast,
    /// No sun and hardly any light from anywhere, for rooms that lamps
    /// light: `look:indoors`.
    Indoors,
    /// Even light in front of a plain grey wall, to look at one model:
    /// `look:studio`.
    Studio,
    /// Every colour exactly as it was chosen: no sun, no shadows, nothing
    /// done to the picture. For 3D things in a 2D game: `look:flat`.
    Flat,
}

impl Look {
    /// Every look.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// assert!(LevelLook::ready().eq(Look::ALL.map(Look::name)));
    /// ```
    pub const ALL: [Self; 8] = [
        Self::SunnyDay,
        Self::Morning,
        Self::Evening,
        Self::Night,
        Self::Overcast,
        Self::Indoors,
        Self::Studio,
        Self::Flat,
    ];

    /// The name a level says it by.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(Look::SunnyDay.name(), "look:sunny_day");
    /// ```
    #[must_use]
    pub const fn name(self) -> &'static str {
        READY[self as usize].0
    }
}

impl From<Look> for LevelLook {
    fn from(look: Look) -> Self {
        Self::based_on(look.name())
    }
}

/// Defines parts of a look: every field an [`Option`] that a file leaves out
/// when it is `None`, and `over`, which fills those from another.
macro_rules! part {
    ($($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $field:ident: $ty:ty,)* })*) => { $(
        $(#[$about])*
        #[derive(ponko_macros::Describe, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        #[non_exhaustive]
        pub struct $name {
            $($(#[$note])* #[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<$ty>,)*
        }

        impl $name {
            fn over(self, base: Self) -> Self {
                Self { $($field: self.$field.or(base.$field),)* }
            }
        }
    )* };
}

part! {
    /// The sun of a [`LevelLook`].
    SunLook {
        /// How high the sun stands. Below 0 it is night.
        #[field(range = -90.0..=90.0, unit = "°")]
        height: f32,
        /// Which way the sun stands: 0 is -Z, where a new camera looks, 90 is
        /// +X, to its right.
        #[field(range = 0.0..=360.0, unit = "°")]
        turn: f32,
        /// The colour of the sunlight. A low sun gets redder by itself.
        #[serde(with = "hex")]
        color: Color,
        /// How bright the sun is; 3 for a clear day.
        #[field(range = 0.0..=10.0)]
        strength: f32,
        /// How dark the sun's shadows are; 0 for none.
        #[field(limit = 0.0..=1.0)]
        shadows: f32,
        /// How large the sun is for its shadows: a larger one has softer
        /// edges. The real one is 0.53; clouds make it 4 or more.
        #[field(range = 0.0..=10.0, unit = "°")]
        softness_degrees: f32,
    }

    /// The sky of a [`LevelLook`], and the light that comes from it.
    SkyLook {
        /// What kind of sky it is.
        kind: SkyKind,
        /// How bright the light from the sky is, which reaches the shadows
        /// too; 1 is as bright as the sky makes it.
        #[field(range = 0.0..=5.0)]
        light: f32,
        /// How much of the sky's colour is in that light: 0 is grey, 1 as
        /// blue as real shade is, which looks navy in a picture.
        #[field(limit = 0.0..=1.0)]
        light_tint: f32,
        /// How much of that light is in rooms the sky doesn't shine into: 0
        /// leaves them as dark as they are, 1 lights them as it does the
        /// shade outdoors. Counts where bounced light is on (from the high
        /// graphics quality up); without it, all of the light is everywhere.
        #[field(limit = 0.0..=1.0)]
        indoors: f32,
        /// Dust and water in the air: more is paler, with redder sunsets.
        #[field(range = 0.0..=5.0)]
        haze: f32,
        /// How large the sun is in the sky; the real one is 0.5.
        #[field(range = 0.0..=10.0, unit = "°")]
        sun_size_degrees: f32,
        /// How bright the stars are at night.
        #[field(range = 0.0..=3.0)]
        stars: f32,
        /// The light at night: moon and stars.
        #[serde(with = "hex")]
        night_light: Color,
        /// The moon, from new (0) over full (0.5) to new (1). It stands
        /// opposite the sun when full, and with it when new.
        #[field(limit = 0.0..=1.0)]
        moon: f32,
        /// How much light the moon gives at night, with shadows: 0 none, 1 a
        /// natural night, more a brighter one.
        #[field(range = 0.0..=3.0)]
        moonlight: f32,
        /// The land past the end of the level, up to the horizon: with the
        /// colour of the ground, the level seems to go on.
        #[serde(with = "hex")]
        land: Color,
        /// `clouds` only: how much of the sky they cover.
        #[field(limit = 0.0..=1.0)]
        clouds: f32,
        /// `clouds` only: from flat layers (0) to towers (1).
        #[field(limit = 0.0..=1.0)]
        cloud_height: f32,
        /// `clouds` only: how fast they drift along x and z.
        #[field(range = -50.0..=50.0, unit = "m/s")]
        cloud_wind: Vec2,
        /// `flat` only: the light from above.
        #[serde(with = "hex")]
        above: Color,
        /// `flat` only: the light from the sides.
        #[serde(with = "hex")]
        around: Color,
        /// `flat` only: the light from the ground.
        #[serde(with = "hex")]
        below: Color,
    }

    /// The fog of a [`LevelLook`]: one that lies on the ground, by its
    /// density, and one that hides what is far away, from `start` to `end`.
    FogLook {
        /// How thick the fog on the ground is: 0.002 hazes what is far, 0.05
        /// is thick.
        #[field(range = 0.0..=0.1)]
        density: f32,
        /// Up to where it is thickest.
        #[field(unit = "m")]
        height: f32,
        /// How far up from there it thins out.
        #[field(range = 0.0..=200.0, unit = "m")]
        falloff: f32,
        /// Closer than this nothing is hidden by the distance.
        #[field(range = 0.0..=1000.0, unit = "m")]
        start: f32,
        /// From here on everything is.
        #[field(range = 0.0..=1000.0, unit = "m")]
        end: f32,
        /// Under a `flat` sky: its colour. Else it is that of the sky.
        #[serde(with = "hex")]
        color: Color,
        /// How much it glows towards the sun; 0.1 is a soft glow.
        #[field(range = 0.0..=1.0)]
        sun_glow: f32,
        /// How much of that glow shadows cut out: beams between the trees.
        #[field(limit = 0.0..=1.0)]
        beams: f32,
    }

    /// The weather of a [`LevelLook`].
    WeatherLook {
        /// What falls.
        kind: WeatherKind,
        /// How hard it falls.
        #[field(limit = 0.0..=1.0)]
        strength: f32,
        /// The wind across the ground, along x and z: it drives the rain and
        /// bends the grass. 2 is a breeze, 15 a storm.
        #[field(range = -20.0..=20.0, unit = "m/s")]
        wind: Vec2,
        /// How uneven the wind is: 0 blows steadily, 1 in gusts that run
        /// over the grass.
        #[field(limit = 0.0..=1.0)]
        gusts: f32,
    }

    /// The picture of a [`LevelLook`]: what happens to the image last, as a
    /// photographer would.
    PictureLook {
        /// Brighter or darker: each step up doubles the light.
        #[field(range = -4.0..=4.0)]
        exposure: f32,
        /// Whether the eye gets used to the dark and to bright light.
        auto_exposure: bool,
        /// How bright light is turned into the colours of a screen.
        curve: PictureCurve,
        /// How much bright things glow into their surroundings.
        #[field(limit = 0.0..=1.0)]
        glow: f32,
        /// 1 is as it was.
        #[field(range = 0.0..=2.0)]
        contrast: f32,
        /// How strong colours are: 0 is grey, 1 is as it was.
        #[field(range = 0.0..=2.0)]
        saturation: f32,
        /// Colder (below 0) or warmer.
        #[field(range = -1.0..=1.0)]
        temperature: f32,
        /// Greener (below 0) or pinker.
        #[field(range = -1.0..=1.0)]
        tint: f32,
        /// How much darker the corners are.
        #[field(limit = 0.0..=1.0)]
        vignette: f32,
        /// Noise as on film.
        #[field(limit = 0.0..=1.0)]
        grain: f32,
        /// A colour table (a LUT image), as graded in a photo program.
        #[field(asset = "image")]
        colors: String,
    }

    /// A drawn or an old-fashioned style for the 3D picture of a
    /// [`LevelLook`], instead of a realistic one.
    StyleLook {
        /// Light in this many steps, as in a drawn film: 2 or 3. 0 is smooth
        /// light, as in reality.
        #[field(limit = 0.0..=8.0)]
        light_steps: u32,
        /// How bright the rim is that lights things from behind. Only with
        /// `light_steps`.
        #[field(limit = 0.0..=1.0)]
        rim: f32,
        /// How wide the lines round everything are; 2 for a comic, 0 for
        /// none.
        #[field(range = 0.0..=8.0, unit = "px")]
        outline: f32,
        /// Their colour.
        #[serde(with = "hex")]
        outline_color: Color,
        /// The picture in large pixels, about this many lines of them: 240
        /// as on a console of the nineties. 0 is as sharp as the window.
        #[field(range = 0.0..=720.0)]
        pixel_lines: u32,
        /// With `pixel_lines`: how many shades of red, green and blue there
        /// are each; 32 as in those days, 256 for all.
        #[field(limit = 2.0..=256.0)]
        pixel_colors: u32,
        /// With `pixel_lines`: whether a pattern of dots stands for the
        /// shades between them.
        dither: bool,
        /// With `pixel_lines`: whether corners jump from pixel to pixel as
        /// things move.
        wobble: bool,
    }

    /// Where the camera of a 3D level starts. From there on it is the game's.
    CameraLook {
        /// Where it stands.
        #[field(handle = "point", unit = "m")]
        position: Vec3,
        /// The point it looks at.
        #[field(handle = "point", unit = "m")]
        look_at: Vec3,
        /// How much it sees from top to bottom; 60 is usual.
        #[field(range = 1.0..=150.0, unit = "°")]
        view: f32,
    }

    /// Where the camera of a 2D level starts, and the frame it stays in.
    Camera2DLook {
        /// The point in the middle of the picture.
        #[field(handle = "point", unit = "px")]
        center: Vec2,
        /// 2 shows everything twice as big.
        #[field(range = 0.1..=10.0)]
        zoom: f32,
        /// What a [`FollowCamera`](crate::d2::FollowCamera) with no bounds of
        /// its own never shows past: the edges of the level.
        #[field(handle = "box", unit = "px")]
        bounds: Rect,
    }
}

/// The kinds of sky of a [`SkyLook`].
#[derive(ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SkyKind {
    /// Worked out from the sun: blue by day, red in the evening, stars at
    /// night.
    #[default]
    Clear,
    /// The same with clouds.
    Clouds,
    /// The level's `background` colour, with light of the colours `above`,
    /// `around` and `below`.
    Flat,
}

/// What falls in a [`WeatherLook`].
#[derive(ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WeatherKind {
    /// Nothing.
    #[default]
    Dry,
    /// Rain, which makes the ground wet.
    Rain,
    /// Snow, which stays on the ground.
    Snow,
}

/// How bright light is turned into the colours of a screen
/// ([`PictureLook::curve`]).
#[derive(ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PictureCurve {
    /// As in films: strong contrast.
    #[default]
    Aces,
    /// Soft; very bright colours turn white.
    Agx,
    /// Colours stay as they were painted.
    Neutral,
    /// Bright colours keep their hue.
    HuePreserving,
    /// None: what is too bright is cut off.
    None,
}

/// The 2D light of one hour of the day ([`LevelLook::hours_2d`]).
#[derive(ponko_macros::Describe, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HourOfLight {
    /// The time of day, 0 to 24: 18.5 for half past six in the evening.
    #[field(range = 0.0..=24.0)]
    pub hour: f32,
    /// The light then. White is as bright as everything is drawn.
    #[serde(with = "crate::render::shader_inputs::hex_color")]
    pub light: Color,
}

impl Default for HourOfLight {
    /// White at noon.
    fn default() -> Self {
        Self::new(12.0, Color::WHITE)
    }
}

impl HourOfLight {
    /// `light` at `hour` o'clock.
    #[must_use]
    pub const fn new(hour: f32, light: Color) -> Self {
        Self { hour, light }
    }
}

/// How a level looks: its sun, sky, fog, weather, picture and start camera.
/// A level keeps one among its `"resources"`, and
/// [`load_scene`](crate::ctx::Ctx::load_scene) shows it:
///
/// ```json
/// "LevelLook": {
///   "based_on": "look:evening",
///   "sun": { "height": 6, "turn": 250 },
///   "fog": { "density": 0.01, "sun_glow": 0.1 },
///   "camera": { "position": [0, 2, 8], "look_at": [0, 1, 0] }
/// }
/// ```
///
/// Say only what matters. What a look leaves out is as in the one it is
/// [based on](Self::based_on), or as the game itself has it. What code sets
/// after the load counts:
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
/// ctx.load_scene_with("levels/cave.json", LevelLook::fade(1.5))?;
/// ctx.scene3d.post.exposure = 1.2;
/// # Ok(())
/// # }
/// ```
///
/// The next level takes this one's look away, whether it has one itself or
/// not. How sharp shadows are, how far they reach and how fine clouds are
/// drawn isn't part of a look but of the player's
/// quality settings.
#[derive(ponko_macros::Describe, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LevelLook {
    /// The look this one starts from: a look file, or one of
    /// [those that are ready](Self::ready), such as `look:evening`.
    #[field(asset = "look")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// The sun.
    #[serde(skip_serializing_if = "unsaid")]
    pub sun: SunLook,
    /// The sky, and the light that comes from it.
    #[serde(skip_serializing_if = "unsaid")]
    pub sky: SkyLook,
    /// Fog on the ground and in the distance.
    #[serde(skip_serializing_if = "unsaid")]
    pub fog: FogLook,
    /// Rain and snow.
    #[serde(skip_serializing_if = "unsaid")]
    pub weather: WeatherLook,
    /// What happens to the image last.
    #[serde(skip_serializing_if = "unsaid")]
    pub picture: PictureLook,
    /// Drawn light, outlines and large pixels.
    #[serde(skip_serializing_if = "unsaid")]
    pub style: StyleLook,
    /// Where the camera starts in 3D.
    #[serde(skip_serializing_if = "unsaid")]
    pub camera: CameraLook,
    /// The colour behind everything: in 2D, and in 3D under a `flat` sky.
    #[serde(with = "hex", skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// The light that is everywhere in 2D: dark for a night or a cave, where
    /// 2D lights then show best. Without one all is as bright as it is drawn.
    #[serde(with = "hex", skip_serializing_if = "Option::is_none")]
    pub light_2d: Option<Color>,
    /// The light that is everywhere in 2D by the hour of the game's
    /// [`DayClock`](crate::day::DayClock), or at noon without one. It changes
    /// evenly from each hour to the next, and over midnight from the last to
    /// the first. Where [`light_2d`](Self::light_2d) is said too, each tints
    /// the other: white by the hour under a grey sky is grey.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hours_2d: Vec<HourOfLight>,
    /// Where the camera starts in 2D, and the frame it stays in.
    #[serde(skip_serializing_if = "unsaid")]
    pub camera_2d: Camera2DLook,
    /// The baked light of the level: the file that `ponko bake` or the
    /// editor's "Bake the light" wrote.
    #[field(asset = "light")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baked: Option<String>,
    /// The best graphics quality that shows the baked light; above it the
    /// game's own light is the better one. Not said, every quality shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baked_on: Option<QualityLevel>,
}

fn unsaid<T: Default + PartialEq>(part: &T) -> bool {
    *part == T::default()
}

impl LevelLook {
    /// A look that is `look` with what else is set here: a look file, or one
    /// of [those that are ready](Self::ready), such as `look:evening`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut storm = LevelLook::based_on("look:overcast");
    /// storm.weather.strength = Some(1.0);
    /// ```
    #[must_use]
    pub fn based_on(look: &str) -> Self {
        Self {
            based_on: Some(look.to_string()),
            ..Self::default()
        }
    }

    /// The names of the looks that need no file, to be
    /// [based on](Self::based_on).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// assert!(LevelLook::ready().any(|name| name == "look:evening"));
    /// ```
    pub fn ready() -> impl Iterator<Item = &'static str> {
        READY.iter().map(|(name, _)| *name)
    }

    /// The light that is everywhere in 2D at `hour` o'clock: that of
    /// [`hours_2d`](Self::hours_2d) with [`light_2d`](Self::light_2d).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::look::HourOfLight;
    /// let mut look = LevelLook::default();
    /// look.hours_2d = vec![
    ///     HourOfLight::new(8.0, Color::WHITE),
    ///     HourOfLight::new(20.0, Color::rgb(0.2, 0.2, 0.4)),
    /// ];
    /// assert_eq!(look.light_2d_at(8.0), Some(Color::WHITE));
    /// assert_eq!(look.light_2d_at(14.0), Some(Color::rgb(0.6, 0.6, 0.7)));
    /// ```
    #[must_use]
    pub fn light_2d_at(&self, hour: f32) -> Option<Color> {
        // How long before `hour` one of them was, and how long after it comes.
        let since = |h: &HourOfLight| (hour - h.hour).rem_euclid(24.0);
        let until = |h: &HourOfLight| (h.hour - hour).rem_euclid(24.0);
        let sure = || self.hours_2d.iter().filter(|h| h.hour.is_finite());
        let last = sure().min_by(|a, b| since(a).total_cmp(&since(b)));
        let next = sure().min_by(|a, b| until(a).total_cmp(&until(b)));
        let (Some(last), Some(next)) = (last, next) else {
            return self.light_2d;
        };
        let (gone, left) = (since(last), until(next));
        let light = if gone + left > 0.0 {
            last.light.lerp(next.light, gone / (gone + left))
        } else {
            last.light
        };
        let tint = self.light_2d.unwrap_or(Color::WHITE);
        Some(Color::rgb(light.r * tint.r, light.g * tint.g, light.b * tint.b))
    }

    /// The text of a look file: this look, for several levels to be
    /// [based on](Self::based_on).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut foggy = LevelLook::from(Look::SunnyDay);
    /// foggy.fog.density = Some(0.02);
    /// assert!(foggy.to_file().contains(r#""density": 0.02"#));
    /// ```
    #[must_use]
    pub fn to_file(&self) -> String {
        let mut out = Map::new();
        out.insert("format".into(), FORMAT.into());
        out.insert("version".into(), VERSION.into());
        if let Ok(Value::Object(keys)) = crate::reflect::with_short_floats(|| crate::reflect::to_json(self)) {
            out.extend(keys);
        }
        crate::scene::file_text(&Value::Object(out))
    }

    /// This one, and where it says nothing `base`.
    fn over(self, base: Self) -> Self {
        Self {
            based_on: base.based_on,
            sun: self.sun.over(base.sun),
            sky: self.sky.over(base.sky),
            fog: self.fog.over(base.fog),
            weather: self.weather.over(base.weather),
            picture: self.picture.over(base.picture),
            style: self.style.over(base.style),
            camera: self.camera.over(base.camera),
            background: self.background.or(base.background),
            light_2d: self.light_2d.or(base.light_2d),
            hours_2d: if self.hours_2d.is_empty() {
                base.hours_2d
            } else {
                self.hours_2d
            },
            camera_2d: self.camera_2d.over(base.camera_2d),
            baked: self.baked.or(base.baked),
            baked_on: self.baked_on.or(base.baked_on),
        }
    }
}

/// What of a look changes with the hour, for a day and night cycle.
#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mood {
    /// The sun's strength, against that of the sunny day.
    pub sun: f32,
    pub softness: f32,
    pub light: f32,
    pub light_tint: f32,
    pub haze: f32,
    pub exposure: f32,
    pub glow: f32,
    pub contrast: f32,
    pub saturation: f32,
}

#[cfg(feature = "3d")]
impl Mood {
    /// With the sun `height` degrees high, before or after noon: from the
    /// look of the night over that of the morning or the evening to the
    /// sunny day's.
    pub(crate) fn at(height: f32, morning: bool) -> Self {
        static MOODS: std::sync::OnceLock<[Mood; 4]> = std::sync::OnceLock::new();
        let [day, dawn, dusk, night] =
            *MOODS.get_or_init(|| [Look::SunnyDay, Look::Morning, Look::Evening, Look::Night].map(Self::of));
        let low = if morning { dawn } else { dusk };
        let share = |from: f32, to: f32| {
            let t = ((height - from) / (to - from)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let mut mood = night.to(low, share(-10.0, 3.0)).to(day, share(12.0, 40.0));
        // Right overhead the ground would get a third more light than in the
        // look of the day, and wash out.
        mood.sun *= (48f32.to_radians().sin() / height.to_radians().sin().max(0.1)).min(1.0);
        mood
    }

    fn of(look: Look) -> Self {
        // The built-in looks say all of these (a test makes sure).
        let whole = whole(look.into(), &|name| {
            Err(Error::new(ErrorKind::NotFound, format!("{name}: no built-in look")))
        });
        let LevelLook { sun, sky, picture, .. } = whole.look;
        Self {
            sun: if look == Look::Night {
                1.0
            } else {
                sun.strength.unwrap_or(3.2) / 3.2
            },
            softness: sun.softness_degrees.unwrap_or(0.53),
            light: sky.light.unwrap_or(1.0),
            light_tint: sky.light_tint.unwrap_or(1.0),
            haze: sky.haze.unwrap_or(1.0),
            exposure: picture.exposure.unwrap_or(0.0),
            glow: picture.glow.unwrap_or(0.05),
            contrast: picture.contrast.unwrap_or(1.0),
            saturation: picture.saturation.unwrap_or(1.0),
        }
    }

    fn to(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            sun: mix(self.sun, other.sun),
            softness: mix(self.softness, other.softness),
            light: mix(self.light, other.light),
            light_tint: mix(self.light_tint, other.light_tint),
            haze: mix(self.haze, other.haze),
            exposure: mix(self.exposure, other.exposure),
            glow: mix(self.glow, other.glow),
            contrast: mix(self.contrast, other.contrast),
            saturation: mix(self.saturation, other.saturation),
        }
    }
}

/// A look as it counts: with those it is based on.
#[derive(Default)]
pub(crate) struct WholeLook {
    pub look: LevelLook,
    /// The look files that were read, or should have been.
    pub files: Vec<String>,
    /// What is wrong in them.
    pub problems: Vec<String>,
}

/// `look` with those it is based on, read through `read`. One that can't be
/// read is told, and the rest counts.
pub(crate) fn whole(look: LevelLook, read: &dyn Fn(&str) -> Result<String, Error>) -> WholeLook {
    let mut out = WholeLook {
        look,
        ..WholeLook::default()
    };
    let mut bases = 0;
    while let Some(name) = out.look.based_on.take() {
        bases += 1;
        if out.files.contains(&name) || bases > MAX_BASES {
            out.problems.push(format!("\"{name}\" is based on itself"));
            break;
        }
        let base = match READY.iter().find(|(ready, _)| *ready == name) {
            Some((_, text)) => parse(&name, text, &mut out.problems),
            None if name.starts_with("look:") => {
                let near = crate::suggest::suggestions(&name, &Look::ALL.map(Look::name));
                let near = near.first().copied().unwrap_or("look:sunny_day");
                Err(Error::new(
                    ErrorKind::NotFound,
                    format!("there is no such look; did you mean \"{near}\"?"),
                ))
            }
            None => {
                out.files.push(name.clone());
                read(&name).and_then(|text| parse(&name, &text, &mut out.problems))
            }
        };
        match base {
            Ok(base) => out.look = out.look.over(base),
            Err(e) => out.problems.push(format!("{name}: {e}")),
        }
    }
    out
}

/// The look in the text of file `path`, with files named as assets. What is
/// wrong in one part of it goes to `problems` and leaves the others.
fn parse(path: &str, text: &str, problems: &mut Vec<String>) -> Result<LevelLook, Error> {
    let not = |why: String| Error::new(ErrorKind::Json, why);
    let json: Value = serde_json::from_str(text).map_err(|e| crate::error::json_syntax(text, &e))?;
    let Value::Object(mut keys) = json else {
        return Err(not(format!(
            "a look is a JSON object: {{ \"format\": \"{FORMAT}\", .. }}"
        )));
    };
    let format = keys.remove("format").unwrap_or_default();
    if format != FORMAT {
        return Err(not(format!(
            "this is no look: its \"format\" is {format}, not \"{FORMAT}\""
        )));
    }
    let version = keys.remove("version").unwrap_or_default();
    if version != VERSION {
        return Err(not(format!(
            "this look is of version {version}; this ponko reads version {VERSION}"
        )));
    }
    let mut look = LevelLook::default();
    for (key, value) in keys {
        let one = Value::Object(Map::from_iter([(key.clone(), value)]));
        match ponko_base::floats::read::<LevelLook>(&one) {
            Ok(part) => {
                let based_on = look.based_on.take().or_else(|| part.based_on.clone());
                look = LevelLook {
                    based_on,
                    ..look.over(part)
                };
            }
            Err(e) => problems.push(format!("{path}: \"{key}\": {e}")),
        }
    }
    let names = [&mut look.based_on, &mut look.picture.colors, &mut look.baked];
    for name in names.into_iter().flatten() {
        if !name.starts_with("look:") {
            *name = crate::tilemap::resolve_relative_asset(path, name);
        }
    }
    Ok(look)
}
