//! The sky behind the 3D world and the fog in front of it ([`Sky`]), and
//! the CPU half of the atmosphere: how much sunlight gets through the air
//! (the sun's color low in the sky) and the light the sky gives the scene.
//! The GPU half, which draws the sky, is `sky.wgsl`; both use the same
//! model and constants.

use glam::{Vec3, Vec4};

use crate::color::Color;
use crate::render::Lighting;

use super::linear;

/// The sky behind the 3D world, the light it gives the scene, and the fog
/// in front of it: [`SceneSettings::sky`](crate::render::SceneSettings::sky)
/// (`ctx.scene3d.sky`).
///
/// The sky is one of two kinds, chosen by [`atmosphere`](Self::atmosphere):
///
/// - **Atmosphere** (the default): the sky is worked out from the sun in
///   [`Lighting`]: blue by day, orange and red when the sun is low, dark with
///   stars at night. The sun itself turns orange near the horizon and sets,
///   and the sky's own light lights the scene. One world unit is taken to be
///   a meter.
/// - **Flat** (`atmosphere` off): the background is the clear color
///   (`Graphics::clear`), the ambient light
///   comes from [`sky_color`](Self::sky_color),
///   [`ground_color`](Self::ground_color) and
///   [`equator_color`](Self::equator_color), and the fog is
///   [`fog_color`](Self::fog_color).
///
/// Those four colors are only for the flat sky; the atmosphere makes its own.
/// Below its horizon lies land of [`land_color`](Self::land_color).
///
/// Or a sky of the game's own: a [`SkyShader`] in [`shader`](Self::shader)
/// (stylized gradients, painted clouds, a night sky) takes the place of
/// both. The engine uses it wherever it looks at the sky: the background,
/// the fog's color, reflections and the ambient light, and what reflection
/// probes capture. The engine brings one ready-made: the sky kit
/// ([`kit`](Self::kit), [`SkyKit`](crate::render::SkyKit)), the atmosphere
/// with raymarched clouds and turning stars. The moon ([`moon`](Self::moon))
/// is in the sky either way.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// // Late evening, a little hazy, with fog lying in the valleys.
/// ctx.scene3d.lighting.sun_direction = ponko::render::Sky::sun_direction_at(18.5);
/// ctx.scene3d.sky.haze = 3.0;
/// ctx.scene3d.sky.fog_density = 0.01;
/// ctx.scene3d.sky.fog_height = 5.0;
/// // Or a flat, stylized sky: a background color and ambient colors.
/// ctx.gfx.clear(Color::hex(0x9CC4E4));
/// ctx.scene3d.sky.atmosphere = false;
/// ctx.scene3d.sky.sky_color = Color::hex(0x9CC4E4);
/// # }
/// ```
///
/// # Defaults and cost
///
/// [`Default`] is the physical atmosphere on, a haze of 1, a sun disc of 1.5
/// degrees, stars at 1, and fog and light shafts off. Fog costs nothing while
/// its density is 0. Light shafts cost 16 shadow map taps per pixel and need
/// the sun's shadows. A [`SkyShader`] runs your code wherever the engine
/// looks at the sky (background, fog color, reflections, ambient light and
/// what reflection probes capture).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    /// Which kind of sky: on, a physical sky lit by the sun that lights the
    /// scene too; off, a flat sky (the clear color behind the world, the
    /// ambient light from [`sky_color`](Self::sky_color),
    /// [`ground_color`](Self::ground_color) and
    /// [`equator_color`](Self::equator_color)). Default on.
    pub atmosphere: bool,
    /// With an atmosphere or a sky kit: the land past the end of your level,
    /// from its edge to the horizon, where it fades into the haze. The sun
    /// and the sky light it as they light a floor of this color, so with
    /// the color of your floor the level seems to go on. It also tints the
    /// light bounced up at things. Default a muted grey green.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.scene3d.sky.land_color = Color::hex(0xC9A86A); // a level in the desert
    /// # }
    /// ```
    pub land_color: Color,
    /// Flat sky only: light from the sky, on surfaces facing up. With an
    /// atmosphere, the sky's own light is used instead. Default a grey blue.
    pub sky_color: Color,
    /// Flat sky only: light bounced off the ground, on surfaces facing down.
    /// Default a dark brown.
    pub ground_color: Color,
    /// Flat sky only: light from the horizon, on surfaces facing sideways:
    /// with it, the ambient light goes from `ground_color` below through this
    /// to `sky_color` above (a three-color gradient); without it (`None`, the
    /// default), straight from ground to sky.
    pub equator_color: Option<Color>,
    /// Dust and water in the air, from 0 (none) up: more makes the sky
    /// paler, the glow around the sun bigger and sunsets redder. Default 1.
    pub haze: f32,
    /// The sun's size in the sky, in degrees across. Default 1.5 (the real
    /// sun is about 0.5, which looks small on a screen).
    pub sun_size_degrees: f32,
    /// How bright the stars are at night, 0 for none. Default 1.
    pub stars: f32,
    /// Light at night, when the sun is down: moonlight and starlight.
    /// Default a dim blue.
    pub night_light: Color,
    /// With an atmosphere or a sky kit: the moon. It stands in the sky, lit
    /// by its phase, and while the sun is down it lights the scene with
    /// shadows, as [`Moon::light`](crate::render::Moon::light) says. Default a
    /// full moon, opposite the sun.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.scene3d.lighting.sun_direction = ponko::render::Sky::sun_direction_at(23.0);
    /// ctx.scene3d.sky.moon.phase = 0.3; // a little over half
    /// ctx.scene3d.sky.moon.light = 2.0; // a bright night
    /// # }
    /// ```
    pub moon: crate::render::Moon,
    /// The sun the sky is drawn for, when [`Lighting`]'s directional light
    /// is not the sun but a light of the game's own: the sky's colors, the
    /// glow of twilight, the light on the clouds and the stars follow this
    /// one. The moon needs none of it. `None` (the default): the directional
    /// light is the sun. See [`SkySun`](crate::render::SkySun).
    pub sun: Option<crate::render::SkySun>,
    /// How thick the fog is near the ground: the share of light it takes
    /// away per world unit. 0 (the default) is no fog; 0.002 hazes the far
    /// distance; 0.05 is thick.
    pub fog_density: f32,
    /// The height the fog lies at: below it, it's thickest. Default 0.
    pub fog_height: f32,
    /// How quickly the fog thins out above `fog_height`, in world units:
    /// it halves about every 0.7 times this. Default 50.
    pub fog_falloff: f32,
    /// Flat sky only: the fog's color. With an atmosphere, the fog takes the
    /// sky's color behind it. Default a pale grey-blue.
    pub fog_color: Color,
    /// Distance fog: none closer than `fog_start` world units, all fog
    /// past `fog_end`, and a straight blend between. It hides the far end
    /// of a big world whatever the height. Off while `fog_end` is not
    /// past `fog_start` (default 0 and 0). The sky itself takes none.
    pub fog_start: f32,
    /// Where the distance fog hides everything. Default 0 (off).
    pub fog_end: f32,
    /// How much sunlight the fog scatters toward the camera, so it glows
    /// when looking toward the sun: 0 (the default) none, 0.1 a soft glow.
    pub fog_sun_glow: f32,
    /// How tight that glow is around the sun, 0 (all around) to just
    /// under 1 (a small bright halo). Default 0.7.
    pub fog_sun_focus: f32,
    /// The height fog's color looking toward the sun, as a tint over it
    /// (the fog color, or the sky's color behind it with an atmosphere):
    /// warm the ground mist toward the sun and cool it away from it with
    /// [`fog_away_tint`](Self::fog_away_tint), as haze looks at sunrise and
    /// sunset. Between the two, the tint blends linearly by the cosine of
    /// the angle between the view and the sun (`0.5 + 0.5 * cos`): all this
    /// one looking straight at the sun, all the away tint straight away
    /// from it. Only the height fog ([`fog_density`](Self::fog_density))
    /// takes it; the distance fog ([`fog_start`](Self::fog_start) to
    /// [`fog_end`](Self::fog_end)) keeps the plain color, and lies in front
    /// of the mist. [`Color::WHITE`] (the default, for both) changes
    /// nothing; alpha is ignored. It colors the fog itself, under its
    /// [`fog_sun_glow`](Self::fog_sun_glow).
    /// ```
    /// use ponko::prelude::*;
    /// let mut sky = ponko::render::Sky::default();
    /// assert_eq!(sky.fog_sun_tint, Color::WHITE);
    /// sky.fog_density = 0.01;
    /// sky.fog_sun_tint = Color::rgb(1.0, 0.8, 0.6); // warm toward the sun
    /// sky.fog_away_tint = Color::rgb(0.75, 0.85, 1.0); // cool away from it
    /// ```
    pub fog_sun_tint: Color,
    /// The height fog's tint looking away from the sun (see
    /// [`fog_sun_tint`](Self::fog_sun_tint)). Default [`Color::WHITE`]:
    /// unchanged.
    pub fog_away_tint: Color,
    /// How strongly the distance fog ([`fog_start`](Self::fog_start) to
    /// [`fog_end`](Self::fog_end)) glows toward the sun, as a share of
    /// [`fog_sun_glow`](Self::fog_sun_glow), which the height fog takes in
    /// full. 1 (the default) glows both the same; 0.8 keeps the far
    /// distance fog a little dimmer toward the sun than the ground mist.
    /// Negative values count as 0.
    /// ```
    /// use ponko::prelude::*;
    /// let mut sky = ponko::render::Sky::default();
    /// assert_eq!(sky.fog_distance_glow, 1.0);
    /// sky.fog_sun_glow = 0.05;
    /// sky.fog_distance_glow = 0.8; // the distance fog glows at 80 %
    /// ```
    pub fog_distance_glow: f32,
    /// Light shafts: how much shadows cut the fog's sun glow, from 0 (the
    /// default, off) to 1. Where the fog is in a tree's or a house's
    /// shadow it stops glowing, so beams of sunlight show between them.
    /// It needs fog, a `fog_sun_glow` and the sun's shadows, and reaches
    /// as far as they do. It costs 16 shadow map taps per pixel, and it is
    /// grainy without [`AntiAliasing::Taa`](crate::render::AntiAliasing::Taa) in
    /// `ctx.scene3d.post`, which smooths it out. Where they are marched is
    /// [`light_shaft_mode`](Self::light_shaft_mode).
    pub light_shafts: f32,
    /// Where the light shafts are marched: in every surface's own shader
    /// ([`LightShaftMode::InMaterial`], the default), or once per block of
    /// pixels in a pass of their own at half or quarter resolution, which
    /// the surfaces then read. See [`LightShaftMode`] for what each costs.
    /// Nothing changes while [`light_shafts`](Self::light_shafts) is 0.
    ///
    /// ```
    /// use ponko::render::{LightShaftMode, Sky};
    /// let mut sky = Sky::default();
    /// assert_eq!(sky.light_shaft_mode, LightShaftMode::InMaterial);
    /// sky.light_shafts = 1.0;
    /// // Mist over a lake behind glass: march once per block, not per layer.
    /// sky.light_shaft_mode = LightShaftMode::Half;
    /// ```
    pub light_shaft_mode: LightShaftMode,
    /// A sky of the game's own, in place of the atmosphere and the flat
    /// sky (see [`SkyShader`]): its light is the background, the fog's
    /// color and the reflections, and the ambient light unless
    /// [`authored_ambient`](Self::authored_ambient). The sun keeps
    /// [`Lighting`]'s color and intensity as authored (the atmosphere's
    /// reddening is off), [`sun_size_degrees`](Self::sun_size_degrees) and
    /// [`stars`](Self::stars) still draw the sun's disk and the stars, and
    /// all of the fog settings apply. `None` (the default): the atmosphere or
    /// the flat sky, as [`atmosphere`](Self::atmosphere) says.
    pub shader: Option<SkyShader>,
    /// Four values the sky shader reads as `frame.sky_params[0]` to `[3]`
    /// (a time of day, cloud cover, colors). The reflections, the ambient
    /// light and the fog follow a change within a few frames: they are
    /// rebuilt from the sky at most every
    /// [`SkyShader::REBUILD_FRAMES`] frames, while the background shows it
    /// at once. Default all zero.
    pub shader_params: [Vec4; 4],
    /// With a [`shader`](Self::shader): the ambient light comes from the
    /// authored [`sky_color`](Self::sky_color),
    /// [`ground_color`](Self::ground_color) and
    /// [`equator_color`](Self::equator_color), as for the flat sky, while
    /// the background, the fog and the reflections still show the shader's
    /// sky. Default off: the ambient light is the sky's own light.
    pub authored_ambient: bool,
    /// The sky kit: a ready-made sky with clouds and turning stars, on the
    /// sky shader hook (see [`SkyKit`](crate::render::SkyKit)). It takes the
    /// place of the atmosphere and the flat sky like a [`shader`](Self::shader),
    /// which wins if both are set. `None` (the default) costs nothing.
    pub kit: Option<crate::render::SkyKit>,
}

