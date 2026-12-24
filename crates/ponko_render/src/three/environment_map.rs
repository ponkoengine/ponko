//! Linear HDR sources shared by scene lighting and reflection probes.

use std::sync::{Arc, OnceLock};

use glam::Vec3;

use super::probe::cube_direction;

/// An HDR environment for [`SceneSettings::environment`](super::SceneSettings::environment).
/// Create one from a [panorama](Graphics::load_environment), six
/// [cube faces](Graphics::load_environment_cube), or [a neutral studio](Self::studio).
/// Cloning shares the image. The renderer prefilters it for reflections and
/// diffuse lighting when it is first used.
#[derive(Clone)]
pub struct EnvironmentMap(#[doc(hidden)] pub Arc<Vec<u16>>);

impl std::fmt::Debug for EnvironmentMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvironmentMap").finish_non_exhaustive()
    }
}

impl EnvironmentMap {
    /// A procedural, neutral studio with a broad ceiling light, two
    /// softboxes and dim fill. Requires no external image.
    #[must_use]
    pub fn studio() -> Self {
        static STUDIO: OnceLock<EnvironmentMap> = OnceLock::new();
        STUDIO
            .get_or_init(|| {
                let panels = [
                    (Vec3::new(-0.6, 1.0, 0.6).normalize(), 1.65, 9),
                    (Vec3::new(0.8, 0.55, 0.1).normalize(), 0.9, 18),
                    (Vec3::new(0.0, 0.8, -1.0).normalize(), 0.6, 12),
                ];
                Self::sample(|face, u, v| {
                    let d = cube_direction(face, u, v);
                    let fill = 0.045 + d.y.max(0.0) * 0.10;
                    let panels: f32 = panels
                        .iter()
                        .map(|&(axis, strength, sharpness)| strength * d.dot(axis).max(0.0).powi(sharpness))
                        .sum();
                    Vec3::splat(fill + panels)
                })
            })
            .clone()
    }

    #[doc(hidden)]
    pub fn sample(mut sample: impl FnMut(u32, f32, f32) -> Vec3) -> Self {
        let mut pixels = Vec::with_capacity(768 * 128 * 4);
        for y in 0..128 {
            for x in 0..768 {
                let c = sample(x / 128, ((x % 128) as f32 + 0.5) / 128.0, (y as f32 + 0.5) / 128.0);
                pixels.extend(
                    c.clamp(Vec3::ZERO, Vec3::splat(65504.0))
                        .to_array()
                        .map(|v| half::f16::from_f32(v).to_bits()),
                );
                // How much of the engine's own sky it shows: none.
                pixels.push(half::f16::ZERO.to_bits());
            }
        }
        Self(Arc::new(pixels))
    }
}
