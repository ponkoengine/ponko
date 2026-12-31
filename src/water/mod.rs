//! The water kit: lakes, rivers and seas, ready to use (feature `3d`).
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::water::{Water, WaterDesc};
//!
//! fn setup(ctx: &mut Ctx) {
//!     // At height 0, the wind from the right, waves of up to 1.2 m.
//!     Water::spawn(ctx, WaterDesc::sea(0.0, vec2(-0.8, 0.5), 1.2));
//! }
//! ```
//!
//! See [Water](https://ponko.dev/guide/water.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! A [`Water`] is one body of water: a mesh with a ready-made material on
//! the engine's custom shader hooks, and the passes it asks for. Make one
//! with [`Water::spawn`] from a [`WaterDesc`] ([`WaterDesc::lake`],
//! [`WaterDesc::river`], [`WaterDesc::sea`]); the
//! game keeps it up to date each frame (and, with `physics3d`, floats
//! `Buoyancy` bodies on it).
//!
//! What the material does, all in its own shader:
//! - **Waves**: up to [`MAX_WAVES`] Gerstner waves ([`Waves`]) move the
//!   vertices. The CPU evaluates the same table ([`Water::height_at`],
//!   [`Water::sample`]), so what floats rides the waves that are drawn.
//!   Or waves from a spectrum ([`Waves::spectrum`], [`WaveSpectrum`]): a
//!   field worked out each frame by an FFT, in compute passes (or on the
//!   CPU where the GPU has no compute shaders), the height query running
//!   the same FFT.
//! - **Refraction with depth absorption**: what lies under the surface is
//!   bent by its normal and dimmed per colour channel by the length of
//!   water the light crosses ([`WaterDesc::absorption`]), towards the
//!   water's own colour ([`WaterDesc::scatter`]).
//! - **Reflection**: the sky, a march over the depth buffer
//!   ([`WaterReflection::ScreenSpace`]) or a mirrored camera
//!   ([`WaterReflection::Planar`]), mixed in by Fresnel, plus the sun's
//!   glint ([`WaterGlint`] sets its strength and width, and how a low sun
//!   softens it).
//! - **Foam** where the water is shallow (the shoreline, from the scene's
//!   depth) and on squeezed crests.
//! - **Flow**: a current ([`WaterDesc::flow`]) or a [`FlowMap`] moves the
//!   small ripples and the foam downstream.
//! - **Contact ripples**: [`Water::touch`] (and bodies crossing the
//!   surface) start rings in a ripple simulation run by a compute pass,
//!   or on the CPU (and uploaded) on a GPU without compute shaders.
//! - **Underwater**: when the camera dips below the surface, a screen
//!   effect tints and dims what it sees by the water between.
//!
//! The colour, the foam and the glint change on running water without a
//! rebuild ([`Water::set_color`], [`Water::set_foam`], [`Water::set_glint`]);
//! [`rebuild_water`] changes the quality and the reflection in place.
//!
//! Nothing here costs anything until a water body is spawned: no pass,
//! texture, shader or uniform is added before that.

mod buoyancy;
mod kept;
mod ripples;
pub(crate) mod shaders;
pub(crate) mod spectrum;
mod waves;

use crate::error::OrPanic as _;
#[cfg(feature = "physics3d")]
pub(crate) use buoyancy::Floating;
#[cfg(feature = "physics3d")]
pub use buoyancy::{Buoyancy, float_bodies};
pub(crate) use kept::WaterShaders;
pub use spectrum::{SPECTRUM_PERIOD, WaveSpectrum};
pub use waves::{MAX_WAVES, WAVE_GRAVITY, Wave, WaveSample, Waves};

use glam::{DVec2, DVec3, IVec2, Vec2, Vec3, Vec4};
use ponko_ecs::{Component, Entity, World};

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::color::Color;
use crate::ctx::Ctx;
use crate::d3::{Effect, ScreenEffect};
use crate::render::{
    Blend, Compute, ComputePass, Material, MaterialDesc, Mesh, MeshData, Model, RenderTarget, Shader, TargetCamera,
};
use crate::three::{TextureArray, TextureKind, Transform3D};

/// How much a water body's shader and passes do: the quality presets.
/// Measured GPU times are in the guide ("Water").
///
/// | | `Low` | `Medium` | `High` |
/// |---|---|---|---|
/// | mesh cells per side | 48 | 96 | 160 |
/// | fine ripple octaves | 1 | 2 | 3 |
/// | refraction (bending) | no | yes | yes |
/// | screen-space reflection steps | 0 (sky only) | 12 | 24 |
/// | planar reflection size | quarter of the window | half | half |
/// | contact ripple field | 64² | 128² | 256² |
///
/// Every preset evaluates all waves, so the CPU height query matches the
/// drawn surface at each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WaterQuality {
    /// For weak GPUs and the web: sky reflections, no bending, few vertices.
    Low,
    /// The default.
    #[default]
    Medium,
    /// More vertices, ripple detail and reflection steps.
    High,
}

/// The numbers behind a [`WaterQuality`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct QualitySpec {
    pub cells: u32,
    pub octaves: u32,
    pub refraction: bool,
    pub ssr_steps: u32,
    pub planar_scale: f32,
    pub ripple_texels: u32,
}

impl WaterQuality {
    pub(crate) fn spec(self) -> QualitySpec {
        match self {
            WaterQuality::Low => QualitySpec {
                cells: 48,
                octaves: 1,
                refraction: false,
                ssr_steps: 0,
                planar_scale: 0.25,
                ripple_texels: 64,
            },
            WaterQuality::Medium => QualitySpec {
                cells: 96,
                octaves: 2,
                refraction: true,
                ssr_steps: 12,
                planar_scale: 0.5,
                ripple_texels: 128,
            },
            WaterQuality::High => QualitySpec {
                cells: 160,
                octaves: 3,
                refraction: true,
                ssr_steps: 24,
                planar_scale: 0.5,
                ripple_texels: 256,
            },
        }
    }
}

/// What the water reflects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WaterReflection {
    /// Only the sky (whatever draws it: the atmosphere, a sky shader or
    /// the flat sky colour) and the sun's glint. Free.
    Sky,
    /// What is on screen, found by marching the reflected ray over the
    /// depth buffer in the water's own shader, falling back to the sky
    /// where the ray leaves the screen. No extra pass. `Low` quality
    /// reflects the sky only.
    #[default]
    ScreenSpace,
    /// A second camera mirrored under the water level draws the world
    /// into a render target each frame (a [`TargetCamera::reflection`]):
    /// exact for still water, also off screen, but it draws the scene
    /// again. Waves are approximated by bending the mirror image.
    Planar,
}

/// A current that varies over a river: one velocity per texel, laid over
/// the water's whole area (texel (0, 0) at its −x, −z corner). The shader
/// reads it as a data texture; the CPU keeps a copy, so floating bodies
/// drift with it.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::water::FlowMap;
/// // Fast in the middle of the channel, still at its banks.
/// let flow = FlowMap::from_fn(16, 16, 2.0, |uv| vec2(0.0, 2.0 * (1.0 - (uv.x * 2.0 - 1.0).powi(2))));
/// assert!(flow.at(vec2(0.5, 0.5)).y > 1.9);
/// assert!(flow.at(vec2(0.0, 0.5)).y < 0.3);
/// ```
#[derive(Debug, Clone)]
pub struct FlowMap {
    pub(crate) width: u32,
    pub(crate) height: u32,
    max_speed: f32,
    texels: Arc<Vec<Vec2>>,
}

impl PartialEq for FlowMap {
    fn eq(&self, other: &Self) -> bool {
        // Copies share their texels: usually nothing to compare.
        (self.width, self.height, self.max_speed) == (other.width, other.height, other.max_speed)
            && (Arc::ptr_eq(&self.texels, &other.texels) || self.texels == other.texels)
    }
}

/// A flow map in a file: its texels as [`FlowMap::from_rgba`] takes them,
/// red and green only.
#[derive(Serialize, Deserialize)]
struct SavedFlowMap {
    width: u32,
    height: u32,
    max_speed: f32,
    texels: Vec<u8>,
}

impl Serialize for FlowMap {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let speeds = self.texels.iter().flat_map(|v| [v.x, v.y]);
        SavedFlowMap {
            width: self.width,
            height: self.height,
            max_speed: self.max_speed,
            texels: speeds.map(|v| encode(v / self.max_speed)).collect(),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for FlowMap {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let map = SavedFlowMap::deserialize(d)?;
        let size = u64::from(map.width) * u64::from(map.height);
        if size == 0 || size * 2 != map.texels.len() as u64 || map.max_speed.is_nan() || map.max_speed <= 0.0 {
            return Err(serde::de::Error::custom(
                "a flow map needs a size above zero, two bytes per texel and a positive max_speed",
            ));
        }
        let texels = map.texels.as_chunks::<2>().0.iter();
        Ok(Self {
            width: map.width,
            height: map.height,
            max_speed: map.max_speed,
            texels: Arc::new(
                texels
                    .map(|&[x, z]| Vec2::new(decode(x), decode(z)) * map.max_speed)
                    .collect(),
            ),
        })
    }
}

impl FlowMap {
    /// A `width` x `height` map whose texel at `uv` (0 to 1 over the area,
    /// texel centres) holds `f(uv)`, in m/s along x and z. Speeds above
    /// `max_speed` are clamped to it (the texture stores velocities in
    /// steps of `max_speed / 127`).
    ///
    /// # Panics
    ///
    /// If either size is zero or `max_speed` isn't positive.
    #[must_use]
    pub fn from_fn(width: u32, height: u32, max_speed: f32, f: impl Fn(Vec2) -> Vec2) -> Self {
        assert!(
            width > 0 && height > 0 && max_speed > 0.0,
            "ponko: FlowMap needs a size above zero and a positive max_speed"
        );
        let texels = (0..width * height)
            .map(|i| {
                let uv = Vec2::new(
                    ((i % width) as f32 + 0.5) / width as f32,
                    ((i / width) as f32 + 0.5) / height as f32,
                );
                f(uv).clamp_length_max(max_speed)
            })
            .map(|v| quantize(v, max_speed))
            .collect();
        Self {
            width,
            height,
            max_speed,
            texels: Arc::new(texels),
        }
    }

    /// A map read from RGBA8 texels (as an image file holds them): red is
    /// the speed along x and green along z, 128 meaning still and 0 / 255
    /// `-max_speed` / `+max_speed`.
    ///
    /// # Panics
    ///
    /// If `rgba` isn't `width * height * 4` bytes, or `max_speed` isn't positive.
    #[must_use]
    pub fn from_rgba(width: u32, height: u32, max_speed: f32, rgba: &[u8]) -> Self {
        assert!(
            rgba.len() == (width * height * 4) as usize && max_speed > 0.0 && width > 0 && height > 0,
            "ponko: FlowMap::from_rgba needs width * height * 4 bytes and a positive max_speed"
        );
        let texels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| Vec2::new(decode(p[0]), decode(p[1])) * max_speed)
            .collect();
        Self {
            width,
            height,
            max_speed,
            texels: Arc::new(texels),
        }
    }

    /// The fastest the map can say, in m/s.
    #[must_use]
    pub fn max_speed(&self) -> f32 {
        self.max_speed
    }

    /// The velocity at `uv` (0 to 1 over the area), filtered between
    /// texels as the GPU filters it.
    #[must_use]
    pub fn at(&self, uv: Vec2) -> Vec2 {
        let (w, h) = (self.width as i32, self.height as i32);
        let x = uv.x * self.width as f32 - 0.5;
        let y = uv.y * self.height as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |tx: i32, ty: i32| self.texels[(ty.clamp(0, h - 1) * w + tx.clamp(0, w - 1)) as usize];
        let (x0, y0) = (x0 as i32, y0 as i32);
        let top = texel(x0, y0).lerp(texel(x0 + 1, y0), fx);
        let bottom = texel(x0, y0 + 1).lerp(texel(x0 + 1, y0 + 1), fx);
        top.lerp(bottom, fy)
    }

    /// The texels as RGBA8, as the texture stores them.
    pub(crate) fn rgba(&self) -> Vec<u8> {
        self.texels
            .iter()
            .flat_map(|v| [encode(v.x / self.max_speed), encode(v.y / self.max_speed), 0, 255])
            .collect()
    }
}

fn encode(v: f32) -> u8 {
    (v.clamp(-1.0, 1.0) * 127.0 + 128.0).round() as u8
}

fn decode(b: u8) -> f32 {
    (f32::from(b) - 128.0) / 127.0
}

/// `v` as the texture will hold it.
fn quantize(v: Vec2, max: f32) -> Vec2 {
    Vec2::new(decode(encode(v.x / max)), decode(encode(v.y / max))) * max
}

/// The strength and the width of the sun's glint on a water body (the
/// bright, broken pillar a low sun draws over wavy water), and, if set,
/// how a low sun softens it. The default is the look the water has always
/// had. Give one to [`Water::spawn_with_glint`], or change it on running
/// water with [`Water::set_glint`] (the next frame shows it; nothing is
/// rebuilt).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::water::{LowSunGlint, Water, WaterDesc, WaterGlint};
/// # Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
/// // A softer, wider glint for a low sun over a sea.
/// let glint = WaterGlint::new(0.4, 300.0);
/// let sea = Water::spawn_with_glint(ctx, WaterDesc::sea(0.0, vec2(1.0, 0.0), 1.2), glint);
/// assert_eq!(ctx.world.get::<Water>(sea).unwrap().glint(), glint);
/// // Or the default glint at noon, easing to a broad shimmer at sunset.
/// let dusk = WaterGlint::default().with_low_sun(LowSunGlint::default());
/// ctx.world.get_mut::<Water>(sea).unwrap().set_glint(dusk);
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterGlint {
    /// How strong the glint is: 1 is the default look, 0 removes it, a
    /// lower value softens it. Not negative (a negative value is 0, one
    /// that isn't finite is 1).
    pub strength: f32,
    /// How tight the glint is: the exponent of its highlight, 600 by
    /// default. A lower value spreads the same light over a wider patch of
    /// surface, so the glint gets wider and its peak dimmer; a higher one
    /// narrows it and brightens its peak. Held between 1 and 20000 (one
    /// that isn't finite is 600).
    pub sharpness: f32,
    /// What a low sun does to the glint: below an elevation it eases
    /// towards a wider, dimmer glint. `None` (the default): the glint is
    /// the same whatever the sun's height.
    pub low_sun: Option<LowSunGlint>,
}