/// Where [`Sky::light_shafts`] are marched through the shadow map.
///
/// The shafts darken the fog's sun glow where the fog is in shadow, which
/// takes a march along each view ray through the sun's shadow map.
///
/// - [`InMaterial`](Self::InMaterial), the default: every surface's own
///   shader marches 16 steps when it applies the fog, and so does each
///   see-through layer drawn over it (water, glass, decals). The cost is
///   the pixels times the layers.
/// - [`Half`](Self::Half) and [`Quarter`](Self::Quarter): a pass after the
///   depth prepass marches 28 steps once per block of 2 x 2 (4 x 4) pixels,
///   along the ray of the block's farthest pixel, and keeps how much sunlit
///   fog lies along it at seven points, closer together near the camera.
///   A solid surface reads that from the blocks around it whose rays end
///   near it; where none does (at the edges of something in front of
///   something far, such as a thin pole over a bright shaft) it marches
///   itself, so the shafts neither bleed over the edge nor leak onto the
///   pole. A see-through layer reads the sum part of the way along the
///   rays of the surfaces behind it: four texture reads instead of a
///   march. The blocks are coarser than pixels: soft shafts look the same,
///   very thin shadows (a twig) can come out softer, and the grain is in
///   blocks, which [`AntiAliasing::Taa`](crate::render::AntiAliasing::Taa)
///   and the temporal upscalers smooth out like the in-material grain.
///   With the pass on, solid surfaces always go through the depth prepass,
///   which the pass reads.
///
/// The pass draws into an image of 16 bytes per block (8.3 MB at half of
/// 1920 x 1080, 2.1 MB at a quarter), made only while the shafts are on in
/// that mode; nothing is made in [`InMaterial`](Self::InMaterial) or with
/// the shafts off. Material shaders have the read of that image only in
/// `Half` and `Quarter`: switching between those and `InMaterial` composes
/// them again and builds their pipelines again off the frame, drawing the
/// surfaces' own march until the new set is in place (as
/// [`ShadowFilter`](crate::render::ShadowFilter) describes), so choose the
/// mode once (a setting), not from frame to frame.
///
/// Where it can't run, the surfaces march as with `InMaterial`, the same
/// picture: on WebGL2 and on GPUs whose material shaders have no texture
/// slot left for its image after the decals', global illumination's, the
/// reflections' and the terrain height map's (it is the 21st; the engine
/// asks for 24 where the GPU has them), and in
/// views that draw without the frame's depth: [`TargetCamera`]s, the
/// sky behind everything, and held items (`d3::ViewModel`). Each window
/// view (split screen) runs a pass of its own.
///
/// [`TargetCamera`]: crate::render::TargetCamera
///
/// Measured on an Apple M4 Max with temporal antialiasing, on mist over a
/// lake and a forest behind three panes of glass (`examples/light_shafts.rs`,
/// medians of five runs), the shafts cost this much GPU time per frame over
/// the same frame without them:
///
/// | Resolution        | `InMaterial` | `Half`  | `Quarter` |
/// |-------------------|--------------|---------|-----------|
/// | 1920 x 1080       | 5.7 ms       | 2.4 ms  | 2.0 ms    |
/// | 3456 x 2234       | 19.4 ms      | 7.6 ms  | 6.4 ms    |
///
/// Of that, the pass itself takes 0.6 ms (0.4 ms at a quarter) at 1080p;
/// the rest is the sky's own march and the reads.
///
/// ```
/// use ponko::render::LightShaftMode;
/// assert_eq!(LightShaftMode::default(), LightShaftMode::InMaterial);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum LightShaftMode {
    /// Marched in every surface's shader, each see-through layer too.
    #[default]
    InMaterial,
    /// Marched in a pass of their own, one ray per 2 x 2 pixels.
    Half,
    /// Marched in a pass of their own, one ray per 4 x 4 pixels.
    Quarter,
}

