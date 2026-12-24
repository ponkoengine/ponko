//! Shapes of ground: the ones a new terrain can start with, those a stamp
//! presses in, and pictures of heights from other programs.

use std::path::Path;

use glam::{DVec2, Vec2, dvec2};

use super::brush::{fractal, noise, soft};

/// What a new terrain looks like.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Form {
    #[default]
    Flat,
    Hills,
    Island,
    /// As a picture says.
    Picture,
}

impl Form {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Flat, "Flat"),
        (Self::Hills, "Hills"),
        (Self::Island, "Island"),
        (Self::Picture, "Picture"),
    ];

    /// The height at a place, both 0 to 1 over the ground, `size` metres
    /// wide, that goes from `low` to `high`.
    pub fn height(self, at: DVec2, size: f32, low: f32, high: f32, seed: u32) -> f32 {
        let place = at * f64::from(size);
        // Hills are as wide as land has them, however large the ground is.
        let wide = f64::from(size).min(400.0) * 0.55;
        // Bent, so that no two look the same.
        let bend = dvec2(
            f64::from(fractal(place / wide, seed + 40, 2)),
            f64::from(fractal(place / wide, seed + 50, 2)),
        );
        let place = place + bend * wide * 0.25;
        match self {
            Self::Flat | Self::Picture => 0.0f32.clamp(low, high),
            Self::Hills => {
                let hills = soft(fractal(place / wide, seed, 5) * 0.75 + 0.5);
                (low * 0.25) + (high * 0.55 - low * 0.25) * hills * hills
            }
            Self::Island => {
                let out = (at - 0.5).as_vec2() * 2.0;
                let round = out.length().max(out.abs().max_element() * 0.98);
                // Bays and capes, but none that reaches the edge.
                let ragged = soft((1.0 - out.abs().max_element()) / 0.3);
                let coast = 1.0 - round + 0.22 * ragged * fractal(place / (wide * 0.8), seed + 7, 4);
                // Sea, a flat beach, and land that rises behind it.
                let inland = soft((coast - 0.24) / 0.66);
                let ridges = 1.0 - noise(place / (wide * 0.45), seed + 3).abs() * 1.5;
                let hills = fractal(place / (wide * 0.5), seed, 5) * 0.35 + 0.55 + 0.3 * ridges * inland;
                let beach = ((coast - 0.17) / 0.07).clamp(-1.0, 1.0);
                let sea = soft((0.17 - coast) / 0.35) * low.min(-1.0) * 0.6;
                let shore = high * 0.018 * beach;
                (if coast < 0.17 { sea } else { 0.0 }) + shore + high * 0.62 * inland * hills.max(0.12)
            }
        }
        .clamp(low, high)
    }
}

/// What a stamp presses into the ground.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Press {
    #[default]
    Mountain,
    Crater,
    Plateau,
    Dune,
    Canyon,
    Picture,
}

impl Press {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Mountain, "Mountain"),
        (Self::Crater, "Crater"),
        (Self::Plateau, "Plateau"),
        (Self::Dune, "Dune"),
        (Self::Canyon, "Canyon"),
        (Self::Picture, "Picture"),
    ];

    /// The height at a place around the middle, -1 to 1 on both axes, as a
    /// part of the whole height.
    pub fn height(self, at: Vec2) -> f32 {
        let place = at.as_dvec2();
        let far = at.length() + 0.09 * fractal(place * 2.6, 61, 3);
        match self {
            Self::Mountain => {
                let ridge = |by: f64, seed| 1.0 - fractal(place * by, seed, 3).abs() * 2.0;
                let slope = (1.0 - far).max(0.0);
                let body = slope.powf(1.35) * (0.72 + 0.28 * ridge(2.2, 5));
                (body + 0.10 * soft(slope * 2.0) * ridge(5.0, 15)) * soft((1.0 - far) * 3.0)
            }
            Self::Crater => {
                let rim = (-((far - 0.66) / 0.13).powi(2)).exp();
                let bowl = -0.75 * soft((0.62 - far) / 0.5);
                (0.45 * rim + bowl) * soft((1.0 - far) / 0.25)
            }
            Self::Plateau => {
                let wall = soft((0.86 - far) / 0.13);
                let foot = 0.16 * soft((1.0 - far) / 0.2);
                (wall * (0.84 + 0.04 * fractal(place * 3.0, 9, 3)) + foot).min(1.0)
            }
            Self::Dune => {
                // Gentle towards the wind, steep behind.
                let bent = at.x + 0.35 * at.y * at.y;
                let along = soft(if bent < 0.25 {
                    (bent + 0.85) / 1.1
                } else {
                    (0.6 - bent) / 0.35
                });
                along * soft((0.95 - at.y.abs()) / 0.6)
            }
            Self::Canyon => {
                let way = at.y + 0.16 * noise(dvec2(place.x * 2.1, 0.5), 23) + 0.05 * noise(place * 6.0, 29);
                let deep = soft((0.34 - way.abs()) / 0.16);
                -deep * soft((1.0 - at.x.abs()) / 0.25)
            }
            Self::Picture => 0.0,
        }
    }
}