impl Default for WaterGlint {
    /// The glint the water has always had: strength 1, sharpness 600, the
    /// same at every sun height.
    fn default() -> Self {
        Self {
            strength: 1.0,
            sharpness: Self::SHARPNESS,
            low_sun: None,
        }
    }
}

impl WaterGlint {
    /// The default [`sharpness`](Self::sharpness).
    const SHARPNESS: f32 = 600.0;
    /// The glint's peak brightness at the default strength and sharpness,
    /// as a multiple of the sun's light.
    const PEAK: f32 = 60.0;

    /// A glint of `strength` (1 the default look, 0 none) and `sharpness`
    /// (the exponent of its highlight, 600 by default: lower is wider and
    /// dimmer, higher narrower and brighter), the same at every sun height.
    #[must_use]
    pub fn new(strength: f32, sharpness: f32) -> Self {
        Self {
            strength,
            sharpness,
            low_sun: None,
        }
    }

    /// The same glint, eased towards `low_sun`'s while the sun is low.
    #[must_use]
    pub fn with_low_sun(self, low_sun: LowSunGlint) -> Self {
        Self {
            low_sun: Some(low_sun),
            ..self
        }
    }

    /// The exponent and the peak brightness as the shader gets them. A
    /// value that isn't finite is the default, a negative strength is 0 and
    /// the exponent is held between 1 and 20000. The peak goes with the
    /// exponent over the default (a normalized highlight), so a wider glint
    /// spreads about the same light and is dimmer in the middle.
    pub(crate) fn terms(self) -> (f32, f32) {
        let (power, strength) = (sharpness(self.sharpness), strength(self.strength));
        (power, Self::PEAK * strength * (power / Self::SHARPNESS))
    }

    /// The glint's two material input vectors (`custom_extra[0]` and
    /// `[1]` of the surface shader): the exponent, the peak and the
    /// strength with the sun high; a low sun's exponent and strength and
    /// the elevation below which they take over (in radians, 0: never).
    pub(crate) fn inputs(self) -> [Vec4; 2] {
        let (power, peak) = self.terms();
        let high = Vec4::new(power, peak, strength(self.strength), 0.0);
        let low = match self.low_sun {
            Some(low) => {
                let below = if low.elevation_degrees.is_finite() {
                    low.elevation_degrees.clamp(0.0, 90.0).to_radians()
                } else {
                    0.0
                };
                Vec4::new(sharpness(low.sharpness), strength(low.strength), below, 0.0)
            }
            None => Vec4::ZERO,
        };
        [high, low]
    }

    /// The exponent and the peak brightness the shader draws with when the
    /// sun is `elevation` degrees above the horizon (what the surface
    /// shader works out per frame from [`inputs`](Self::inputs)).
    #[cfg(test)]
    pub(crate) fn terms_at(self, elevation: f32) -> (f32, f32) {
        let [high, low] = self.inputs();
        let e = elevation.to_radians();
        let k = if low.z > 0.0 {
            let x = (e / low.z).clamp(0.0, 1.0);
            1.0 - x * x * (3.0 - 2.0 * x)
        } else {
            0.0
        };
        if k <= 0.0 {
            return (high.x, high.y);
        }
        let power = (high.x.log2() + (low.x.log2() - high.x.log2()) * k).exp2();
        let strength = high.z + (low.y - high.z) * k;
        (power, Self::PEAK * strength * (power / Self::SHARPNESS))
    }
}

/// A glint's exponent as the shader takes it.
fn sharpness(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(1.0, 20000.0)
    } else {
        WaterGlint::SHARPNESS
    }
}

/// A glint's strength as the shader takes it.
fn strength(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 1.0 }
}

/// How the sun's glint changes while the sun is low ([`WaterGlint::low_sun`]):
/// from [`elevation_degrees`](Self::elevation_degrees) above the horizon down to
/// the horizon it eases from the glint's own strength and sharpness to
/// these, smoothly, so a sunrise or a sunset lays a broad, soft shimmer
/// over the water instead of a narrow, burning column. Above that
/// elevation the glint is exactly its own.
///
/// ```
/// use ponko::water::{LowSunGlint, WaterGlint};
/// // Below 20 degrees, ease to a third of the strength and an exponent of 60.
/// let low = LowSunGlint::default().with_elevation_degrees(20.0).with_strength(0.33).with_sharpness(60.0);
/// let glint = WaterGlint::default().with_low_sun(low);
/// assert_eq!(glint.low_sun.unwrap().elevation_degrees, 20.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LowSunGlint {
    /// The sun's elevation, in degrees above the horizon, below which the
    /// glint starts to change (held between 0 and 90; 0 or one that isn't
    /// finite: never). Default 15.
    pub elevation_degrees: f32,
    /// The glint's strength with the sun on the horizon (as
    /// [`WaterGlint::strength`]). Default 0.6.
    pub strength: f32,
    /// The glint's sharpness with the sun on the horizon (as
    /// [`WaterGlint::sharpness`]: lower is wider). Default 60.
    pub sharpness: f32,
}

impl Default for LowSunGlint {
    /// Below 15 degrees, easing to strength 0.6 and sharpness 60 at the
    /// horizon: there the glint is about three times as wide as the default
    /// one, a seventeenth as bright at its peak, and gives off most of its
    /// light (0.6), spread out.
    fn default() -> Self {
        Self {
            elevation_degrees: 15.0,
            strength: 0.6,
            sharpness: 60.0,
        }
    }
}

impl LowSunGlint {
    /// The same, starting at this many degrees above the horizon.
    #[must_use]
    pub fn with_elevation_degrees(self, degrees: f32) -> Self {
        Self {
            elevation_degrees: degrees,
            ..self
        }
    }

    /// The same, reaching `strength` at the horizon.
    #[must_use]
    pub fn with_strength(self, strength: f32) -> Self {
        Self { strength, ..self }
    }

    /// The same, reaching `sharpness` at the horizon.
    #[must_use]
    pub fn with_sharpness(self, sharpness: f32) -> Self {
        Self { sharpness, ..self }
    }
}

/// Everything about one body of water. Start from [`WaterDesc::lake`],
/// [`WaterDesc::river`] or [`WaterDesc::sea`] and change what you like.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::water::{WaterDesc, WaterQuality, WaterReflection};
/// let pond = WaterDesc::lake(vec2(0.0, 0.0), vec2(40.0, 30.0), 1.5)
///     .with_quality(WaterQuality::High)
///     .with_reflection(WaterReflection::Planar);
/// assert_eq!(pond.level, 1.5);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterDesc {
    /// The rest height of the surface, in metres.
    pub level: f32,
    /// The middle of the water's area on the ground (x, z). On an entity
    /// with a [`d3::Transform`](crate::d3::Transform) this and the level
    /// are the position of that.
    pub center: Vec2,
    /// How far the area reaches along x and z, in metres. The mesh covers
    /// it; shores hide its edges.
    pub size: Vec2,
    /// The mesh moves with the camera and covers everything (a sea to the
    /// horizon): `center` and the area are then ignored, and `size` is how
    /// far the waves have a shape, its vertices dense near the camera. A
    /// last ring around that goes on for 30 km.
    pub follow_camera: bool,
    /// The waves.
    pub waves: Waves,
    /// Strength of fine wind ripples in the surface normal. 1 is the
    /// default. Set to 0 for smooth reflections without changing the waves,
    /// contact ripples or CPU height samples.
    pub wind_ripple_strength: f32,
    /// A current, in m/s along x and z, where there is no flow map.
    pub flow: Vec2,
    /// A current that varies over the area (rivers). Wins over `flow`.
    pub flow_map: Option<FlowMap>,
    /// How much of each colour channel the water swallows per metre of
    /// light path (red goes first in real water). Higher is murkier.
    pub absorption: Vec3,
    /// The water's own colour: what light scattered inside it looks like,
    /// where the bottom is out of sight.
    pub scatter: Color,
    /// How much foam: 0 none, 1 the default.
    pub foam: f32,
    /// How far from the shore foam reaches, as depth in metres.
    pub shore_foam: f32,
    /// How deep the bottom can be seen from above, in metres: it fades into
    /// the water's own colour on the way down there. Hides where the ground
    /// under a sea ends. 0, the default, is as deep as `absorption` lets it.
    pub bottom_shows: f32,
    /// How strongly the surface bends what is under it (0: not at all).
    pub refraction: f32,
    /// What the surface reflects.
    pub reflection: WaterReflection,
    /// How much work the shader and passes do.
    pub quality: WaterQuality,
    /// Contact ripples ([`Water::touch`]): a ripple simulation over a
    /// square of `ripple_area` metres around `center` (around the camera
    /// with [`follow_camera`](Self::follow_camera)), in a compute pass, or
    /// on the CPU on a GPU without compute shaders (WebGL2).
    pub ripples: bool,
    /// The side of the ripple square, in metres.
    pub ripple_area: f32,
    /// The underwater screen effect, when the camera dips below.
    pub underwater: bool,
}

/// A lake of 20 by 20 metres around the origin.
impl Default for WaterDesc {
    fn default() -> Self {
        Self::lake(Vec2::ZERO, Vec2::splat(20.0), 0.0)
    }
}

impl WaterDesc {
    /// A still lake: light ripples, clear greenish water, screen-space
    /// reflections, shoreline foam and contact ripples.
    #[must_use]
    pub fn lake(center: Vec2, size: Vec2, level: f32) -> Self {
        Self {
            level,
            center,
            size,
            follow_camera: false,
            waves: Waves::lake(Vec2::new(1.0, 0.3), 0.06),
            wind_ripple_strength: 1.0,
            flow: Vec2::ZERO,
            flow_map: None,
            absorption: Vec3::new(0.45, 0.12, 0.09),
            scatter: Color::rgb(0.02, 0.16, 0.14),
            foam: 1.0,
            shore_foam: 0.25,
            bottom_shows: 0.0,
            refraction: 1.0,
            reflection: WaterReflection::ScreenSpace,
            quality: WaterQuality::Medium,
            ripples: true,
            ripple_area: size.x.max(size.y).min(64.0),
            underwater: true,
        }
    }

    /// A river: a lake whose water runs at `flow` (m/s along x and z),
    /// carrying the ripples and foam downstream, murkier, without waves.
    #[must_use]
    pub fn river(center: Vec2, size: Vec2, level: f32, flow: Vec2) -> Self {
        Self {
            waves: Waves::none(),
            flow,
            absorption: Vec3::new(0.6, 0.25, 0.2),
            scatter: Color::rgb(0.05, 0.14, 0.1),
            shore_foam: 0.35,
            ..Self::lake(center, size, level)
        }
    }

    /// An open sea to the horizon at `level`: [`Waves::sea`] from `wind`,
    /// `height` metres from trough to crest, deep blue water, crest foam,
    /// a mesh that follows the camera.
    #[must_use]
    pub fn sea(level: f32, wind: Vec2, height: f32) -> Self {
        Self {
            level,
            center: Vec2::ZERO,
            size: Vec2::splat(1500.0),
            follow_camera: true,
            waves: Waves::sea(wind, height),
            wind_ripple_strength: 1.0,
            flow: Vec2::ZERO,
            flow_map: None,
            absorption: Vec3::new(0.35, 0.07, 0.04),
            scatter: Color::rgb(0.0, 0.06, 0.12),
            foam: 1.0,
            shore_foam: 0.5,
            bottom_shows: 0.0,
            refraction: 1.0,
            reflection: WaterReflection::ScreenSpace,
            quality: WaterQuality::Medium,
            ripples: true,
            ripple_area: 48.0,
            underwater: true,
        }
    }

    /// The same water at another quality.
    #[must_use]
    pub fn with_quality(self, quality: WaterQuality) -> Self {
        Self { quality, ..self }
    }

    /// The same water reflecting `reflection`.
    #[must_use]
    pub fn with_reflection(self, reflection: WaterReflection) -> Self {
        Self { reflection, ..self }
    }

    /// The same water with these waves.
    #[must_use]
    pub fn with_waves(self, waves: Waves) -> Self {
        Self { waves, ..self }
    }

    /// The same water with a flow map over its area.
    #[must_use]
    pub fn with_flow_map(self, flow_map: FlowMap) -> Self {
        Self {
            flow_map: Some(flow_map),
            ..self
        }
    }

    /// The same water, whose bottom can be seen `metres` deep from above
    /// (see [`bottom_shows`](Self::bottom_shows)).
    #[must_use]
    pub fn with_bottom_shows(self, metres: f32) -> Self {
        Self {
            bottom_shows: metres,
            ..self
        }
    }

    /// The same water, coloured: `scatter` its own colour, `absorption`
    /// how fast it swallows each channel per metre.
    #[must_use]
    pub fn with_color(self, scatter: Color, absorption: Vec3) -> Self {
        Self {
            scatter,
            absorption,
            ..self
        }
    }

    /// Whether ground point `at` (x, z) is in the water's area.
    #[must_use]
    pub fn contains(&self, at: Vec2) -> bool {
        self.follow_camera || (at - self.center).abs().cmple(self.size * 0.5).all()
    }

    /// The current at ground point `at`, in m/s along x and z.
    #[must_use]
    pub fn flow_at(&self, at: Vec2) -> Vec2 {
        match &self.flow_map {
            Some(map) => map.at((at - self.center) / self.size.max(Vec2::splat(1e-3)) + 0.5),
            None => self.flow,
        }
    }

    /// The surface's height at ground point `at` at time `t`.
    fn height_at(&self, at: Vec2, t: f32) -> f32 {
        self.level + self.waves.height_at(at, t)
    }

    /// The same water in coordinates moved by `-delta`, for a world origin
    /// shift.
    fn shift_origin(&mut self, delta: DVec3) {
        let d = delta.as_vec3();
        self.center -= Vec2::new(d.x, d.z);
        self.level -= d.y;
        self.waves.shift_origin(DVec2::new(delta.x, delta.z));
    }