impl LightShaftMode {
    /// The side of the block of pixels one ray of the pass stands for: 2
    /// for [`Half`](Self::Half), 4 for [`Quarter`](Self::Quarter), `None`
    /// in the materials.
    pub(crate) fn pass_scale(self) -> Option<u32> {
        match self {
            LightShaftMode::InMaterial => None,
            LightShaftMode::Half => Some(2),
            LightShaftMode::Quarter => Some(4),
        }
    }
}

/// A sky shader: the game's own sky, made with
/// `Graphics::create_sky_shader` or
/// `Graphics::load_sky_shader`; a
/// cheap handle. Show it by setting [`Sky::shader`].
///
/// The WGSL defines one function:
///
/// ```wgsl
/// fn sky(dir: vec3<f32>) -> vec3<f32>
/// ```
///
/// the sky's light (linear, before exposure and tone mapping) seen in unit
/// direction `dir` (world space, away from the camera), without the sun's
/// disk, which the engine adds. It runs for every background pixel, and for
/// the sky texture that fog, reflections and the ambient light read. It can
/// read `frame` (`frame.sun_dir`, `frame.sun_color`, `frame.time`,
/// [`Sky::shader_params`] as `frame.sky_params`) and the engine's helpers
/// (`hash2`, `noise2`, `fbm2`, `PI`); it declares no bindings of its own.
/// `drawing_background()` is true while it draws the background and false
/// for the sky texture: sharp detail the fog and the ambient light don't
/// need (stars, a moon's face) can be left out of the texture.
///
/// What the fog, reflections and ambient light show is rebuilt when the
/// sun, [`Lighting`] or [`Sky::shader_params`] change, not as `frame.time`
/// goes by: drive slow changes (a time of day) through the parameters, and
/// keep time-based motion (drifting clouds) small, since only the
/// background shows it.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let sunset = ctx.gfx.create_sky_shader("sunset", "
///     fn sky(dir: vec3<f32>) -> vec3<f32> {
///         let up = clamp(dir.y, 0.0, 1.0);
///         return mix(frame.sky_params[0].rgb, frame.sky_params[1].rgb, sqrt(up));
///     }");
/// ctx.scene3d.sky.shader = Some(sunset);
/// ctx.scene3d.sky.shader_params[0] = vec4(1.0, 0.45, 0.2, 0.0); // horizon
/// ctx.scene3d.sky.shader_params[1] = vec4(0.15, 0.2, 0.6, 0.0); // overhead
/// ctx.scene3d.sky.fog_density = 0.01; // the fog takes the sky's colors
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SkyShader {
    #[doc(hidden)]
    pub id: u32,
}

