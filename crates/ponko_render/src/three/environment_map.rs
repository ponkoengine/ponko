//! Linear HDR sources shared by scene lighting and reflection probes.
use std::sync::{Arc, OnceLock};

use glam::Vec3;
use image::Rgb32FImage;

use crate::error::{Error, ErrorKind, OrPanic as _};
use crate::gfx::Graphics;

use super::probe::cube_direction;

/// An HDR environment for [`SceneSettings::environment`](super::SceneSettings::environment).
/// Create one from a [panorama](Graphics::load_environment), six
/// [cube faces](Graphics::load_environment_cube), or [a neutral studio](Self::studio).
/// Cloning shares the image. The renderer prefilters it for reflections and
/// diffuse lighting when it is first used.
#[derive(Clone)]
pub struct EnvironmentMap(pub(crate) Arc<Vec<u16>>);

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

    fn sample(mut sample: impl FnMut(u32, f32, f32) -> Vec3) -> Self {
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

fn bilinear(image: &Rgb32FImage, u: f32, v: f32, wrap_x: bool) -> Vec3 {
    let (width, height) = (image.width() as i32, image.height() as i32);
    let (u, v) = (u * width as f32 - 0.5, v * height as f32 - 0.5);
    let (x, y) = (u.floor() as i32, v.floor() as i32);
    let sample = |x: i32, y: i32| {
        let x = if wrap_x {
            x.rem_euclid(width)
        } else {
            x.clamp(0, width - 1)
        };
        Vec3::from_array(image.get_pixel(x as u32, y.clamp(0, height - 1) as u32).0)
            .clamp(Vec3::ZERO, Vec3::splat(65504.0))
    };
    let (du, dv) = (u - u.floor(), v - v.floor());
    sample(x, y)
        .lerp(sample(x + 1, y), du)
        .lerp(sample(x, y + 1).lerp(sample(x + 1, y + 1), du), dv)
}

/// # Loading environment maps
impl Graphics {
    /// Loads an environment image from the asset sources or `assets/`: HDR
    /// or EXR (linear light, best), or any other image the engine reads
    /// (PNG, JPEG...), whose 8-bit colors are taken as sRGB and are never
    /// brighter than 1. The latitude-longitude image is 2:1, with +Y at the
    /// top and +X at the center.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// ctx.scene3d.environment = Some(ctx.gfx.load_environment("studio.hdr"));
    /// # }
    /// ```
    ///
    /// # Panics
    /// If the image is missing or isn't a 2:1 panorama;
    /// [`try_load_environment`](Self::try_load_environment) returns the error.
    #[track_caller]
    pub fn load_environment(&self, path: &str) -> EnvironmentMap {
        self.try_load_environment(path).or_panic()
    }

    /// [`load_environment`](Self::load_environment) with errors as values.
    ///
    /// # Errors
    ///
    /// Returns the asset lookup/read error if it can't be read, [`Decode`](ErrorKind::Decode)
    /// for invalid image data or non-finite radiance, or [`Invalid`](ErrorKind::Invalid)
    /// for an image whose aspect ratio isn't 2:1.
    pub fn try_load_environment(&self, path: &str) -> Result<EnvironmentMap, Error> {
        let _loading = crate::slow_frames::loading("load_environment", path);
        let image = self.read_environment_image(path)?;
        if image.width() != image.height().saturating_mul(2) || image.height() == 0 {
            return Err(Error::new(ErrorKind::Invalid, "environment image must have 2:1 aspect ratio").with_path(path));
        }
        Ok(EnvironmentMap::sample(|face, u, v| {
            let d = cube_direction(face, u, v);
            let u = d.z.atan2(d.x) / std::f32::consts::TAU + 0.5;
            let v = 0.5 - d.y.asin() / std::f32::consts::PI;
            bilinear(&image, u, v, true)
        }))
    }

    /// Loads a cubemap as six images (of the formats
    /// [`load_environment`](Self::load_environment) reads), in the order
    /// +X, -X, +Y, -Y, +Z, -Z. At each face center the directions to
    /// the right and up are respectively (-Z, +Y), (+Z, +Y), (+X, -Z),
    /// (+X, +Z), (+X, +Y) and (-X, +Y).
    ///
    /// # Panics
    /// If a face is missing or the faces aren't equal-size squares;
    /// [`try_load_environment_cube`](Self::try_load_environment_cube)
    /// returns the error.
    #[track_caller]
    pub fn load_environment_cube(&self, paths: [&str; 6]) -> EnvironmentMap {
        self.try_load_environment_cube(paths).or_panic()
    }

    /// [`load_environment_cube`](Self::load_environment_cube) with errors as
    /// values.
    ///
    /// # Errors
    ///
    /// Returns the asset lookup, read and decode errors of
    /// [`try_load_environment`](Self::try_load_environment), or
    /// [`Invalid`](ErrorKind::Invalid) if the faces aren't equal-size squares.
    pub fn try_load_environment_cube(&self, paths: [&str; 6]) -> Result<EnvironmentMap, Error> {
        let mut images = Vec::with_capacity(6);
        let mut side = None;
        for path in paths {
            let image = self.read_environment_image(path)?;
            let width = image.width();
            if width == 0 || width != image.height() || width != *side.get_or_insert(width) {
                return Err(
                    Error::new(ErrorKind::Invalid, "environment cube faces must be equal-size squares").with_path(path),
                );
            }
            images.push(image);
        }
        Ok(EnvironmentMap::sample(|face, u, v| {
            bilinear(&images[face as usize], u, v, false)
        }))
    }

    fn read_environment_image(&self, path: &str) -> Result<Rgb32FImage, Error> {
        let found = self.asset_sources.find(path)?;
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let limits = self.asset_sources.image_limits();
        let image = limits.scope(&origin, || {
            crate::assets::decode_light(&bytes, path, &origin.describe(path))
        })?;
        if image.pixels().any(|p| !Vec3::from_array(p.0).is_finite()) {
            return Err(Error::decode(path, "environment image contains non-finite radiance"));
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{ImageLimits, MemorySource};
    use crate::ctx::Ctx;

    fn with_file(name: &str, bytes: &[u8]) -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::splat(64.0));
        ctx.assets
            .add_source(MemorySource::new("sky").with(name, bytes.to_vec()));
        ctx
    }

    /// The mean of a map's light, per channel.
    fn mean(map: &EnvironmentMap) -> Vec3 {
        let sum: Vec3 = (map.0.as_chunks::<4>().0.iter())
            .map(|p| Vec3::from_array(std::array::from_fn(|c| half::f16::from_bits(p[c]).to_f32())))
            .sum();
        sum / (map.0.len() / 4) as f32
    }

    #[test]
    fn eight_bit_faces_are_read_as_srgb() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([188, 255, 0]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let ctx = with_file("face.png", png.get_ref());
        let map = ctx.gfx.try_load_environment_cube(["face.png"; 6]).unwrap();
        assert!(
            (mean(&map) - Vec3::new(0.503, 1.0, 0.0)).length() < 0.01,
            "{}",
            mean(&map)
        );
    }

    /// `ponko package` turns a PNG into KTX2 under its own name.
    #[cfg(feature = "compressed-textures")]
    #[test]
    fn packaged_faces_light_as_their_pngs_do() {
        let png = include_bytes!("../../tests/fixtures/textures/card.png");
        let ktx2 = include_bytes!("../../tests/fixtures/textures/card.ktx2");
        let [a, b] = [&png[..], &ktx2[..]].map(|bytes| {
            let ctx = with_file("sky/px.png", bytes);
            ctx.gfx.try_load_environment_cube(["sky/px.png"; 6]).unwrap()
        });
        let apart: f32 = (a.0.iter().zip(&*b.0))
            .map(|(&a, &b)| (half::f16::from_bits(a).to_f32() - half::f16::from_bits(b).to_f32()).abs())
            .sum::<f32>()
            / a.0.len() as f32;
        assert!(apart < 0.01, "{apart}");
        assert!(mean(&a).min_element() > 0.05, "the card isn't black");
    }

    #[test]
    fn environments_keep_to_the_image_limits() {
        let png = include_bytes!("../../tests/fixtures/textures/card.png");
        let mut ctx = with_file("face.png", png);
        ctx.assets.set_source_image_limits("sky", ImageLimits::new(32, 1 << 20));
        let err = ctx.gfx.try_load_environment_cube(["face.png"; 6]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Limit, "{err}");
    }
}