    /// Whether the parts made for `other` can draw this one, besides what
    /// running water can change (its look, quality and reflection).
    fn same_shape(&self, other: &Self) -> bool {
        // Every field by name, so that a new one isn't forgotten.
        let Self {
            level,
            center,
            size,
            follow_camera,
            waves,
            wind_ripple_strength,
            flow,
            flow_map,
            absorption: _,
            scatter: _,
            foam: _,
            shore_foam: _,
            bottom_shows: _,
            refraction,
            reflection: _,
            quality: _,
            ripples,
            ripple_area,
            underwater,
        } = self;
        let place =
            (*level, *center, *size, *follow_camera) == (other.level, other.center, other.size, other.follow_camera);
        let kit = (*refraction, *ripples, *ripple_area, *underwater)
            == (other.refraction, other.ripples, other.ripple_area, other.underwater);
        let wind = *wind_ripple_strength == other.wind_ripple_strength;
        place && kit && wind && *flow == other.flow && *flow_map == other.flow_map && *waves == other.waves
    }

    /// The ripple square around `center`: its -x, -z corner, its side, and
    /// how strongly its ripples show.
    fn ripple_region(&self, center: Vec2) -> Vec4 {
        let side = self.ripple_area.max(1.0);
        Vec4::new(center.x - side / 2.0, center.y - side / 2.0, side, 1.0)
    }
}

/// The handles one water body owns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WaterParts {
    pub shader: Shader,
    pub material: Material,
    pub mesh: Mesh,
    pub flow: Option<TextureArray>,
    pub reflection: Option<RenderTarget>,
    pub ripples: Option<RippleParts>,
    pub underwater: Option<(Effect, Material)>,
    pub spectrum: Option<SpectrumParts>,
}

/// The contact ripple simulation's handles. `compute` is `None` where
/// the CPU runs the simulation (no compute shaders) and uploads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RippleParts {
    pub compute: Option<Compute>,
    pub target: RenderTarget,
    /// The values of the frame's steps, one each, in order.
    pub materials: [Material; ripples::MAX_STEPS],
}

/// The most FFT passes a spectrum takes: the spectrum, then eight stages
/// along x and eight along z (256 texels across).
pub(crate) const MAX_SPECTRUM_PASSES: usize = 17;

/// The handles of waves from a spectrum: the field the surface reads, and
/// on the GPU path its start and its passes (`gpu` is `None` where the CPU
/// works the field out and uploads it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpectrumParts {
    pub field: RenderTarget,
    pub gpu: Option<SpectrumPasses>,
}

/// The spectrum's GPU passes: the start texture, the two shaders and a
/// material per pass (`count` of them, the spectrum's first).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpectrumPasses {
    pub start: RenderTarget,
    pub spectrum: Compute,
    pub butterfly: Compute,
    pub materials: [Material; MAX_SPECTRUM_PASSES],
    pub count: usize,
}

/// How many ripple contacts one step of the simulation takes; more wait
/// for the next steps.
const CONTACTS_PER_STEP: usize = 3;
/// How many contacts may wait; older ones are dropped past it.
const MAX_WAITING_CONTACTS: usize = 64;

/// One body of water (a component, on the entity [`Water::spawn`] makes).
///
/// The surface's height at a point and time is
/// [`level`](WaterDesc::level) plus the waves', on the CPU as on the GPU,
/// at the time [`drawn_time`](Water::drawn_time) gives: the simulation's
/// clock, which `float_bodies` runs on too, so what floats rides the waves
/// on screen, and a pause freezes both.
///
/// On an entity with a [`d3::Transform`](crate::d3::Transform) it is where
/// that is: its position is the middle of the area and the level. That is
/// how water in a level is placed.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::water::{Water, WaterDesc};
///
/// Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
///     let sea = Water::spawn(ctx, WaterDesc::sea(0.0, vec2(-0.8, 0.5), 1.2));
///     let water = ctx.world.get::<Water>(sea).unwrap();
///     // Where the waves are at this moment under a boat at (10, 4):
///     let height = water.height_at(vec2(10.0, 4.0), water.drawn_time(&ctx.time));
///     assert!(height.abs() < 2.0);
/// });
/// ```
///
/// It says what the water is, and that is what a world's saves, scenes and
/// hashes hold. What draws it (its mesh, textures and passes) belongs to
/// each game that runs: [`update_water`] makes it when it is missing, after
/// a load or for a player who joined, and draws it with an entity of its
/// own ([`World::spawn_derived`](ponko_ecs::World::spawn_derived)).
#[derive(Debug, Clone, Component, Serialize, Deserialize)]
#[serde(from = "SavedWater", into = "SavedWater")]
pub struct Water {
    /// Shared with the world's snapshots.
    desc: Arc<WaterDesc>,
    /// The sun's glint it draws.
    glint: WaterGlint,
    /// Ripple contacts waiting for the simulation: x, z, radius, strength.
    contacts: Vec<Vec4>,
    /// How many contacts [`Water::touch`] accepted since the water was made.
    contacts_started: u64,
    /// The middle of the ripple square: `center`, or near the camera with
    /// `follow_camera`, moved by whole texels.
    ripple_center: Vec2,
    /// The world origin its numbers are in (see [`ponko::origin`](crate::origin)):
    /// its update follows a shift by itself.
    origin: DVec3,
    drawing: Drawing,
}

/// [`Water`] in a file.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct SavedWater {
    desc: WaterDesc,
    glint: WaterGlint,
    /// The world origin `desc` is in.
    origin: DVec3,
}

impl From<SavedWater> for Water {
    fn from(saved: SavedWater) -> Self {
        let mut water = Water::new(saved.desc);
        water.glint = saved.glint;
        water.origin = saved.origin;
        water
    }
}

impl From<Water> for SavedWater {
    fn from(water: Water) -> Self {
        SavedWater {
            desc: Arc::unwrap_or_clone(water.desc),
            glint: water.glint,
            origin: water.origin,
        }
    }
}

/// What draws a [`Water`] in this game, once it was made. The world's
/// snapshots share it, so a rollback draws on with the same.
#[derive(Clone, Default)]
struct Drawing(Arc<Mutex<DrawingState>>);

#[derive(Default)]
struct DrawingState {
    drawn: Option<Box<Drawn>>,
    /// Making it failed, and the error was printed.
    failed: bool,
}

impl Drawing {
    fn get(&self) -> MutexGuard<'_, DrawingState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for Drawing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Drawing").field(&self.parts()).finish()
    }
}

impl Drawing {
    fn parts(&self) -> Option<WaterParts> {
        self.get().drawn.as_ref().map(|d| d.parts)
    }
}

/// On the derived entity that shows a water's surface: the material it is
/// drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Component)]
#[component(no_reflect)]
pub(crate) struct WaterSurface(Material);

/// All that draws one body of water, and how far that is.
pub(crate) struct Drawn {
    /// The water it draws. `None` before it is spawned.
    body: Option<Entity>,
    /// What it was made for, as the GPU has it.
    desc: WaterDesc,
    glint: WaterGlint,
    /// Whether the look changed since the materials were last given to the
    /// GPU.
    look_changed: bool,
    parts: WaterParts,
    /// The surface material as last given to the GPU.
    surface: MaterialDesc,
    /// The water's waiting contacts, while it is updated.
    contacts: Vec<Vec4>,
    /// The ripple simulation, where the CPU runs it (no compute shaders).
    cpu_ripples: Option<ripples::CpuRipples>,
    /// The spectrum's field as uploaded, where the CPU works it out.
    field_upload: Vec<u16>,
    /// As the water's.
    ripple_center: Vec2,
    /// The ripple simulation's step the field is at (see [`ripple_step`]).
    /// `None` before the first frame.
    ripple_step: Option<i64>,
    /// Whether the underwater effect is in the frame's passes now.
    under: bool,
    /// The ripple steps' values as last given to the GPU (the GPU tests
    /// hand them to their renderer).
    ripple_sent: [Option<MaterialDesc>; ripples::MAX_STEPS],
    /// The steps the spectrum's field was last drawn between, and whether
    /// the CPU's upload blended their moments: a paused game draws the
    /// same field again, so nothing is worked out or sent.
    field_drawn: Option<(spectrum::DrawnSteps, bool)>,
    /// The times waves of the wave table are drawn at, as the materials
    /// hold them: this frame's and the last one's. `None` before the first.
    waves_drawn: Option<[f32; 2]>,
    /// The world origin its numbers are in.
    origin: DVec3,
}

impl Water {
    /// Makes a body of water and spawns it: its mesh, material, shader and
    /// the passes it needs. The game keeps it up to date.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::water::{Water, WaterDesc};
    /// Game::new("pond", 320, 180).run_headless_with(2, |ctx| {
    ///     let pond = Water::spawn(ctx, WaterDesc::lake(Vec2::ZERO, vec2(20.0, 20.0), 0.0));
    ///     let water = ctx.world.get::<Water>(pond).unwrap();
    ///     assert_eq!(water.height_at(vec2(1.0, 2.0), 0.0).round(), 0.0);
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If its shaders don't compile (a bug: they are tested on every
    /// backend), or the GPU can't make its render targets.
    #[track_caller]
    pub fn spawn(ctx: &mut Ctx, desc: WaterDesc) -> Entity {
        Self::try_spawn(ctx, desc).or_panic()
    }

    /// [`spawn`](Self::spawn) with the sun's glint set by `glint`.
    ///
    /// # Panics
    ///
    /// As [`spawn`](Self::spawn).
    #[track_caller]
    pub fn spawn_with_glint(ctx: &mut Ctx, desc: WaterDesc, glint: WaterGlint) -> Entity {
        Self::try_spawn_with_glint(ctx, desc, glint).or_panic()
    }

    /// [`spawn`](Self::spawn) with errors as values.
    ///
    /// # Errors
    ///
    /// What making its shaders, textures or render targets returned. On a
    /// GPU without compute shaders (WebGL2) the ripples are left out
    /// instead of failing.
    pub fn try_spawn(ctx: &mut Ctx, desc: WaterDesc) -> Result<Entity, crate::error::Error> {
        Self::try_spawn_with_glint(ctx, desc, WaterGlint::default())
    }

    /// [`spawn_with_glint`](Self::spawn_with_glint) with errors as values.
    ///
    /// # Errors
    ///
    /// As [`try_spawn`](Self::try_spawn).
    pub fn try_spawn_with_glint(
        ctx: &mut Ctx,
        desc: WaterDesc,
        glint: WaterGlint,
    ) -> Result<Entity, crate::error::Error> {
        let mut water = Self::new(desc);
        water.glint = glint;
        water.origin = ctx.gfx.world_origin().position();
        let drawn = Drawn::make(ctx, &water.desc, glint)?;
        water.ripple_center = drawn.ripple_center;
        let (parts, at) = (drawn.parts, drawn.position(ctx));
        let drawing = water.drawing.clone();
        drawing.get().drawn = Some(Box::new(drawn));
        let entity = ctx.world.spawn((water,));
        if let Some(drawn) = &mut drawing.get().drawn {
            drawn.body = Some(entity);
        }
        show_surface(&mut ctx.world, None, &parts, at, crate::camera::RenderLayers::default());
        Ok(entity)
    }

    /// Water as `desc` says, to spawn as a component where there is no
    /// [`Ctx`], such as in a command buffer or a prefab. [`update_water`]
    /// makes what draws it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::water::{Water, WaterDesc};
    /// Game::new("pond", 320, 180).run_headless_with(1, |ctx| {
    ///     let pond = Water::new(WaterDesc::lake(Vec2::ZERO, vec2(20.0, 20.0), 1.5));
    ///     assert_eq!(pond.desc().level, 1.5);
    ///     ctx.world.spawn((pond,));
    /// });
    /// ```
    #[must_use]
    pub fn new(desc: WaterDesc) -> Self {
        Self {
            ripple_center: desc.center,
            desc: Arc::new(desc),
            glint: WaterGlint::default(),
            contacts: Vec::with_capacity(MAX_WAITING_CONTACTS),
            contacts_started: 0,
            origin: DVec3::ZERO,
            drawing: Drawing::default(),
        }
    }

    /// Follows the world origin to `origin` (see [`ponko::origin`](crate::origin)).
    fn follow_origin(&mut self, origin: DVec3) {
        let delta = origin - self.origin;
        if delta == DVec3::ZERO {
            return;
        }
        self.origin = origin;
        Arc::make_mut(&mut self.desc).shift_origin(delta);
        let d = delta.as_vec3();
        for c in &mut self.contacts {
            c.x -= d.x;
            c.y -= d.z;
        }
        self.ripple_center -= Vec2::new(d.x, d.z);
    }

    /// Goes to `position`, its entity's: the middle of the area, and the level.
    pub(crate) fn go_to(&mut self, position: Vec3) {
        let center = Vec2::new(position.x, position.z);
        if (self.desc.center, self.desc.level) == (center, position.y) || !position.is_finite() {
            return;
        }
        self.ripple_center += center - self.desc.center;
        let desc = Arc::make_mut(&mut self.desc);
        (desc.center, desc.level) = (center, position.y);
    }

    /// What it is drawn with, if that was made.
    #[cfg(test)]
    pub(crate) fn parts(&self) -> WaterParts {
        self.drawing.parts().expect("the water is drawn")
    }

    /// The ripple steps' values as last given to the GPU.
    #[cfg(test)]
    pub(crate) fn ripple_sent(&self) -> [Option<MaterialDesc>; ripples::MAX_STEPS] {
        self.drawing
            .get()
            .drawn
            .as_ref()
            .expect("the water is drawn")
            .ripple_sent
    }

    /// The ripple square as it is drawn: its -x, -z corner and side.
    #[cfg(test)]
    pub(crate) fn ripple_square(&self) -> Vec3 {
        let drawing = self.drawing.get();
        drawing.drawn.as_ref().expect("the water is drawn").surface.custom[3].truncate()
    }

    /// What the surface's shader reads as `custom_extra`.
    #[cfg(test)]
    pub(crate) fn surface_inputs(&self) -> Option<crate::render::MaterialInputs> {
        let drawing = self.drawing.get();
        drawing
            .drawn
            .as_ref()
            .expect("the water is drawn")
            .surface
            .custom_inputs
    }