impl SkyShader {
    /// The fewest frames between two rebuilds of the fog's, the reflections'
    /// and the ambient light's sky from a sky shader: changing
    /// [`Sky::shader_params`] every frame costs one rebuild (a few
    /// milliseconds of GPU time) this often, not every frame.
    pub const REBUILD_FRAMES: u32 = 6;
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            atmosphere: true,
            land_color: Color::hex(0x868A7C),
            sky_color: Color::hex(0x869BB0),
            ground_color: Color::hex(0x4D4135),
            equator_color: None,
            haze: 1.0,
            sun_size_degrees: 1.5,
            stars: 1.0,
            night_light: Color::hex(0x46546E),
            moon: crate::render::Moon::default(),
            sun: None,
            fog_density: 0.0,
            fog_height: 0.0,
            fog_falloff: 50.0,
            fog_color: Color::hex(0xB8C4D0),
            fog_start: 0.0,
            fog_end: 0.0,
            fog_sun_glow: 0.0,
            fog_sun_focus: 0.7,
            fog_sun_tint: Color::WHITE,
            fog_away_tint: Color::WHITE,
            fog_distance_glow: 1.0,
            light_shafts: 0.0,
            light_shaft_mode: LightShaftMode::InMaterial,
            shader: None,
            shader_params: [Vec4::ZERO; 4],
            authored_ambient: false,
            kit: None,
        }
    }
}