/// A square picture of heights, 0 black to 1 white, row by row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heights {
    pub side: usize,
    pub values: Vec<f32>,
}

impl Heights {
    /// Reads a picture, or a RAW file: 16 bits a height, the low byte first,
    /// as other terrain programs write them.
    ///
    /// # Errors
    /// Says what is wrong with the file.
    pub fn read(file: &Path) -> Result<Self, String> {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes = std::fs::read(file).map_err(|e| format!("{name}: {e}"))?;
        let end = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if ["raw", "r16", "r8"].contains(&end.as_str()) {
            return Self::raw(&bytes, end == "r8").ok_or_else(|| {
                format!(
                    "{name}: a RAW file of heights is a square with 16 bits for each: this one has {} bytes",
                    bytes.len()
                )
            });
        }
        let picture = image::load_from_memory(&bytes).map_err(|e| format!("{name}: {e}"))?;
        let picture = picture.into_luma16();
        let (w, h) = (picture.width() as usize, picture.height() as usize);
        // The middle of one that isn't square.
        let side = w.min(h);
        if side < 2 {
            return Err(format!("{name} is too small for ground"));
        }
        let (left, top) = ((w - side) / 2, (h - side) / 2);
        let all = picture.as_raw();
        let row = |y: usize| &all[(y + top) * w + left..][..side];
        let values = (0..side).flat_map(row).map(|&v| f32::from(v) / 65535.0).collect();
        Ok(Self { side, values })
    }

    fn raw(bytes: &[u8], small: bool) -> Option<Self> {
        let count = if small { bytes.len() } else { bytes.len() / 2 };
        let side = count.isqrt();
        if side < 2 || side * side != count || (!small && !bytes.len().is_multiple_of(2)) {
            return None;
        }
        let values = if small {
            bytes.iter().map(|&v| f32::from(v) / 255.0).collect()
        } else {
            let pairs = bytes.as_chunks::<2>().0;
            pairs
                .iter()
                .map(|&v| f32::from(u16::from_le_bytes(v)) / 65535.0)
                .collect()
        };
        Some(Self { side, values })
    }

    /// The value at a place, both 0 to 1 from edge to edge.
    pub fn at(&self, place: DVec2) -> f32 {
        let last = self.side - 1;
        let p = place.clamp(DVec2::ZERO, DVec2::ONE) * last as f64;
        let (x, z) = ((p.x as usize).min(last), (p.y as usize).min(last));
        let (u, v) = ((p.x - x as f64) as f32, (p.y - z as f64) as f32);
        let at = |x: usize, z: usize| self.values[z.min(last) * self.side + x.min(last)];
        let low = at(x, z) * (1.0 - u) + at(x + 1, z) * u;
        let high = at(x, z + 1) * (1.0 - u) + at(x + 1, z + 1) * u;
        low * (1.0 - v) + high * v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_island_of_new_ground_has_sea_all_around_and_land_in_the_middle() {
        for seed in 0..6 {
            let at = |x: f64, z: f64| Form::Island.height(dvec2(x, z), 256.0, -20.0, 80.0, seed);
            for i in 0..=20 {
                let along = f64::from(i) / 20.0;
                for (x, z) in [(along, 0.0), (along, 1.0), (0.0, along), (1.0, along)] {
                    assert!(at(x, z) < -1.0, "{seed}: {} at {x}, {z}", at(x, z));
                }
            }
            let inside = (0..100).map(|i| at(0.3 + 0.04 * f64::from(i % 10), 0.3 + 0.04 * f64::from(i / 10)));
            assert!(inside.fold(0.0, f32::max) > 15.0, "{seed}");
        }
    }

    #[test]
    fn raw_ground_of_16_bits_comes_in_as_it_is() {
        let bytes: Vec<u8> = [0u16, 65535, 256, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
        let read = Heights::raw(&bytes, false).unwrap();
        assert_eq!(read.side, 2);
        assert_eq!(read.at(dvec2(1.0, 0.0)), 1.0);
        assert_eq!((read.at(dvec2(0.0, 1.0)) * 65535.0).round(), 256.0);
        assert_eq!(Heights::raw(&bytes[..6], false), None, "not a square");
    }
}