    /// Tells the water and what draws it that they followed the origin
    /// already.
    #[cfg(test)]
    pub(crate) fn pretend_followed(&mut self, origin: DVec3) {
        self.origin = origin;
        self.drawing.get().drawn.as_mut().expect("the water is drawn").origin = origin;
    }

    /// What a simulation reads of it: the rest is looks.
    pub(crate) fn simulated(&self) -> impl Serialize + '_ {
        let d = &*self.desc;
        (
            d.level,
            d.center,
            d.size,
            d.follow_camera,
            d.flow,
            &d.flow_map,
            &d.waves,
        )
    }

    /// What it was made from.
    #[must_use]
    pub fn desc(&self) -> &WaterDesc {
        &self.desc
    }

    /// The sun's glint it draws (the default one for water spawned by
    /// [`spawn`](Self::spawn), until [`set_glint`](Self::set_glint)).
    #[must_use]
    pub fn glint(&self) -> WaterGlint {
        self.glint
    }

    /// Changes the water's colour on running water: `scatter` its own
    /// colour, `absorption` how fast it swallows each channel per metre (as
    /// [`WaterDesc::with_color`]). The next frame's update by
    /// [`update_water`] gives the surface and the underwater view their new
    /// values: a write of a few bytes to the GPU, nothing rebuilt, so it
    /// can change every frame (a sea going from a midday blue to a dusk
    /// teal). [`desc`](Self::desc) has the new values at once.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::water::{Water, WaterDesc};
    /// Game::new("sea", 320, 180).run_headless_with(1, |ctx| {
    ///     let sea = Water::spawn(ctx, WaterDesc::sea(0.0, vec2(1.0, 0.0), 1.2));
    ///     let dusk = Color::rgb(0.02, 0.1, 0.09);
    ///     ctx.world.get_mut::<Water>(sea).unwrap().set_color(dusk, vec3(0.4, 0.08, 0.06));
    ///     assert_eq!(ctx.world.get::<Water>(sea).unwrap().desc().scatter, dusk);
    /// });
    /// ```
    pub fn set_color(&mut self, scatter: Color, absorption: Vec3) {
        if (self.desc.scatter, self.desc.absorption) != (scatter, absorption) {
            let desc = Arc::make_mut(&mut self.desc);
            desc.scatter = scatter;
            desc.absorption = absorption;
        }
    }

    /// Changes how much foam running water has: `foam` (0 none, 1 the
    /// default) and `shore_foam`, how deep the water is where shore foam
    /// ends, in metres (as [`WaterDesc::foam`] and
    /// [`WaterDesc::shore_foam`]). Shown from the next frame, as
    /// [`set_color`](Self::set_color).
    pub fn set_foam(&mut self, foam: f32, shore_foam: f32) {
        if (self.desc.foam, self.desc.shore_foam) != (foam, shore_foam) {
            let desc = Arc::make_mut(&mut self.desc);
            desc.foam = foam;
            desc.shore_foam = shore_foam;
        }
    }

    /// Changes the sun's glint on running water (see [`WaterGlint`]):
    /// shown from the next frame, as [`set_color`](Self::set_color).
    pub fn set_glint(&mut self, glint: WaterGlint) {
        self.glint = glint;
    }

    /// Its surface material (a custom shader on the engine's hooks). Change
    /// its look with [`set_color`](Self::set_color),
    /// [`set_foam`](Self::set_foam) and [`set_glint`](Self::set_glint):
    /// the water's update gives the material its values again after those.
    /// `None` until [`update_water`] made what draws the water: a frame after
    /// a load, and always where nothing is updated.
    #[must_use]
    pub fn material(&self) -> Option<Material> {
        self.drawing.parts().map(|p| p.material)
    }

    /// The mesh of its surface. `None` as [`material`](Self::material).
    #[must_use]
    pub fn mesh(&self) -> Option<Mesh> {
        self.drawing.parts().map(|p| p.mesh)
    }

    /// The render target its planar reflection is drawn into, if it has one.
    #[must_use]
    pub fn reflection_target(&self) -> Option<RenderTarget> {
        self.drawing.parts()?.reflection
    }

    /// The render target its contact ripples live in (red: height), if it has them.
    #[must_use]
    pub fn ripple_target(&self) -> Option<RenderTarget> {
        self.drawing.parts()?.ripples.map(|r| r.target)
    }

    /// Whether ground point `at` (x, z) is in its area.
    #[must_use]
    pub fn contains(&self, at: Vec2) -> bool {
        self.desc.contains(at)
    }

    /// The time the surface is drawn at this frame (seconds), to pass to
    /// [`height_at`](Self::height_at), [`sample`](Self::sample) and
    /// [`is_under`](Self::is_under) for what the player sees.
    ///
    /// All waves run on the simulation's clock, as floating bodies do:
    /// [`sim_time`](crate::time::Time::sim_time) plus
    /// [`fixed_alpha`](crate::time::Time::fixed_alpha) of a fixed step (for
    /// waves from a [spectrum](Waves::spectrum) taken within
    /// [`SPECTRUM_PERIOD`], after which that sea repeats). They stop while
    /// the game is paused, follow [`set_speed`](crate::time::Time::set_speed)
    /// and go to a save's time when it is loaded. Until then this is the
    /// frame's clock (the shaders' `frame.time.x`) to a microsecond.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::water::{Water, WaterDesc, WaveSpectrum, Waves};
    /// Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
    ///     let desc = WaterDesc::sea(0.0, vec2(8.0, 0.0), 1.0)
    ///         .with_waves(Waves::spectrum(WaveSpectrum::new(vec2(8.0, 0.0), 1.0).with_tile(64.0, 64)));
    ///     let sea = Water::spawn(ctx, desc);
    ///     let water = ctx.world.get::<Water>(sea).unwrap();
    ///     let t = water.drawn_time(&ctx.time);
    ///     assert_eq!(t, ctx.time.sim_time() as f32);
    ///     let seen = water.height_at(vec2(3.0, -2.0), t);
    ///     assert!(seen.abs() < water.desc().waves.max_height());
    /// });
    /// ```
    #[must_use]
    pub fn drawn_time(&self, time: &crate::time::Time) -> f32 {
        if self.desc.waves.spectrum_field().is_some() {
            drawn_steps(time).at
        } else {
            table_time(time)
        }
    }

    /// The surface's height at ground point `at` (x, z) at time `t`
    /// (seconds; [`drawn_time`](Self::drawn_time) is what the shader
    /// shows), in metres: the level plus the waves. Contact ripples are
    /// drawn only.
    #[must_use]
    pub fn height_at(&self, at: Vec2, t: f32) -> f32 {
        self.desc.height_at(at, t)
    }

    /// The surface at `at` (x, z) at time `t`: its height (level
    /// included), normal, the water's velocity (waves and current) and how
    /// squeezed it is.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::water::{Water, WaterDesc};
    /// Game::new("river", 320, 180).run_headless_with(0, |ctx| {
    ///     let river = Water::spawn(ctx, WaterDesc::river(Vec2::ZERO, vec2(8.0, 60.0), 0.0, vec2(0.0, 1.5)));
    ///     let water = ctx.world.get::<Water>(river).unwrap();
    ///     assert_eq!(water.sample(Vec2::ZERO, 0.0).velocity, vec3(0.0, 0.0, 1.5));
    /// });
    /// ```
    #[must_use]
    pub fn sample(&self, at: Vec2, t: f32) -> WaveSample {
        let mut s = self.desc.waves.sample(at, t);
        s.height += self.desc.level;
        let flow = self.desc.flow_at(at);
        s.velocity += Vec3::new(flow.x, 0.0, flow.y);
        s
    }

    /// Whether `point` is under the surface at time `t`.
    #[must_use]
    pub fn is_under(&self, point: Vec3, t: f32) -> bool {
        self.contains(Vec2::new(point.x, point.z)) && point.y < self.height_at(Vec2::new(point.x, point.z), t)
    }

    /// Starts a ring of ripples at `at` (x, z): `radius` metres across at
    /// first, `strength` how high (about metres; negative pulls the water
    /// down). Its rings spread at about 3 m/s on the simulation's clock.
    /// Three contacts start per step of the ripples (60 a second); more
    /// wait their turn. Does nothing without ripples or outside the ripple
    /// area: [`ripple_area`](WaterDesc::ripple_area) metres across, around
    /// the camera for water that follows it, else around its centre.
    pub fn touch(&mut self, at: Vec2, radius: f32, strength: f32) {
        if !self.desc.ripples || !radius.is_finite() || !strength.is_finite() {
            return;
        }
        let region = self.desc.ripple_region(self.ripple_center);
        let local = at - Vec2::new(region.x, region.y);
        if local.cmplt(Vec2::ZERO).any() || local.cmpgt(Vec2::splat(region.z)).any() {
            return;
        }
        if self.contacts.len() == MAX_WAITING_CONTACTS {
            self.contacts.remove(0);
        }
        self.contacts.push(Vec4::new(at.x, at.y, radius.max(0.05), strength));
        self.contacts_started += 1;
    }

    /// How many ripple contacts wait for a frame. The water's update in
    /// [`Phase::Late`](crate::game::Phase::Late) takes them, so a system after
    /// physics sees the ones the step started; for a test that only needs to
    /// know whether any started, see [`contacts_started`](Self::contacts_started).
    #[must_use]
    pub fn waiting_contacts(&self) -> usize {
        self.contacts.len()
    }

    /// How many ripple contacts have started since the water was made: the
    /// rings [`touch`](Self::touch) accepted, and floating bodies' crossings of
    /// the surface. Unlike [`waiting_contacts`](Self::waiting_contacts) the
    /// update doesn't drain it, so a test reads it once after the physics step
    /// instead of keeping the most of a count over every tick.
    #[must_use]
    pub fn contacts_started(&self) -> u64 {
        self.contacts_started
    }

    /// Whether the underwater effect is in the frame's passes now.
    #[must_use]
    pub fn shows_underwater(&self) -> bool {
        self.drawing.get().drawn.as_ref().is_some_and(|d| d.under)
    }
}

impl Drawn {
    /// Makes all that draws water as `desc` says: its mesh, material, shader
    /// and the passes it needs. It isn't shown yet ([`show_surface`]).
    fn make(ctx: &mut Ctx, desc: &WaterDesc, glint: WaterGlint) -> Result<Self, crate::error::Error> {
        let spec = desc.quality.spec();
        let flow = match &desc.flow_map {
            Some(map) => {
                Some(
                    ctx.gfx
                        .try_create_texture_array(map.width, map.height, &[&map.rgba()], TextureKind::Data)?,
                )
            }
            None => None,
        };
        let reflection = if desc.reflection == WaterReflection::Planar {
            let (w, h) = planar_size(ctx.window_size(), spec.planar_scale);
            Some(ctx.gfx.try_create_render_target(w, h)?)
        } else {
            None
        };
        // Without compute shaders (WebGL2) the CPU runs the ripples instead
        // (the pass would run there as a fragment pass, but the kit keeps
        // the CPU path it has always drawn with).
        let ripples = if desc.ripples {
            let compute = if ctx.gfx.computes_as_fragments() {
                None
            } else {
                kept::take(&mut ctx.gfx, "water ripples", shaders::RIPPLES).ok()
            };
            let target = ctx
                .gfx
                .try_create_render_target(spec.ripple_texels, spec.ripple_texels)?;
            let mut materials = [<Material as crate::handle::Handle>::NONE; ripples::MAX_STEPS];
            for material in &mut materials {
                *material = ctx.gfx.try_create_material(MaterialDesc::default())?;
            }
            Some(RippleParts {
                compute,
                target,
                materials,
            })
        } else {
            None
        };
        let spectrum = match desc.waves.spectrum_field() {
            Some(field) => Some(spawn_spectrum(ctx, field)?),
            None => None,
        };
        let has_ripples = ripples.is_some();
        let shader = kept::take(
            &mut ctx.gfx,
            "water surface",
            &shaders::surface(desc, reflection.is_some(), has_ripples),
        )?;
        let mut surface = surface_material(desc, glint, shader, reflection, ripples.map(|r| r.target), flow);
        surface.texture = spectrum.map(|s| s.field.texture());
        let material = ctx.gfx.try_create_material(surface)?;
        let data = water_mesh(desc);
        let mesh = ctx.gfx.try_create_mesh(&data, material)?;
        let (center, radius) = mesh_bounds(desc);
        ctx.gfx.set_mesh_gpu_bounds(mesh, center, radius);
        let underwater = if desc.underwater {
            let effect = kept::take(&mut ctx.gfx, "water underwater", &shaders::underwater(desc))?;
            let mut under = underwater_material(desc);
            under.texture = spectrum.map(|s| s.field.texture());
            let material = ctx.gfx.try_create_material(under)?;
            Some((effect, material))
        } else {
            None
        };
        if let Some(SpectrumParts { field, gpu: Some(gpu) }) = spectrum {
            ctx.scene3d
                .passes
                .compute
                .extend(gpu.materials[..gpu.count].iter().enumerate().map(|(i, &m)| {
                    ComputePass::new(if i == 0 { gpu.spectrum } else { gpu.butterfly }, field).with_material(m)
                }));
        }
        let parts = WaterParts {
            shader,
            material,
            mesh,
            flow,
            reflection,
            ripples,
            underwater,
            spectrum,
        };
        ctx.gfx.files3d.water_parts.push(parts);
        let mut drawn = Self::from_parts(desc.clone(), parts, surface);
        drawn.glint = glint;
        drawn.origin = ctx.gfx.world_origin().position();
        if desc.follow_camera {
            let camera = ctx.scene3d.camera.position;
            drawn.ripple_center = Vec2::new(camera.x, camera.z);
        }
        drawn.set_waves_drawn(&mut ctx.gfx, table_time(&ctx.time));
        Ok(drawn)
    }

    fn from_parts(desc: WaterDesc, parts: WaterParts, surface: MaterialDesc) -> Self {
        let cpu_ripples = parts
            .ripples
            .filter(|r| r.compute.is_none())
            .map(|r| ripples::CpuRipples::new(r.target.width()));
        Self {
            body: None,
            ripple_center: desc.center,
            desc,
            glint: WaterGlint::default(),
            look_changed: false,
            parts,
            surface,
            contacts: Vec::new(),
            cpu_ripples,
            field_upload: Vec::new(),
            ripple_step: None,
            under: false,
            ripple_sent: [None; ripples::MAX_STEPS],
            field_drawn: None,
            waves_drawn: None,
            origin: DVec3::ZERO,
        }
    }