impl Sky {
    /// Which way sunlight travels at `hour` o'clock (0 to 24), for a day
    /// and night cycle: the sun rises in the east (+X) at 6, is highest at
    /// noon (60° up, to the south, -Z) and sets in the west at 18.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ponko::render::Sky::sun_direction_at(12.0).y < -0.8, "noon: from high up");
    /// assert!(ponko::render::Sky::sun_direction_at(0.0).y > 0.0, "midnight: from below the ground");
    /// ```
    pub fn sun_direction_at(hour: f32) -> Vec3 {
        let angle = (hour - 6.0) / 12.0 * std::f32::consts::PI;
        let tilt = 30f32.to_radians();
        let sun = Vec3::new(angle.cos(), angle.sin() * tilt.cos(), -angle.sin() * tilt.sin());
        -sun
    }
}

// The atmosphere, in kilometers (as in sky.wgsl).
const GROUND: f32 = 6360.0;
const TOP: f32 = 6460.0;
const RAYLEIGH: Vec3 = Vec3::new(5.802e-3, 13.558e-3, 33.1e-3);
const RAYLEIGH_HEIGHT: f32 = 8.0;
const MIE_SCATTER: f32 = 3.996e-3;
const MIE_EXTINCTION: f32 = 4.44e-3;
const MIE_HEIGHT: f32 = 1.2;
const OZONE: Vec3 = Vec3::new(0.650e-3, 1.881e-3, 0.085e-3);
/// How bright the sky is for the sun's brightness: makes up for the light
/// scattered more than once, which the model leaves out. In sky.wgsl too.
pub(crate) const SKY_GAIN: f32 = 4.0;
/// How fast the land comes out of the haze below the horizon (sky.wgsl too).
const LAND_CLEARS: f32 = 9.0;

/// How much light the air takes away per kilometer, at height `h` (km).
fn extinction(h: f32, haze: f32) -> Vec3 {
    let rayleigh = RAYLEIGH * (-h / RAYLEIGH_HEIGHT).exp();
    let mie = MIE_EXTINCTION * haze * (-h / MIE_HEIGHT).exp();
    let ozone = OZONE * (1.0 - (h - 25.0).abs() / 15.0).max(0.0);
    rayleigh + Vec3::splat(mie) + ozone
}

/// Distance from `origin` along `dir` to the sphere of `radius` around the
/// planet's center, from inside it.
fn exit_distance(origin: Vec3, dir: Vec3, radius: f32) -> f32 {
    let b = origin.dot(dir);
    let c = origin.length_squared() - radius * radius;
    -b + (b * b - c).max(0.0).sqrt()
}

