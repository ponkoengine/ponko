//! Planets: a globe drawn with levels of detail, map projections, an orbit
//! camera for it and the hand-over to a flat map. See [`crate::planet`].

mod camera;
mod geo;
mod globe;
mod projection;

pub use camera::{GlobeCamera, GlobePose, Handover, HandoverViews};
pub use geo::LatLon;
pub use globe::{PLANET_MAX_LEVELS, PatchSamples, Planet, PlanetAtmosphere, PlanetDesc, PlanetPatch, PlanetStats};
pub use projection::MapProjection;

use crate::color::Color;
use crate::ctx::Ctx;
use crate::render::{Blend, Material, MaterialDesc};
use glam::Vec4;

/// The planet surface shader: the day colour lit by the sun (the vertex
/// colour), the ground's own light on the night side (`uv1.x`), and water
/// (`uv1.y`) smooth, so the sun glints on it. The planet's centre comes in
/// `material.custom[3]` (kept up to date by the `Planet`).
pub(crate) const PLANET_SHADER: &str = "
fn planet_up(world: vec3<f32>) -> vec3<f32> {
    let center = material.custom[3].xyz - ponko_render_origin();
    return normalize(world - center);
}

fn surface(s: Surface) -> Surface {
    var out = s;
    let up = planet_up(s.world);
    let sun = dot(up, frame.sun_dir.xyz);
    // Night falls over a band either side of the terminator.
    let night = smoothstep(material.custom[1].x, -material.custom[1].x, sun);
    out.emissive += material.custom[0].rgb * (material.custom[0].w * s.uv1.x * night);
    let water = clamp(s.uv1.y, 0.0, 1.0);
    out.roughness = mix(material.custom[1].y, material.custom[1].z, water);
    out.metallic = 0.0;
    return out;
}
";

/// The air around a planet: a shell drawn additively, brightest just over
/// the limb and fading out to the shell's edge and over the disc, lit on
/// the day side and reddened toward the terminator.
pub(crate) const ATMOSPHERE_SHADER: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    let up = normalize(s.normal);
    let facing = clamp(abs(dot(up, s.view)), 0.0, 1.0);
    // How close the view ray passes to the centre, as a share of the
    // shell's radius; the ground's edge is at material.custom[1].x.
    let reach = sqrt(max(1.0 - facing * facing, 0.0));
    let ground = material.custom[1].x;
    let above = (reach - ground) / max(1.0 - ground, 1e-4);
    var density = 0.0;
    if above >= 0.0 {
        density = (1.0 - above) * (1.0 - above);
    } else {
        density = exp(above * material.custom[1].y);
    }
    let sun = dot(up, frame.sun_dir.xyz);
    let day = smoothstep(-0.25, 0.3, sun);
    let dusk = 1.0 - smoothstep(-0.1, 0.45, sun);
    let tint = mix(material.custom[0].rgb, vec3<f32>(1.0, 0.45, 0.2), dusk * 0.6);
    out.unlit = true;
    out.albedo = vec3<f32>(0.0);
    out.emissive = tint * (material.custom[0].w * day) * frame.sun_color.rgb;
    out.alpha = clamp(density, 0.0, 1.0);
    return out;
}
";

/// How the ready-made planet material looks: see [`planet_material`].
///
/// New fields may be added in any release: start from
/// [`PlanetLook::default`] and the `with_*` methods.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PlanetLook {
    /// The colour of the ground's own light at night (sRGB). Default a
    /// warm sodium orange.
    pub night_color: Color,
    /// How bright the night lights are where
    /// [`PatchSamples::night`] is 1. Default 4.
    pub night_strength: f32,
    /// How wide the band of dusk is, as the sine of the sun's height over
    /// the horizon either side of the terminator. Default 0.1.
    pub dusk: f32,
    /// The roughness of land. Default 0.9.
    pub land_roughness: f32,
    /// The roughness of water: lower is a smaller, brighter glint.
    /// Default 0.12.
    pub water_roughness: f32,
}

impl Default for PlanetLook {
    fn default() -> Self {
        Self {
            night_color: Color::rgb(1.0, 0.72, 0.35),
            night_strength: 4.0,
            dusk: 0.1,
            land_roughness: 0.9,
            water_roughness: 0.12,
        }
    }
}

impl PlanetLook {
    with_fields! {
        /// Sets [`night_color`](Self::night_color).
        night_color: Color => with_night_color;
        /// Sets [`night_strength`](Self::night_strength).
        night_strength: f32 => with_night_strength;
        /// Sets [`dusk`](Self::dusk).
        dusk: f32 => with_dusk;
        /// Sets [`land_roughness`](Self::land_roughness).
        land_roughness: f32 => with_land_roughness;
        /// Sets [`water_roughness`](Self::water_roughness).
        water_roughness: f32 => with_water_roughness;
    }
}

/// A material for a [`Planet`]: the day colour ([`PatchSamples::colors`])
/// lit by the scene's sun, so the side away from it is dark; the ground's
/// own light ([`PatchSamples::night`]) on the night side only, fading in
/// over the dusk band; and water ([`PatchSamples::water`]) smooth enough for
/// the sun to glint on. Its shader reads the planet's centre from the
/// material's `custom[3]`, which the planet drawing it keeps up to date.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::planet::{planet_material, PlanetLook};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let ground = planet_material(ctx, PlanetLook::default().with_night_strength(6.0));
///     let _ = ground;
/// });
/// ```
pub fn planet_material(ctx: &mut Ctx, look: PlanetLook) -> Material {
    let shader = ctx.gfx.create_shader("ponko planet", PLANET_SHADER);
    let night = crate::three::linear(look.night_color);
    ctx.gfx.create_material(
        MaterialDesc::color(Color::WHITE)
            .with_roughness(look.land_roughness)
            .with_shader(shader)
            .with_custom([
                Vec4::new(night[0], night[1], night[2], look.night_strength),
                Vec4::new(look.dusk.max(1e-3), look.land_roughness, look.water_roughness, 0.0),
                Vec4::ZERO,
                Vec4::ZERO,
            ]),
    )
}

/// The atmosphere material: an additive, unlit shell.
pub(crate) fn atmosphere_material(ctx: &mut Ctx, air: &PlanetAtmosphere, ground_share: f32) -> Material {
    let shader = ctx.gfx.create_shader("ponko planet air", ATMOSPHERE_SHADER);
    let color = crate::three::linear(air.color);
    ctx.gfx.create_material(
        MaterialDesc::color(Color::WHITE)
            .with_blend(Blend::Additive)
            .with_shader(shader)
            .with_custom([
                Vec4::new(color[0], color[1], color[2], air.strength),
                Vec4::new(ground_share, air.falloff, 0.0, 0.0),
                Vec4::ZERO,
                Vec4::ZERO,
            ]),
    )
}