    /// Where the surface's mesh goes now.
    fn position(&self, ctx: &Ctx) -> Vec3 {
        mesh_position(&self.desc, ctx.scene3d.camera.position, self.origin)
    }

    /// Follows `desc` and `glint` as the water has them now: a changed look
    /// goes to the materials at the next update, another quality or
    /// reflection is made in place. `false` if it has to be made anew.
    fn follow(&mut self, ctx: &mut Ctx, desc: &WaterDesc, glint: WaterGlint) -> bool {
        let origin = ctx.gfx.world_origin().position();
        if origin != self.origin {
            self.follow_origin(&mut ctx.gfx, origin - self.origin);
            self.origin = origin;
        }
        if (self.desc.center, self.desc.level) != (desc.center, desc.level) {
            self.go_to(&mut ctx.gfx, desc.center, desc.level);
        }
        if !self.desc.same_shape(desc) {
            return false;
        }
        if (self.desc.quality, self.desc.reflection) != (desc.quality, desc.reflection) {
            let window = ctx.window_size();
            let made = self.rebuild(&mut ctx.gfx, &mut ctx.scene3d, window, desc.quality, desc.reflection);
            if made.is_err() {
                return false;
            }
        }
        let look = |d: &WaterDesc| (d.scatter, d.absorption, d.foam, d.shore_foam, d.bottom_shows);
        if look(&self.desc) != look(desc) || self.glint != glint {
            (self.desc.scatter, self.desc.absorption) = (desc.scatter, desc.absorption);
            (self.desc.foam, self.desc.shore_foam) = (desc.foam, desc.shore_foam);
            self.desc.bottom_shows = desc.bottom_shows;
            self.glint = glint;
            self.look_changed = true;
        }
        true
    }

    /// One frame's upkeep: the mirror camera follows the camera, waiting
    /// contacts go to the ripple simulation, and the underwater effect is
    /// on exactly while the camera may be under. Waves from a spectrum are
    /// drawn from their moments if the CPU uploads the field (`floating`:
    /// buoyancy asks for them too). Returns where the mesh goes now.
    pub(crate) fn update(
        &mut self,
        gfx: &mut crate::gfx::Graphics,
        scene: &mut crate::render::SceneSettings,
        window: Vec2,
        clock: WaterClock,
        floating: bool,
    ) -> Vec3 {
        let WaterClock { t, steps, ripple_step } = clock;
        if self.look_changed {
            self.look_changed = false;
            set_look(&mut self.surface, &self.desc, self.glint);
            gfx.update_material(self.parts.material, self.surface);
            if let Some((_, material)) = self.parts.underwater {
                gfx.update_material(material, self.underwater_desc());
            }
        }
        self.set_waves_drawn(gfx, t);
        let camera = scene.camera;
        let mut drawn = None;
        if let Some(target) = self.parts.reflection {
            let wanted = planar_size(window, self.desc.quality.spec().planar_scale);
            let target = if (target.width(), target.height()) == wanted {
                target
            } else {
                self.resize_reflection(gfx, scene, target, wanted)
            };
            let mirror = TargetCamera::reflection(camera, target, self.desc.level);
            let passes = &mut scene.passes.target_cameras;
            match passes.iter_mut().find(|c| c.target == target) {
                Some(c) => *c = mirror,
                None => passes.push(mirror),
            }
        }
        self.run_ripples(gfx, scene, ripple_step);
        if let (Some(SpectrumParts { field, gpu }), Some(spectrum)) =
            (self.parts.spectrum, self.desc.waves.spectrum_field())
        {
            // The same steps (a paused game): the field drawn already.
            let blended = match self.field_drawn {
                Some((last, blended)) if last == steps => blended,
                _ => {
                    let blended = match gpu {
                        // The GPU's passes turn the spectrum to the drawn time.
                        Some(gpu) => {
                            gfx.update_material(gpu.materials[0], spectrum_material(spectrum, gpu.start, steps.at));
                            false
                        }
                        // No compute shaders: the CPU works the field out and uploads it.
                        None => {
                            let blended = spectrum.write_drawn(steps, floating, &mut self.field_upload);
                            gfx.write_render_target(field, bytemuck::cast_slice(&self.field_upload));
                            blended
                        }
                    };
                    self.field_drawn = Some((steps, blended));
                    blended
                }
            };
            drawn = Some((steps, blended));
        }
        if let Some((effect, material)) = self.parts.underwater {
            let under = self.camera_may_be_under(&camera, t, drawn);
            let entry = ScreenEffect::new(effect).with_material(material);
            let effects = &mut scene.passes.effects;
            let at = effects.iter().position(|e| *e == entry);
            match (under, at) {
                (true, None) => effects.push(entry),
                (false, Some(i)) => {
                    effects.remove(i);
                }
                _ => {}
            }
            self.under = under;
        }
        keep_parts(gfx, self.parts);
        mesh_position(&self.desc, camera.position, self.origin)
    }

    /// Takes the ripple simulation on to step `to`: as many steps as the
    /// simulation's clock went by since the last frame (none while it
    /// stands still), [`ripples::MAX_STEPS`] at most, each with the
    /// contacts whose turn it is. The square of water that follows the
    /// camera moves with it first, by whole texels, and its field the other
    /// way, so the rings stay where they are on the water.
    fn run_ripples(&mut self, gfx: &mut crate::gfx::Graphics, scene: &mut crate::render::SceneSettings, to: i64) {
        let Some(r) = self.parts.ripples else {
            return;
        };
        let from = self.ripple_step.replace(to).unwrap_or(to);
        let steps = (to - from).clamp(0, ripples::MAX_STEPS as i64) as usize;
        let texels = r.target.width();
        let mut shift = IVec2::ZERO;
        if steps > 0 && self.desc.follow_camera {
            let texel = self.desc.ripple_area.max(1.0) / texels as f32;
            let camera = Vec2::new(scene.camera.position.x, scene.camera.position.z);
            let moved = ((camera - self.ripple_center) / texel).round();
            if moved.is_finite() {
                // Farther than its side, nothing of the field is left.
                let side = texels as f32;
                shift = moved.clamp(Vec2::splat(-side), Vec2::splat(side)).as_ivec2();
                self.ripple_center += moved * texel;
            }
        }
        let region = self.desc.ripple_region(self.ripple_center);
        if steps > 0 && self.surface.custom[3] != region {
            self.surface.custom[3] = region;
            gfx.update_material(self.parts.material, self.surface);
        }
        let mut changed = false;
        for i in 0..steps {
            let take = self.contacts.len().min(CONTACTS_PER_STEP);
            let mut now = [Vec4::ZERO; CONTACTS_PER_STEP];
            for (slot, c) in now.iter_mut().zip(self.contacts.drain(..take)) {
                *slot = c;
            }
            let step = ripples::Step::new(region, texels, std::mem::take(&mut shift), now);
            if let Some(sim) = self.cpu_ripples.as_mut() {
                changed |= sim.step(&step);
            } else {
                let desc = step.material();
                if self.ripple_sent[i] != Some(desc) {
                    gfx.update_material(r.materials[i], desc);
                    self.ripple_sent[i] = Some(desc);
                }
            }
        }
        if let Some(sim) = self.cpu_ripples.as_mut() {
            if changed {
                gfx.write_render_target(r.target, sim.upload());
            }
        } else if let Some(compute) = r.compute {
            let passes = &mut scene.passes.compute;
            if passes.iter().filter(|c| c.target == r.target).count() != steps {
                passes.retain(|c| c.target != r.target);
                passes.extend(
                    r.materials[..steps]
                        .iter()
                        .map(|&m| ComputePass::new(compute, r.target).with_material(m)),
                );
            }
        }
    }

    /// Follows a world origin shift by `delta` (see
    /// [`ponko::origin`](crate::origin)): the area, the level and the ripple
    /// field move by `-delta`, and the waves keep
    /// showing what they showed at each place (their new phases are values of
    /// the materials, see `Waves::shift_origin`: no shader is made again). The
    /// ripple simulation's field stays where it is on the ground, with its
    /// waves.
    fn follow_origin(&mut self, gfx: &mut crate::gfx::Graphics, delta: DVec3) {
        self.desc.shift_origin(delta);
        let d = delta.as_vec3();
        self.ripple_center -= Vec2::new(d.x, d.z);
        set_place(&mut self.surface, &self.desc);
        self.surface.custom[3] -= Vec4::new(d.x, d.z, 0.0, 0.0);
        gfx.update_material(self.parts.material, self.surface);
        if let Some((_, material)) = self.parts.underwater {
            gfx.update_material(material, self.underwater_desc());
        }
    }

    /// Moves the area and the level, over waves that stay where they are.
    fn go_to(&mut self, gfx: &mut crate::gfx::Graphics, center: Vec2, level: f32) {
        let by = center - self.desc.center;
        (self.desc.center, self.desc.level) = (center, level);
        set_place(&mut self.surface, &self.desc);
        if !self.desc.follow_camera {
            self.ripple_center += by;
            self.surface.custom[3] += Vec4::new(by.x, by.y, 0.0, 0.0);
        }
        gfx.update_material(self.parts.material, self.surface);
        if let Some((_, material)) = self.parts.underwater {
            gfx.update_material(material, self.underwater_desc());
        }
    }

    /// The underwater effect's material values now.
    fn underwater_desc(&self) -> MaterialDesc {
        let mut under = underwater_material(&self.desc);
        under.texture = self.parts.spectrum.map(|s| s.field.texture());
        under.custom[1].x = self.waves_drawn.map_or(0.0, |[now, _]| now);
        under
    }

    /// Draws waves of the wave table at time `t` this frame (a spectrum's
    /// are in its field). Nothing is sent while they stand still.
    fn set_waves_drawn(&mut self, gfx: &mut crate::gfx::Graphics, t: f32) {
        if self.desc.waves.is_empty() || self.desc.waves.is_spectrum() {
            return;
        }
        let times = [t, self.waves_drawn.map_or(t, |[last, _]| last)];
        if self.waves_drawn.replace(times) == Some(times) {
            return;
        }
        if let Some(inputs) = &mut self.surface.custom_inputs {
            let place = inputs.values[2];
            inputs.values[2] = Vec4::new(times[0], times[1], place.z, place.w);
        }
        gfx.update_material(self.parts.material, self.surface);
        if let Some((_, material)) = self.parts.underwater {
            gfx.update_material(material, self.underwater_desc());
        }
    }

    /// Whether any of the camera's near plane may be below the surface:
    /// its centre is within reach of it (and over the area). `t` is the
    /// time waves of the wave table are drawn at; `drawn`, for waves from a spectrum, the steps the
    /// field is drawn between and whether the upload blended their moments.
    fn camera_may_be_under(
        &self,
        camera: &crate::three::Camera3D,
        t: f32,
        drawn: Option<(spectrum::DrawnSteps, bool)>,
    ) -> bool {
        let p = camera.position;
        let reach = camera.near * 2.0 + 0.05;
        if !self.desc.follow_camera {
            let margin = Vec2::splat(reach + self.desc.waves.max_sway());
            if ((Vec2::new(p.x, p.z) - self.desc.center).abs() - self.desc.size * 0.5)
                .cmpgt(margin)
                .any()
            {
                return false;
            }
        }
        // Clearly over or under every wave: no need to ask the waves
        // (which, from a spectrum, is a CPU FFT at a new moment).
        let reach_of_waves = self.desc.waves.max_height() + 0.05;
        if p.y - reach > self.desc.level + reach_of_waves {
            return false;
        }
        if p.y - reach < self.desc.level - reach_of_waves {
            return true;
        }
        let at = Vec2::new(p.x, p.z);
        let height = match (drawn, self.desc.waves.spectrum_field()) {
            (Some((steps, true)), Some(spectrum)) => {
                self.desc.level + spectrum.drawn_height(at + self.desc.waves.spectrum_offset(), steps)
            }
            (Some((steps, _)), _) => self.desc.height_at(at, steps.at),
            (None, _) => self.desc.height_at(at, t),
        };
        p.y - reach < height + 0.05
    }

    /// Replaces the planar reflection's target with one of `size`.
    fn resize_reflection(
        &mut self,
        gfx: &mut crate::gfx::Graphics,
        scene: &mut crate::render::SceneSettings,
        old: RenderTarget,
        size: (u32, u32),
    ) -> RenderTarget {
        let Ok(target) = gfx.try_create_render_target(size.0, size.1) else {
            return old;
        };
        scene.passes.target_cameras.retain(|c| c.target != old);
        gfx.free(old);
        self.parts.reflection = Some(target);
        self.surface.custom_textures[0] = Some(target.texture());
        gfx.update_material(self.parts.material, self.surface);
        target
    }