/// Whether a ray from `origin` along `dir` hits the ground.
fn hits_ground(origin: Vec3, dir: Vec3) -> bool {
    let b = origin.dot(dir);
    let c = origin.length_squared() - GROUND * GROUND;
    b < 0.0 && b * b - c >= 0.0
}

/// The share of sunlight (per color) that reaches `origin` from `sun`
/// (towards the sun): 0 when the planet is in the way.
fn transmittance(origin: Vec3, sun: Vec3, haze: f32) -> Vec3 {
    if hits_ground(origin, sun) {
        return Vec3::ZERO;
    }
    const STEPS: usize = 16;
    let step = exit_distance(origin, sun, TOP) / STEPS as f32;
    let mut depth = Vec3::ZERO;
    for i in 0..STEPS {
        let p = origin + sun * (step * (i as f32 + 0.5));
        depth += extinction(p.length() - GROUND, haze) * step;
    }
    (-depth).exp()
}

/// The share of a sun's light that reaches the ground, its disc
/// `size_degrees` across: less and less while it goes down behind the
/// horizon, so that nothing jumps.
fn sunlight_at_ground(to_sun: Vec3, size_degrees: f32, haze: f32) -> Vec3 {
    let radius = (size_degrees.clamp(0.01, 20.0) * 0.5).to_radians();
    let height = to_sun.y.clamp(-1.0, 1.0).asin();
    let t = ((height + radius) / (2.0 * radius)).clamp(0.0, 1.0);
    if t <= 0.0 {
        return Vec3::ZERO;
    }
    // Through the air just over the horizon, for what still looks over it.
    let over = Vec3::new(to_sun.x, 0.0, to_sun.z).normalize_or(Vec3::X);
    let seen = (over + Vec3::Y * to_sun.y.max(1e-4) / (1.0 - to_sun.y * to_sun.y).max(1e-6).sqrt()).normalize();
    let ground = Vec3::new(0.0, GROUND + 0.002, 0.0);
    transmittance(ground, seen, haze) * (t * t * (3.0 - 2.0 * t))
}

/// Sky light from direction `dir` (towards the sky), for a sun of
/// brightness 1 in direction `sun` (towards the sun): single scattering.
fn radiance(dir: Vec3, sun: Vec3, haze: f32) -> Vec3 {
    const STEPS: usize = 12;
    let origin = Vec3::new(0.0, GROUND + 0.002, 0.0);
    let length = if hits_ground(origin, dir) {
        let b = origin.dot(dir);
        -b - (b * b - origin.length_squared() + GROUND * GROUND).max(0.0).sqrt()
    } else {
        exit_distance(origin, dir, TOP)
    };
    let step = length / STEPS as f32;
    let mu = dir.dot(sun);
    let rayleigh_phase = 3.0 / (16.0 * std::f32::consts::PI) * (1.0 + mu * mu);
    let g = 0.8f32;
    let mie_phase = 3.0 / (8.0 * std::f32::consts::PI) * ((1.0 - g * g) * (1.0 + mu * mu))
        / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * mu).powf(1.5));
    let mut depth = Vec3::ZERO;
    let mut light = Vec3::ZERO;
    for i in 0..STEPS {
        let p = origin + dir * (step * (i as f32 + 0.5));
        let h = p.length() - GROUND;
        let ext = extinction(h, haze);
        depth += ext * step * 0.5;
        let scatter = RAYLEIGH * (-h / RAYLEIGH_HEIGHT).exp() * rayleigh_phase
            + Vec3::splat(MIE_SCATTER * haze * (-h / MIE_HEIGHT).exp() * mie_phase);
        light += scatter * (-depth).exp() * transmittance(p, sun, haze) * step;
        depth += ext * step * 0.5;
    }
    light
}

/// `light` with `saturation` of its color, as bright as before
/// (`Lighting::ambient_saturation`; `soft_sky` in environment.wgsl).
pub(crate) fn soften(light: Vec3, saturation: f32) -> Vec3 {
    let grey = light.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    Vec3::splat(grey).lerp(light, saturation)
}

/// The sun the sky is drawn for, which its light comes from: which way it is
/// and its light before the air. [`Sky::sun`] while the directional light is
/// something else (the moon).
pub(crate) fn seen_sun(lighting: &Lighting, sky: &Sky) -> (Vec3, Vec3) {
    let (direction, color, intensity) = match sky.sun {
        Some(own) => (own.direction, own.color, own.intensity.max(0.0)),
        None => (lighting.sun_direction, lighting.sun_color, lighting.sun_intensity),
    };
    let [r, g, b, _] = linear(color);
    let to_sun = (-direction).try_normalize().unwrap_or(Vec3::Y);
    (to_sun, Vec3::new(r, g, b) * intensity)
}