    /// Remakes, in place, what `quality` and `reflection` decide: the
    /// surface's shader always, the mesh if the quality's cell count
    /// differs, the planar reflection's target if one is wanted at another
    /// size (or freed if none is wanted), and the ripple field if its size
    /// differs. Everything new is made before anything old is freed, so an
    /// error leaves the water as it was. The material, its values and the
    /// ripple simulation's pass stay.
    fn rebuild(
        &mut self,
        gfx: &mut crate::gfx::Graphics,
        scene: &mut crate::render::SceneSettings,
        window: Vec2,
        quality: WaterQuality,
        reflection: WaterReflection,
    ) -> Result<(), crate::error::Error> {
        let next = WaterDesc {
            quality,
            reflection,
            ..self.desc.clone()
        };
        let (old, spec) = (self.parts, quality.spec());
        // What is made anew (freed again if a later step fails).
        let mut made: [Option<RenderTarget>; 2] = [None, None];
        let undo = |gfx: &mut crate::gfx::Graphics, made: [Option<RenderTarget>; 2]| {
            for t in made.into_iter().flatten() {
                gfx.free(t);
            }
        };
        let mirror = if reflection == WaterReflection::Planar {
            let (w, h) = planar_size(window, spec.planar_scale);
            match old.reflection {
                Some(t) if (t.width(), t.height()) == (w, h) => Some(t),
                _ => {
                    let t = gfx.try_create_render_target(w, h)?;
                    made[0] = Some(t);
                    Some(t)
                }
            }
        } else {
            None
        };
        let field = match old.ripples {
            Some(r) if r.target.width() != spec.ripple_texels => {
                match gfx.try_create_render_target(spec.ripple_texels, spec.ripple_texels) {
                    Ok(t) => {
                        made[1] = Some(t);
                        Some(t)
                    }
                    Err(e) => {
                        undo(gfx, made);
                        return Err(e);
                    }
                }
            }
            _ => None,
        };
        let source = shaders::surface(&next, mirror.is_some(), old.ripples.is_some());
        let shader = match kept::take(gfx, "water surface", &source) {
            Ok(shader) => shader,
            Err(e) => {
                undo(gfx, made);
                return Err(e);
            }
        };
        let mesh = if spec.cells == self.desc.quality.spec().cells {
            None
        } else {
            match gfx.try_create_mesh(&water_mesh(&next), old.material) {
                Ok(mesh) => Some(mesh),
                Err(e) => {
                    undo(gfx, made);
                    kept::give_back::<Shader>(gfx, shader);
                    return Err(e);
                }
            }
        };
        // Everything is made: swap the parts in and free the old ones.
        if let Some(t) = old.reflection
            && mirror != Some(t)
        {
            scene.passes.target_cameras.retain(|c| c.target != t);
            gfx.free(t);
        }
        if let (Some(r), Some(t)) = (old.ripples, field) {
            for pass in scene.passes.compute.iter_mut().filter(|c| c.target == r.target) {
                pass.target = t;
            }
            gfx.free(r.target);
            self.parts.ripples = Some(RippleParts { target: t, ..r });
            if self.cpu_ripples.is_some() {
                self.cpu_ripples = Some(ripples::CpuRipples::new(t.width()));
            }
            self.ripple_sent = [None; ripples::MAX_STEPS];
            self.surface.custom_textures[1] = Some(t.texture());
        }
        kept::give_back(gfx, old.shader);
        self.parts.shader = shader;
        self.parts.reflection = mirror;
        self.surface.shader = Some(shader);
        self.surface.custom_textures[0] = mirror.map(|t| t.texture());
        gfx.update_material(old.material, self.surface);
        if let Some(mesh) = mesh {
            gfx.free(old.mesh);
            self.parts.mesh = mesh;
            let (center, radius) = mesh_bounds(&next);
            gfx.set_mesh_gpu_bounds(mesh, center, radius);
        }
        self.desc = next;
        keep_parts(gfx, self.parts);
        Ok(())
    }

    /// Takes what the water draws besides its surface (the planar
    /// reflection, the underwater effect) out of the frame's passes: it is
    /// hidden or disabled. The next [`update`](Self::update) puts it back.
    /// Disabled water's ripples stand still too.
    fn leave_passes(&mut self, scene: &mut crate::render::SceneSettings) {
        if let Some(target) = self.parts.reflection {
            scene.passes.target_cameras.retain(|c| c.target != target);
        }
        if let Some((effect, _)) = self.parts.underwater {
            scene.passes.effects.retain(|e| e.effect != effect);
            self.under = false;
        }
    }
}

/// Remembers `parts` as its water has them now, for [`release_gone`].
fn keep_parts(gfx: &mut crate::gfx::Graphics, parts: WaterParts) {
    let kept = &mut gfx.files3d.water_parts;
    if let Some(kept) = kept.iter_mut().find(|k| k.material == parts.material) {
        *kept = parts;
    }
}

/// Takes water that is gone from the world without a [`despawn_water`]
/// (a scene load, a plain despawn) out of the frame's passes, and frees what
/// it made. `bodies` are the entities with a [`Water`].
fn release_gone(ctx: &mut Ctx, bodies: &[Entity]) {
    let mut i = 0;
    while let Some(&parts) = ctx.gfx.files3d.water_parts.get(i) {
        let lives = bodies
            .iter()
            .filter_map(|&e| ctx.world.get::<Water>(e))
            .any(|w| w.drawing.parts().is_some_and(|p| p.material == parts.material));
        if lives {
            i += 1;
        } else {
            release_parts(&mut ctx.gfx, &mut ctx.scene3d, &parts);
        }
    }
}

/// Takes a water body's `parts` out of the frame's passes and frees them;
/// its shaders go with [`kept::free_unused`].
fn release_parts(gfx: &mut crate::gfx::Graphics, scene: &mut crate::render::SceneSettings, parts: &WaterParts) {
    gfx.files3d.water_parts.retain(|p| p.material != parts.material);
    let passes = &mut scene.passes;
    if let Some(target) = parts.reflection {
        passes.target_cameras.retain(|c| c.target != target);
        gfx.free(target);
    }
    if let Some(r) = parts.ripples {
        passes.compute.retain(|c| c.target != r.target);
        if let Some(compute) = r.compute {
            kept::give_back(gfx, compute);
        }
        gfx.free(r.target);
        for m in r.materials {
            gfx.free(m);
        }
    }
    if let Some(s) = parts.spectrum {
        passes.compute.retain(|c| c.target != s.field);
        if let Some(gpu) = s.gpu {
            kept::give_back(gfx, gpu.spectrum);
            kept::give_back(gfx, gpu.butterfly);
            gfx.free(gpu.start);
            for &m in &gpu.materials[..gpu.count] {
                gfx.free(m);
            }
        }
        gfx.free(s.field);
    }
    if let Some((effect, material)) = parts.underwater {
        passes.effects.retain(|e| e.effect != effect);
        kept::give_back(gfx, effect);
        gfx.free(material);
    }
    if let Some(flow) = parts.flow {
        gfx.free(flow);
    }
    gfx.free(parts.mesh);
    gfx.free(parts.material);
    kept::give_back(gfx, parts.shader);
}

/// Makes the field of waves from a spectrum: on the GPU its start and its
/// FFT passes (added to the frame by the caller), or, without compute
/// shaders, just the field the CPU uploads to.
fn spawn_spectrum(ctx: &mut Ctx, field: &spectrum::SpectrumField) -> Result<SpectrumParts, crate::error::Error> {
    let n = field.n as u32;
    let target = ctx.gfx.try_create_render_target(n, n)?;
    // Without compute shaders (WebGL2) the CPU's field is uploaded, as
    // before texture compute passes ran there as fragment passes.
    let first = if ctx.gfx.computes_as_fragments() {
        Err(())
    } else {
        kept::take::<Compute>(&mut ctx.gfx, "water spectrum", shaders::SPECTRUM).map_err(|_| ())
    };
    let Ok(first) = first else {
        return Ok(SpectrumParts {
            field: target,
            gpu: None,
        });
    };
    let butterfly = kept::take(&mut ctx.gfx, "water spectrum fft", shaders::BUTTERFLY)?;
    let start = ctx.gfx.try_create_render_target(n, n)?;
    let mut upload = Vec::new();
    spectrum::write_half_texels(&field.start_texels(), &mut upload);
    ctx.gfx.write_render_target(start, bytemuck::cast_slice(&upload));
    let mut materials = [<Material as crate::handle::Handle>::NONE; MAX_SPECTRUM_PASSES];
    let descs = spectrum_materials(field, start);
    for (slot, desc) in materials.iter_mut().zip(&descs) {
        *slot = ctx.gfx.try_create_material(*desc)?;
    }
    Ok(SpectrumParts {
        field: target,
        gpu: Some(SpectrumPasses {
            start,
            spectrum: first,
            butterfly,
            materials,
            count: descs.len(),
        }),
    })
}

/// The values of the spectrum's passes, in order: the spectrum (reading
/// the start), then each FFT stage along x and along z.
pub(crate) fn spectrum_materials(field: &spectrum::SpectrumField, start: RenderTarget) -> Vec<MaterialDesc> {
    let n = field.n as f32;
    let mut out = vec![spectrum_material(field, start, 0.0)];
    for along in [0.0, 1.0] {
        let mut ns = 1;
        while ns < field.n {
            out.push(literal!(MaterialDesc {
                custom: [Vec4::new(n, ns as f32, along, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO],
                ..Default::default()
            }));
            ns *= 2;
        }
    }
    out
}

/// The spectrum pass's values with the waves at time `t` (seconds within
/// the period, see [`drawn_steps`]).
pub(crate) fn spectrum_material(field: &spectrum::SpectrumField, start: RenderTarget, t: f32) -> MaterialDesc {
    let s = field.settings;
    literal!(MaterialDesc {
        custom: [
            Vec4::new(field.n as f32, s.tile.max(1.0), s.choppiness.max(0.0), SPECTRUM_PERIOD),
            Vec4::new(t, 0.0, 0.0, 0.0),
            Vec4::ZERO,
            Vec4::ZERO,
        ],
        custom_textures: [Some(start.texture()), None],
        ..Default::default()
    })
}

/// Despawns water body `entity` and frees what draws it. Returns false if `entity` has no [`Water`].
pub fn despawn_water(ctx: &mut Ctx, entity: Entity) -> bool {
    let Some(water) = ctx.world.remove::<Water>(entity) else {
        return false;
    };
    if let Some(parts) = water.drawing.parts() {
        release_parts(&mut ctx.gfx, &mut ctx.scene3d, &parts);
        kept::free_unused(&mut ctx.gfx);
        if let Some((surface, _)) = surface_of(&ctx.world, parts.material) {
            ctx.world.despawn(surface);
        }
    }
    ctx.world.despawn(entity);
    true
}

/// Changes the quality and the reflection of water body `entity` in place:
/// the entity, its [`Water`] (look, glint, waiting ripple contacts, its
/// current), its components and its place stay; only the parts that
/// `quality` and `reflection` decide are made again (see the guide's
/// "Changing the look while it runs" for the cost: the surface's shader
/// is compiled again, so this is a load-time or settings-menu call, not a
/// per-frame one). A quality whose contact ripple field has another size
/// starts the field calm. Returns false if `entity` has no [`Water`].
///
/// ```
/// use ponko::prelude::*;
/// use ponko::water::{Water, WaterDesc, WaterQuality, WaterReflection, rebuild_water};
/// Game::new("pond", 320, 180).run_headless_with(0, |ctx| {
///     let pond = Water::spawn(ctx, WaterDesc::lake(Vec2::ZERO, vec2(20.0, 20.0), 0.0));
///     assert!(rebuild_water(ctx, pond, WaterQuality::High, WaterReflection::Planar).unwrap());
///     let water = ctx.world.get::<Water>(pond).unwrap();
///     assert_eq!(water.desc().quality, WaterQuality::High);
///     assert!(water.reflection_target().is_some());
/// });
/// ```
///
/// # Errors
///
/// What making the new shader, mesh or render targets returned; the water
/// is then left as it was.
pub fn rebuild_water(
    ctx: &mut Ctx,
    entity: Entity,
    quality: WaterQuality,
    reflection: WaterReflection,
) -> Result<bool, crate::error::Error> {
    let window = ctx.window_size();
    let Some(water) = ctx.world.get_mut::<Water>(entity) else {
        return Ok(false);
    };
    let drawing = water.drawing.clone();
    let mut state = drawing.get();
    if let Some(drawn) = &mut state.drawn {
        let made = drawn.rebuild(&mut ctx.gfx, &mut ctx.scene3d, window, quality, reflection);
        if made.is_err() {
            kept::free_unused(&mut ctx.gfx);
        }
        made?;
    }
    if (water.desc.quality, water.desc.reflection) != (quality, reflection) {
        let desc = Arc::make_mut(&mut water.desc);
        (desc.quality, desc.reflection) = (quality, reflection);
    }
    if let Some(drawn) = &state.drawn
        && let Some((surface, layers)) = surface_of(&ctx.world, drawn.parts.material)
    {
        let at = drawn.position(ctx);
        show_surface(&mut ctx.world, Some(surface), &drawn.parts, at, layers);
    }
    kept::free_unused(&mut ctx.gfx);
    Ok(true)
}

/// The entity that shows the surface drawn with `material`, and its layers.
fn surface_of(world: &World, material: Material) -> Option<(Entity, crate::camera::RenderLayers)> {
    let surfaces = world.query_ref::<(Entity, &WaterSurface, &crate::camera::RenderLayers)>();
    let found = surfaces.iter().find(|(_, s, _)| s.0 == material);
    found.map(|(e, _, &layers)| (e, layers))
}

/// The entity that shows the surface of water body `e`.
#[cfg(test)]
pub(crate) fn shown_by(world: &World, e: Entity) -> Option<Entity> {
    Some(surface_of(world, world.get::<Water>(e)?.material()?)?.0)
}

/// Shows a surface at `at`: with entity `on`, or a new one.
fn show_surface(
    world: &mut World,
    on: Option<Entity>,
    parts: &WaterParts,
    at: Vec3,
    layers: crate::camera::RenderLayers,
) {
    let Some(e) = on else {
        let surface = WaterSurface(parts.material);
        world.spawn_derived((Transform3D::at(at), Model::new(parts.mesh), layers, surface));
        return;
    };
    // Written only when they change: change detection sees each write.
    if world.get::<Transform3D>(e).is_some_and(|t| t.position != at) {
        world.insert(e, Transform3D::at(at));
    }
    if world.get::<Model>(e).is_some_and(|m| m.mesh != parts.mesh) {
        world.insert(e, Model::new(parts.mesh));
    }
    if world.get::<crate::camera::RenderLayers>(e) != Some(&layers) {
        world.insert(e, layers);
    }
}

/// Keeps every [`Water`] up to date for the frame: what draws it is made
/// if it is missing (after a load, for a player who joined) or doesn't fit
/// it any more (its description changed), the sea's mesh follows the camera, planar reflections follow it mirrored, contact ripples go to
/// the simulation and the underwater effect turns on and off. Water that
/// left the world without [`despawn_water`] (a scene load, a plain despawn)
/// leaves the frame's passes, and what it made is freed. Added by
/// [`WaterPlugin`] in [`Phase::Late`](crate::game::Phase::Late).
///
/// Every game runs it at the end of [`Phase::Late`](crate::game::Phase::Late)
/// ([`Systems::UPDATE_WATER`](crate::game::Systems::UPDATE_WATER)).
pub fn update_water(ctx: &mut Ctx) {
    if ctx.gfx.files3d.water_parts.is_empty() && !has_water(&mut ctx.world) {
        return;
    }
    let mut scratch = ctx
        .world
        .get_resource_mut::<WaterScratch>()
        .map(std::mem::take)
        .unwrap_or_default();
    let WaterScratch { bodies, surfaces } = &mut scratch;
    bodies.clear();
    surfaces.clear();
    (ctx.world.query::<(Entity, &Water)>().include_disabled()).for_each(|(e, _)| bodies.push(e));
    (ctx.world.query::<(Entity, &WaterSurface)>().include_disabled()).for_each(|(e, s)| surfaces.push((e, s.0)));
    release_gone(ctx, bodies);
    let window = ctx.window_size();
    let clock = WaterClock {
        t: table_time(&ctx.time),
        steps: drawn_steps(&ctx.time),
        ripple_step: ripple_step(&ctx.time),
    };
    #[cfg(feature = "physics3d")]
    let floating = {
        let mut any = false;
        ctx.world.query::<&Buoyancy>().for_each(|_| any = true);
        any
    };
    #[cfg(not(feature = "physics3d"))]
    let floating = false;
    let origin = ctx.gfx.world_origin().position();
    for &e in &*bodies {
        let disabled = ctx.world.has::<crate::hierarchy::Disabled>(e);
        let hidden = ctx.world.has::<crate::hierarchy::Hidden>(e);
        let layers = ctx
            .world
            .get::<crate::camera::RenderLayers>(e)
            .copied()
            .unwrap_or_default();
        let at = ctx.world.get::<Transform3D>(e).map(|t| t.position);
        let Some(water) = ctx.world.get_mut::<Water>(e) else {
            continue;
        };
        water.follow_origin(origin);
        if let Some(at) = at {
            water.go_to(at);
        }
        let of = water.drawing.get().drawn.as_ref().and_then(|d| d.body);
        if of.is_some_and(|body| body != e) {
            // A copy of another water: it is drawn by itself.
            water.drawing = Drawing::default();
        }
        let drawing = water.drawing.clone();
        let (desc, glint) = (water.desc.clone(), water.glint);
        let mut contacts = std::mem::take(&mut water.contacts);
        let mut state = drawing.get();
        if let Some(drawn) = drawn_for(ctx, &mut state, e, &desc, glint) {
            if disabled {
                drawn.leave_passes(&mut ctx.scene3d);
                if let Some(r) = drawn.parts.ripples {
                    ctx.scene3d.passes.compute.retain(|c| c.target != r.target);
                }
            } else {
                std::mem::swap(&mut drawn.contacts, &mut contacts);
                let at = drawn.update(&mut ctx.gfx, &mut ctx.scene3d, window, clock, floating);
                std::mem::swap(&mut drawn.contacts, &mut contacts);
                if hidden {
                    drawn.leave_passes(&mut ctx.scene3d);
                } else {
                    let shown = surfaces.iter().position(|s| s.1 == drawn.parts.material);
                    let shown = shown.map(|i| surfaces.swap_remove(i).0);
                    show_surface(&mut ctx.world, shown, &drawn.parts, at, layers);
                }
            }
            if let Some(water) = ctx.world.get_mut::<Water>(e) {
                water.ripple_center = drawn.ripple_center;
            }
        }
        if let Some(water) = ctx.world.get_mut::<Water>(e) {
            water.contacts = contacts;
        }
    }
    // Of water that is gone, hidden or disabled, and twins a rollback left.
    for (surface, _) in surfaces.drain(..) {
        ctx.world.despawn(surface);
    }
    kept::free_unused(&mut ctx.gfx);
    // In place: a new resource would be a new box each frame.
    match ctx.world.get_resource_mut::<WaterScratch>() {
        Some(kept) => *kept = scratch,
        None => ctx.world.insert_resource(scratch),
    }
}

/// Whether there is any water, disabled or not.
pub(crate) fn has_water(world: &mut World) -> bool {
    let mut any = false;
    world.query::<&Water>().include_disabled().for_each(|_| any = true);
    any
}

/// Water with a [`d3::Transform`](crate::d3::Transform) is where that says.
#[cfg(feature = "physics3d")]
pub(crate) fn go_with_entities(world: &mut World) {
    world
        .query::<(&mut Water, &Transform3D)>()
        .for_each(|(water, at)| water.go_to(at.position));
}

/// What draws water body `body` as `desc` and `glint` say, made if there is
/// none that fits. `None` if that failed.
fn drawn_for<'a>(
    ctx: &mut Ctx,
    state: &'a mut DrawingState,
    body: Entity,
    desc: &WaterDesc,
    glint: WaterGlint,
) -> Option<&'a mut Drawn> {
    if state.failed {
        return None;
    }
    if let Some(drawn) = &mut state.drawn {
        // Freed when the water was gone, before a rollback brought it back.
        let parts = &ctx.gfx.files3d.water_parts;
        let freed = !parts.iter().any(|p| p.material == drawn.parts.material);
        if freed || !drawn.follow(ctx, desc, glint) {
            if !freed {
                release_parts(&mut ctx.gfx, &mut ctx.scene3d, &drawn.parts);
            }
            state.drawn = None;
        }
    }
    if state.drawn.is_none() {
        match Drawn::make(ctx, desc, glint) {
            Ok(drawn) => state.drawn = Some(Box::new(drawn)),
            Err(e) => {
                ponko_base::say!(Warn, "the water of {body:?} can't be drawn: {e}");
                state.failed = true;
            }
        }
    }
    let drawn = state.drawn.as_deref_mut()?;
    drawn.body = Some(body);
    Some(drawn)
}