/// What is seen in direction `dir` of light `sunlight` from `sun`: the air
/// with the night's glow, and below the horizon land that gives off `land` (`ponko_air_and_land` in
/// sky.wgsl, from the ground).
fn seen(dir: Vec3, sun: Vec3, sunlight: Vec3, night: Vec3, haze: f32, land: Vec3) -> Vec3 {
    let air = |dir| radiance(dir, sun, haze) * sunlight * SKY_GAIN + night;
    if dir.y >= 0.0 {
        return air(dir);
    }
    let horizon = Vec3::new(dir.x, 0.0, dir.z).normalize_or(Vec3::X);
    let hazy = (dir.y * LAND_CLEARS).exp();
    land.lerp(air((horizon + Vec3::Y * 0.002).normalize()), hazy)
}

/// The sun and ambient light the atmosphere gives: `lighting` with the
/// sun's color dimmed and reddened by the air it comes through, and its sky
/// and ground light worked out from the sky. Colors are linear.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[doc(hidden)]
pub struct SkyLight {
    /// The sun's light at the ground (color times intensity, linear).
    pub sun: Vec3,
    /// Light from above and from below, before `ambient_intensity`.
    pub sky: Vec3,
    pub ground: Vec3,
}

impl SkyLight {
    /// The light as `lighting` and `sky` give it, with no atmosphere: the
    /// sun's own color and the sky's flat colors (the flat sky, and a sky
    /// shader's authored sun).
    pub fn authored(lighting: &Lighting, sky: &Sky) -> Self {
        let rgb = |c| {
            let [r, g, b, _] = linear(c);
            Vec3::new(r, g, b)
        };
        Self {
            sun: rgb(lighting.sun_color) * lighting.sun_intensity,
            sky: rgb(sky.sky_color),
            ground: rgb(sky.ground_color),
        }
    }

    /// Works it out; about 50 µs, so worth keeping while the sun and sky
    /// stay put.
    pub fn new(lighting: &Lighting, sky: &Sky) -> Self {
        let to_light = (-lighting.sun_direction).try_normalize().unwrap_or(Vec3::Y);
        let [r, g, b, _] = linear(lighting.sun_color);
        let light_out = Vec3::new(r, g, b) * lighting.sun_intensity;
        let haze = sky.haze.max(0.0);
        // The directional light through the air.
        let direct = light_out * sunlight_at_ground(to_light, sky.sun_size_degrees, haze);
        let (to_sun, sun_out) = seen_sun(lighting, sky);
        // Cosine-weighted average of the sky over the upper half: four
        // rings of eight directions.
        let mut total = Vec3::ZERO;
        let mut weights = 0.0;
        for ring in 0..4 {
            let up = (ring as f32 + 0.5) / 4.0; // sin of the elevation
            let around = (1.0 - up * up).sqrt();
            for k in 0..8 {
                let a = k as f32 / 8.0 * std::f32::consts::TAU;
                let dir = Vec3::new(around * a.cos(), up, around * a.sin());
                total += radiance(dir, to_sun, haze) * up;
                weights += up;
            }
        }
        let [nr, ng, nb, _] = linear(sky.night_light);
        let night = Vec3::new(nr, ng, nb);
        let day = total / weights * sun_out * SKY_GAIN;
        let saturation = lighting.ambient_saturation();
        let sky_light = soften(day, saturation) + night;
        // The land as the sky texture has it: lit as a floor of its color is.
        let [r, g, b, _] = linear(sky.land_color);
        let above =
            direct * to_light.y.max(0.0) / std::f32::consts::PI + sky_light * lighting.ambient_intensity.max(0.0);
        let ground_light = Vec3::new(r, g, b) * above;
        Self {
            sun: direct,
            sky: sky_light,
            ground: ground_light,
        }
    }
}

/// The light the atmosphere gives from every direction, as the renderer's
/// sky texture has it (softened, before `ambient_intensity`), for light
/// worked out on the CPU: baked lighting.
#[derive(Debug)]
#[doc(hidden)]
pub struct SkyTable {
    /// Rows from straight up to straight down, evenly by height (`y`).
    light: Vec<Vec3>,
}

impl SkyTable {
    pub const AROUND: usize = 48;
    pub const ROWS: usize = 32;

    pub fn new(lighting: &Lighting, sky: &Sky) -> Self {
        let (to_sun, sun_out) = seen_sun(lighting, sky);
        let haze = sky.haze.max(0.0);
        let [r, g, b, _] = linear(sky.night_light);
        let night = Vec3::new(r, g, b) * 0.5; // as `fs_lut` in sky.wgsl
        let saturation = lighting.ambient_saturation();
        let land = SkyLight::new(lighting, sky).ground;
        let mut light = Vec::with_capacity(Self::AROUND * Self::ROWS);
        for row in 0..Self::ROWS {
            let y = 1.0 - (row as f32 + 0.5) / Self::ROWS as f32 * 2.0;
            let flat = (1.0 - y * y).sqrt();
            for column in 0..Self::AROUND {
                let (s, c) = ((column as f32 + 0.5) / Self::AROUND as f32 * std::f32::consts::TAU).sin_cos();
                let whole = seen(Vec3::new(flat * c, y, flat * s), to_sun, sun_out, night, haze, land);
                light.push(soften(whole - night, saturation) + night);
            }
        }
        Self { light }
    }