/// The time waves of the wave table are drawn at: where the frame is
/// between two steps of the simulation's clock, as [`drawn_steps`] for a
/// spectrum. These waves never repeat, so it isn't taken within a period.
fn table_time(time: &crate::time::Time) -> f32 {
    let between = f64::from(time.fixed_alpha().clamp(0.0, 1.0));
    ((time.sim_tick() as f64 + between) * time.sim_step()) as f32
}

/// What a frame's water is drawn at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WaterClock {
    /// The time of the wave table and the shaders (see [`table_time`]).
    t: f32,
    /// The steps waves from a spectrum are drawn between (see
    /// [`drawn_steps`]).
    steps: spectrum::DrawnSteps,
    /// The step the contact ripples go on to (see [`ripple_step`]).
    ripple_step: i64,
}

/// The contact ripples' step the drawn frame is at: they take
/// [`ripples::STEPS_PER_SECOND`] on the simulation's clock, whatever the
/// frame rate and the length of a tick, and none while the game is paused.
fn ripple_step(time: &crate::time::Time) -> i64 {
    let between = f64::from(time.fixed_alpha().clamp(0.0, 1.0));
    let seconds = (time.sim_tick() as f64 + between) * time.sim_step();
    // A hair on, so a step that falls on a tick isn't rounded to before it.
    (seconds * f64::from(ripples::STEPS_PER_SECOND) + 1e-3).floor() as i64
}

/// The two fixed steps the drawn frame sits between on the simulation's
/// clock, which waves from a spectrum are drawn on: the next step's time as
/// `float_bodies` asks it then, the one after, how far the frame is between
/// them ([`Time::fixed_alpha`](crate::time::Time::fixed_alpha)), and the
/// time that far between them, taken within [`SPECTRUM_PERIOD`] in full
/// precision. It stands still while the game is paused and runs at the
/// simulation's speed; until the first pause or speed change it is the
/// frame's clock ([`Time::elapsed`](crate::time::Time::elapsed)).
pub(crate) fn drawn_steps(time: &crate::time::Time) -> spectrum::DrawnSteps {
    let (step, tick) = (time.sim_step(), time.sim_tick());
    let between = time.fixed_alpha().clamp(0.0, 1.0);
    let t0 = tick as f64 * step;
    let at = t0 + f64::from(between) * step;
    let period = f64::from(SPECTRUM_PERIOD);
    spectrum::DrawnSteps {
        t0: t0 as f32,
        t1: ((tick + 1) as f64 * step) as f32,
        between,
        at: (at - (at / period).floor() * period) as f32,
    }
}

/// The water entities of this frame and the surfaces shown (kept, so the
/// update doesn't allocate).
#[derive(Default)]
struct WaterScratch {
    bodies: Vec<Entity>,
    surfaces: Vec<(Entity, Material)>,
}

/// The water kit's systems: [`update_water`] each frame and, with
/// `physics3d`, `float_bodies` before each
/// physics step. Every game has these at the end of their phases, so water
/// needs no plugin: add it to have them run where it is added, among the
/// game's own systems.
///
/// ```
/// use ponko::prelude::*;
/// Game::new("sea", 320, 180).plugin(ponko::water::WaterPlugin).run_headless_with(1, |ctx| {
///     assert!(ctx.scene3d.passes.effects.is_empty());
/// });
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct WaterPlugin;

impl crate::game::Plugin for WaterPlugin {
    fn build(&self, game: crate::game::Game) -> crate::game::Game {
        let game = game.add(crate::game::Phase::Late, update_water);
        // After every system that may still turn the camera (a shake).
        let game = game.add(crate::game::Phase::Draw, aim_mirrors);
        #[cfg(feature = "physics3d")]
        let game = game.add(crate::game::Phase::BeforePhysics, float_bodies);
        game
    }
}

/// Aims the planar reflections from where the camera is now: systems after
/// [`update_water`] in its phase, such as a camera shake, may have moved it.
///
/// Every game runs it at the end of [`Phase::Draw`](crate::game::Phase::Draw)
/// ([`Systems::AIM_WATER_MIRRORS`](crate::game::Systems::AIM_WATER_MIRRORS)).
pub fn aim_mirrors(ctx: &mut Ctx) {
    let camera = ctx.scene3d.camera;
    let cameras = &mut ctx.scene3d.passes.target_cameras;
    ctx.world.query::<&Water>().for_each(|water| {
        if let Some(target) = water.reflection_target()
            && let Some(mirror) = cameras.iter_mut().find(|c| c.target == target)
        {
            *mirror = TargetCamera::reflection(camera, target, water.desc.level);
        }
    });
}

/// The planar reflection's size for a window of `window` pixels.
fn planar_size(window: Vec2, scale: f32) -> (u32, u32) {
    (
        ((window.x * scale) as u32).clamp(16, 2048),
        ((window.y * scale) as u32).clamp(16, 2048),
    )
}

/// Where the water's mesh goes: on its area, or under the camera, moved
/// in steps of its finest cells so the vertices don't swim. The steps are
/// on a grid fixed to the ground across world origin shifts (`origin`:
/// the origin's absolute position).
fn mesh_position(desc: &WaterDesc, camera: Vec3, origin: DVec3) -> Vec3 {
    if desc.follow_camera {
        let step = (desc.size.x.max(desc.size.y) / desc.quality.spec().cells as f32 * 0.25).max(0.01);
        let wide = f64::from(step);
        let o = DVec2::new(origin.x.rem_euclid(wide), origin.z.rem_euclid(wide)).as_vec2();
        Vec3::new(
            ((camera.x + o.x) / step).round() * step - o.x,
            desc.level,
            ((camera.z + o.y) / step).round() * step - o.y,
        )
    } else {
        Vec3::new(desc.center.x, desc.level, desc.center.y)
    }
}

/// How far a sea that follows the camera goes on, in metres: the horizon of
/// somebody 60 m up.
const SEA_REACH: f32 = 30_000.0;

/// The sphere (in the mesh's space) the waves keep the surface in.
fn mesh_bounds(desc: &WaterDesc) -> (Vec3, f32) {
    let half = if desc.follow_camera {
        (desc.size * 0.5).max(Vec2::splat(SEA_REACH))
    } else {
        desc.size * 0.5
    };
    (
        Vec3::ZERO,
        half.length() + desc.waves.max_sway() + desc.waves.max_height(),
    )
}

/// The water's mesh: a grid of flat cells around its origin, uniform over
/// its area, or (following the camera) dense near the middle and coarse
/// towards the horizon.
pub(crate) fn water_mesh(desc: &WaterDesc) -> MeshData {
    let cells = desc.quality.spec().cells;
    let half = desc.size * 0.5;
    let n = cells + 1;
    // Where line i of n is, from -1 to 1.
    let line = |i: u32| {
        let u = i as f32 / cells as f32 * 2.0 - 1.0;
        if desc.follow_camera {
            // Fine at the centre: spacing grows with the square of the distance.
            u * (0.08 + 0.92 * u * u)
        } else {
            u
        }
    };
    // Where a line stands: a sea's outermost ones are past the horizon.
    let reach = |u: f32, half: f32| {
        if desc.follow_camera && u.abs() >= 1.0 {
            u * half.max(SEA_REACH)
        } else {
            u * half
        }
    };
    let mut positions = Vec::with_capacity((n * n) as usize);
    let mut uvs = Vec::with_capacity((n * n) as usize);
    for z in 0..n {
        for x in 0..n {
            let (u, v) = (line(x), line(z));
            positions.push(Vec3::new(reach(u, half.x), 0.0, reach(v, half.y)));
            uvs.push(Vec2::new(u * 0.5 + 0.5, v * 0.5 + 0.5));
        }
    }
    let mut indices = Vec::with_capacity((cells * cells * 6) as usize);
    for z in 0..cells {
        for x in 0..cells {
            let i = z * n + x;
            // Counter-clockwise seen from above (+y), as MeshData::plane.
            indices.extend_from_slice(&[i + n, i + n + 1, i + 1, i + n, i + 1, i]);
        }
    }
    MeshData {
        normals: vec![Vec3::Y; positions.len()],
        positions,
        uvs,
        indices,
        ..Default::default()
    }
}

/// The surface material: the kit's shader, its values and textures.
pub(crate) fn surface_material(
    desc: &WaterDesc,
    glint: WaterGlint,
    shader: Shader,
    reflection: Option<RenderTarget>,
    ripples: Option<RenderTarget>,
    flow: Option<TextureArray>,
) -> MaterialDesc {
    let region = desc.ripple_region(desc.center);
    let max_flow = desc.flow_map.as_ref().map_or(0.0, FlowMap::max_speed);
    let mut out = literal!(MaterialDesc {
        color: Color::WHITE,
        roughness: 0.03,
        shader: Some(shader),
        blend: Blend::Transparent,
        double_sided: true,
        custom: [
            Vec4::new(0.0, 0.0, 0.0, desc.refraction.max(0.0)),
            Vec4::ZERO,
            Vec4::new(desc.flow.x, desc.flow.y, max_flow, 0.0),
            region,
        ],
        custom_textures: [reflection.map(|t| t.texture()), ripples.map(|t| t.texture())],
        custom_arrays: [flow, None, None],
        ..Default::default()
    });
    set_look(&mut out, desc, glint);
    set_place(&mut out, desc);
    out
}

/// Where the shaders read `waves`: the phases of up to 8 waves of a table, or
/// in the first two the offset of a spectrum's field; then the offset of the
/// small patterns.
fn waves_place(waves: &Waves) -> ([Vec4; 2], Vec2) {
    let mut phases = [0.0; MAX_WAVES];
    if waves.is_spectrum() {
        phases[..2].copy_from_slice(&waves.spectrum_offset().to_array());
    }
    for (phase, wave) in phases.iter_mut().zip(waves.terms()) {
        *phase = wave.phase;
    }
    (
        [Vec4::from_slice(&phases[..4]), Vec4::from_slice(&phases[4..])],
        waves.detail_offset(),
    )
}

/// Writes what follows the world's origin into the surface's material
/// values: where its waves and patterns are read, and the flow map's corner.
fn set_place(m: &mut MaterialDesc, desc: &WaterDesc) {
    let ([first, second], detail) = waves_place(&desc.waves);
    let corner = desc.center - desc.size * 0.5;
    let inputs = m.custom_inputs.get_or_insert_default();
    let times = inputs.values[2];
    inputs.values[2] = Vec4::new(times.x, times.y, detail.x, detail.y);
    inputs.values[3] = first;
    inputs.values[4] = second;
    inputs.values[5] = Vec4::new(corner.x, corner.y, desc.bottom_shows.max(0.0), 0.0);
}

/// Writes the surface's look that can change on running water into its
/// material values: absorption, colour and foam from `desc`, and `glint`.
fn set_look(m: &mut MaterialDesc, desc: &WaterDesc, glint: WaterGlint) {
    let [r, g, b, _] = crate::three::linear(desc.scatter);
    m.custom[0] = desc.absorption.max(Vec3::ZERO).extend(m.custom[0].w);
    m.custom[1] = Vec4::new(r, g, b, desc.foam.max(0.0));
    m.custom[2].w = desc.shore_foam.max(1e-3);
    let [high, low] = glint.inputs();
    // Kept: when and where the waves are drawn (`Water::set_waves_drawn`,
    // `set_place`).
    let mut values = m.custom_inputs.map_or([Vec4::ZERO; 12], |inputs| inputs.values);
    values[0] = high;
    values[1] = low;
    values[5].z = desc.bottom_shows.max(0.0);
    m.custom_inputs = Some(crate::render::MaterialInputs::default().with_values(values));
}

/// The underwater effect's values: absorption and level, colour, and where
/// the waves are read (`Water::underwater_desc` adds their time).
pub(crate) fn underwater_material(desc: &WaterDesc) -> MaterialDesc {
    let ([first, second], detail) = waves_place(&desc.waves);
    literal!(MaterialDesc {
        color: desc.scatter,
        custom: [
            desc.absorption.max(Vec3::ZERO).extend(desc.level),
            Vec4::new(0.0, 0.0, detail.x, detail.y),
            first,
            second,
        ],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_wave_is_drawn_where_bodies_float() {
        let wind = Vec2::new(6.0, 2.0);
        let spectrum = Waves::spectrum(WaveSpectrum::new(wind, 1.0).with_tile(64.0, 64));
        for waves in [Waves::sea(wind, 1.0), Waves::lake(wind, 0.3), spectrum] {
            let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(320.0, 180.0));
            ctx.gfx.headless = true;
            let e = Water::spawn(&mut ctx, WaterDesc::sea(0.0, wind, 1.0).with_waves(waves));
            let water = |ctx: &Ctx| ctx.world.get::<Water>(e).unwrap().drawn_time(&ctx.time);
            // Frames without a step (a pause) leave the waves where they are;
            // a loaded save's tick moves them with the bodies.
            for (seconds, tick) in [(0.5, 30), (4.0, 30), (0.1, 6_000)] {
                ctx.begin_frame(crate::time::FrameTiming {
                    dt: seconds,
                    seconds: f64::from(seconds),
                    fixed_steps: 0,
                    alpha: 0.0,
                    game: f64::from(seconds),
                });
                ctx.time.set_sim_tick(tick);
                assert_eq!(water(&ctx), ctx.time.sim_time() as f32);
            }
        }
    }

    #[test]
    fn the_default_glint_is_the_one_the_shader_always_drew() {
        assert_eq!(WaterGlint::default(), WaterGlint::new(1.0, 600.0));
        assert_eq!(
            WaterGlint::default().terms(),
            (600.0, 60.0),
            "the old exponent and strength"
        );
        for desc in [
            WaterDesc::lake(Vec2::ZERO, Vec2::ONE, 0.0),
            WaterDesc::river(Vec2::ZERO, Vec2::ONE, 0.0, Vec2::X),
            WaterDesc::sea(0.0, Vec2::X, 1.0),
        ] {
            let m = surface_material(
                &desc,
                WaterGlint::default(),
                <Shader as crate::handle::Handle>::NONE,
                None,
                None,
                None,
            );
            let values = m.custom_inputs.expect("the glint is in the material inputs").values;
            assert_eq!(values[0], Vec4::new(600.0, 60.0, 1.0, 0.0), "the old exponent and peak");
            assert_eq!(values[1], Vec4::ZERO, "no low-sun glint");
            let source = shaders::surface(&desc, false, false);
            assert!(source.starts_with("// ponko: material inputs\n"));
        }
    }

    #[test]
    fn a_wider_glint_spreads_the_same_light_over_a_lower_peak() {
        let (power, peak) = WaterGlint::new(1.0, 150.0).terms();
        assert_eq!((power, peak), (150.0, 15.0));
        // Light in the highlight goes as peak / exponent: the same.
        assert_eq!(peak / power, 60.0 / 600.0);
        assert_eq!(
            WaterGlint::new(0.5, 1200.0).terms(),
            (1200.0, 60.0),
            "half the strength, twice the exponent"
        );
    }

    #[test]
    fn odd_glint_values_are_held_to_what_the_shader_can_take() {
        assert_eq!(WaterGlint::new(0.0, 600.0).terms().1, 0.0, "no glint");
        assert_eq!(WaterGlint::new(-3.0, 600.0).terms().1, 0.0, "not negative");
        assert_eq!(WaterGlint::new(f32::NAN, f32::NAN).terms(), (600.0, 60.0));
        assert_eq!(WaterGlint::new(1.0, 0.0).terms().0, 1.0);
        assert_eq!(WaterGlint::new(1.0, 1e9).terms().0, 20000.0);
    }

    #[test]
    fn without_a_low_sun_the_glint_is_the_same_at_every_sun_height() {
        for glint in [WaterGlint::default(), WaterGlint::new(0.4, 300.0)] {
            for elevation in [0.0, 1.0, 5.0, 14.9, 15.0, 30.0, 89.0] {
                assert_eq!(glint.terms_at(elevation), glint.terms(), "{glint:?} at {elevation}");
            }
        }
        assert_eq!(WaterGlint::default().inputs()[1], Vec4::ZERO, "no low-sun values");
    }

    #[test]
    fn a_low_sun_widens_and_dims_the_glint_down_to_the_horizon() {
        let glint = WaterGlint::default().with_low_sun(LowSunGlint::default());
        // Above the elevation: the glint's own, exactly.
        for elevation in [15.0, 20.0, 60.0] {
            assert_eq!(glint.terms_at(elevation), (600.0, 60.0), "at {elevation} degrees");
        }
        // At the horizon: the low sun's (sharpness 60, strength 0.6).
        let (power, peak) = glint.terms_at(0.0);
        assert!((power - 60.0).abs() < 1e-3, "{power}");
        assert!((peak - 60.0 * 0.6 * 60.0 / 600.0).abs() < 1e-4, "{peak}");
        // In between: wider and dimmer the lower the sun, smoothly.
        let mut last = (600.0, 60.0);
        for elevation in [12.0, 9.0, 6.0, 3.0, 0.5] {
            let now = glint.terms_at(elevation);
            assert!(
                now.0 < last.0 && now.1 < last.1,
                "{now:?} after {last:?} at {elevation}"
            );
            last = now;
        }
    }

    #[test]
    fn odd_low_sun_values_are_held_to_what_the_shader_can_take() {
        let with = |low: LowSunGlint| WaterGlint::default().with_low_sun(low).inputs()[1];
        assert_eq!(
            with(LowSunGlint::default().with_elevation_degrees(0.0)).z,
            0.0,
            "0: never"
        );
        assert_eq!(
            with(LowSunGlint::default().with_elevation_degrees(f32::NAN)).z,
            0.0,
            "NaN: never"
        );
        assert_eq!(with(LowSunGlint::default().with_elevation_degrees(-10.0)).z, 0.0);
        assert_eq!(
            with(LowSunGlint::default().with_elevation_degrees(400.0)).z,
            90f32.to_radians()
        );
        let low = with(LowSunGlint::default().with_strength(-1.0).with_sharpness(0.0));
        assert_eq!((low.x, low.y), (1.0, 0.0), "exponent at least 1, strength not negative");
        let low = with(
            LowSunGlint::default()
                .with_strength(f32::NAN)
                .with_sharpness(f32::INFINITY),
        );
        assert_eq!((low.x, low.y), (600.0, 1.0), "not finite: the defaults");
    }

    /// The surface material as the GPU has it now.
    fn sent(ctx: &Ctx, material: Material) -> MaterialDesc {
        ctx.gfx.assets3d.material_descs[&material.id]
    }

    #[test]
    fn the_setters_reach_the_materials_at_the_next_update_and_rebuild_nothing() {
        crate::game::Game::new("water", 320, 180).run_headless_with(0, |ctx| {
            let e = Water::spawn(ctx, WaterDesc::lake(Vec2::ZERO, Vec2::splat(20.0), 0.0));
            update_water(ctx);
            let water = ctx.world.get::<Water>(e).unwrap();
            let (surface, under) = (water.material().unwrap(), water.parts().underwater.unwrap().1);
            let before = (
                sent(ctx, surface),
                sent(ctx, under),
                ctx.gfx.live_counts(),
                water.parts(),
            );

            let dusk = Color::rgb(0.3, 0.1, 0.05);
            let glint = WaterGlint::new(0.5, 200.0).with_low_sun(LowSunGlint::default());
            let water = ctx.world.get_mut::<Water>(e).unwrap();
            water.set_color(dusk, Vec3::new(0.1, 0.2, 0.3));
            water.set_foam(0.25, 0.8);
            water.set_glint(glint);
            assert_eq!(
                (water.desc().scatter, water.desc().foam, water.glint()),
                (dusk, 0.25, glint),
                "read back at once"
            );
            assert_eq!(sent(ctx, surface), before.0, "the GPU gets them at the update");

            update_water(ctx);
            let now = sent(ctx, surface);
            let [r, g, b, _] = crate::three::linear(dusk);
            assert_eq!(now.custom[0], Vec4::new(0.1, 0.2, 0.3, before.0.custom[0].w));
            assert_eq!(now.custom[1], Vec4::new(r, g, b, 0.25));
            assert_eq!(now.custom[2].w, 0.8);
            assert_eq!(now.custom_inputs.unwrap().values[..2], glint.inputs());
            let under_now = sent(ctx, under);
            assert_eq!(under_now.custom[0].truncate(), Vec3::new(0.1, 0.2, 0.3));
            assert_eq!(under_now.color, dusk);
            // Nothing else changed: the same shader, handles and counts.
            assert_eq!(now.shader, before.0.shader);
            assert_eq!(ctx.world.get::<Water>(e).unwrap().parts(), before.3);
            assert_eq!(ctx.gfx.live_counts(), before.2);

            // The same values again send nothing.
            let water = ctx.world.get_mut::<Water>(e).unwrap();
            water.set_color(dusk, Vec3::new(0.1, 0.2, 0.3));
            water.set_foam(0.25, 0.8);
            water.set_glint(glint);
            let (desc, drawing) = (water.desc.clone(), water.drawing.clone());
            let mut state = drawing.get();
            let drawn = drawn_for(ctx, &mut state, e, &desc, glint).unwrap();
            assert!(!drawn.look_changed, "no change, nothing to send");
        });
    }

    #[test]
    fn a_live_look_survives_an_origin_shift() {
        crate::game::Game::new("water", 320, 180).run_headless_with(0, |ctx| {
            let e = Water::spawn(ctx, WaterDesc::lake(Vec2::ZERO, Vec2::splat(20.0), 0.0));
            let glint = WaterGlint::new(0.3, 100.0);
            let water = ctx.world.get_mut::<Water>(e).unwrap();
            water.set_color(Color::rgb(0.4, 0.0, 0.0), Vec3::ONE);
            water.set_glint(glint);
            update_water(ctx);
            let parts = ctx.world.get::<Water>(e).unwrap().parts();
            let before = sent(ctx, parts.material);
            crate::origin::shift(ctx, Vec3::new(500.0, 0.0, 0.0));
            update_water(ctx);
            let water = ctx.world.get::<Water>(e).unwrap();
            assert_eq!(water.parts(), parts, "no shader was made again");
            assert_eq!(water.origin.x, 500.0, "the water followed the shift");
            let now = sent(ctx, water.material().unwrap());
            assert_eq!(now.custom[0].truncate(), Vec3::ONE);
            let [before, now] = [before, now].map(|m| m.custom_inputs.unwrap().values);
            assert_eq!(now[..2], glint.inputs());
            assert_eq!(now[2].z, before[2].z + 500.0, "the small patterns moved along");
            assert_ne!(now[3], before[3], "and the waves' phases");
            assert_eq!(now[5].x, -510.0, "the area's corner");
        });
    }
}