    /// The light row by row, each around from +X towards +Z.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // Only bakes read it.
    pub fn texels(&self) -> &[Vec3] {
        &self.light
    }

    /// The light from unit direction `d`.
    pub fn light(&self, d: Vec3) -> Vec3 {
        let around = d.z.atan2(d.x) / std::f32::consts::TAU;
        let x = around.rem_euclid(1.0) * Self::AROUND as f32 - 0.5;
        let y = ((1.0 - d.y) * 0.5 * Self::ROWS as f32 - 0.5).clamp(0.0, (Self::ROWS - 1) as f32);
        let (column, row) = (x.floor(), y as usize);
        let at = |column: f32, row: usize| {
            let column = column.rem_euclid(Self::AROUND as f32) as usize % Self::AROUND;
            self.light[row.min(Self::ROWS - 1) * Self::AROUND + column]
        };
        let line = |row| at(column, row).lerp(at(column + 1.0, row), x - column);
        line(row).lerp(line(row + 1), y - row as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(hour: f32) -> SkyLight {
        let lighting = Lighting {
            sun_direction: Sky::sun_direction_at(hour),
            sun_color: Color::WHITE,
            ..Default::default()
        };
        SkyLight::new(&lighting, &Sky::default())
    }

    #[test]
    fn the_sun_reddens_as_it_sets_and_is_gone_at_night() {
        let noon = light(12.0);
        let evening = light(17.8);
        let night = light(0.0);
        assert!(noon.sun.z > 0.7 * noon.sun.x, "white-ish at noon: {}", noon.sun);
        assert!(
            evening.sun.x > 2.0 * evening.sun.z,
            "red-orange low down: {}",
            evening.sun
        );
        assert!(evening.sun.x < noon.sun.x);
        assert_eq!(night.sun, Vec3::ZERO);
    }

    #[test]
    fn the_sky_is_blue_by_day_and_dark_at_night() {
        let noon = light(12.0);
        assert!(noon.sky.z > noon.sky.x, "blue: {}", noon.sky);
        let night = light(0.0);
        assert!(
            night.sky.length() < noon.sky.length() / 2.0,
            "{} vs {}",
            night.sky,
            noon.sky
        );
        assert!(night.sky.length() > 0.0, "night light");
        let lighting = Lighting {
            sun_direction: Sky::sun_direction_at(0.0),
            ..Default::default()
        };
        let moonless = Sky {
            night_light: Color::rgb(0.0, 0.0, 0.0),
            ..Default::default()
        };
        let dark = SkyLight::new(&lighting, &moonless).sky;
        assert!(dark.length() < noon.sky.length() / 100.0, "{dark} vs {}", noon.sky);
    }

    #[test]
    fn a_sky_sun_lights_the_sky_while_the_moon_is_the_direct_light() {
        let night = Sky::sun_direction_at(1.0);
        let moonlight = Lighting {
            sun_direction: Vec3::new(0.2, -0.9, 0.3).normalize(),
            sun_color: Color::rgb(0.6, 0.7, 1.0),
            sun_intensity: 0.4,
            ..Default::default()
        };
        // Without the sky's own sun the moon would light the sky as a dim day.
        let dim_day = SkyLight::new(&moonlight, &Sky::default());
        let sky = Sky {
            sun: Some(crate::render::SkySun::new(night)),
            night_light: Color::rgb(0.0, 0.0, 0.0),
            ..Default::default()
        };
        let moonlit = SkyLight::new(&moonlight, &sky);
        assert_eq!(moonlit.sun, dim_day.sun, "the moon still lights the scene");
        assert!(moonlit.sun.length() > 0.0);
        assert!(
            moonlit.sky.length() < dim_day.sky.length() / 100.0,
            "the sky is dark for the sun below the horizon: {} vs {}",
            moonlit.sky,
            dim_day.sky
        );
    }

    #[test]
    fn the_sun_crosses_the_sky_east_to_west() {
        let to_sun = |h| -Sky::sun_direction_at(h);
        assert!(to_sun(6.0).y.abs() < 1e-5 && to_sun(6.0).x > 0.99, "rises in the east");
        assert!(
            (to_sun(12.0).y - 30f32.to_radians().cos()).abs() < 1e-5,
            "60° up at noon"
        );
        assert!(to_sun(18.0).x < -0.99, "sets in the west");
    }
}
