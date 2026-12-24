//! Pictures of grass, rock, sand and snow, made here: new ground looks like
//! ground before anybody has found pictures for it.

use std::path::{Path, PathBuf};

use ponko::terrain::{TerrainLayer, TerrainRule};

use crate::settings;

/// How many pixels a picture has along a side.
const SIDE: usize = 512;

struct Kind {
    name: &'static str,
    /// The dark, the middle and the bright color.
    colors: [[f32; 3]; 3],
    /// Bumps along a side, and how much each size of them counts.
    bumps: &'static [(usize, f32)],
    /// How much it is cracked, as rock is.
    cracked: f32,
}

const KINDS: [Kind; 4] = [
    Kind {
        name: "grass",
        colors: [[62.0, 92.0, 38.0], [98.0, 134.0, 56.0], [146.0, 170.0, 84.0]],
        bumps: &[(4, 0.5), (11, 0.4), (64, 0.55), (171, 0.8)],
        cracked: 0.0,
    },
    Kind {
        name: "rock",
        colors: [[74.0, 70.0, 68.0], [124.0, 119.0, 114.0], [172.0, 166.0, 158.0]],
        bumps: &[(4, 0.7), (9, 0.6), (23, 0.45), (64, 0.3), (171, 0.3)],
        cracked: 0.75,
    },
    Kind {
        name: "sand",
        colors: [[196.0, 170.0, 122.0], [219.0, 195.0, 146.0], [236.0, 216.0, 172.0]],
        bumps: &[(4, 0.5), (17, 0.3), (85, 0.3), (171, 0.5)],
        cracked: 0.0,
    },
    Kind {
        name: "snow",
        colors: [[214.0, 224.0, 238.0], [234.0, 240.0, 248.0], [250.0, 252.0, 255.0]],
        bumps: &[(4, 0.7), (13, 0.5), (64, 0.2)],
        cracked: 0.0,
    },
];

/// Noise from -1 to 1 that goes on over the edges, with `bumps` along a side.
fn noise(x: usize, y: usize, bumps: usize, seed: u32) -> f32 {
    let at = |v: usize| {
        let v = (v * bumps) as f32 / SIDE as f32;
        (v as usize, super::brush::soft(v.fract()))
    };
    let ((i, u), (j, v)) = (at(x), at(y));
    let corner = |a: usize, b: usize| {
        let p = glam::ivec2(((i + a) % bumps) as i32, ((j + b) % bumps) as i32);
        super::brush::chance(p, seed)
    };
    let low = corner(0, 0) * (1.0 - u) + corner(1, 0) * u;
    let high = corner(0, 1) * (1.0 - u) + corner(1, 1) * u;
    low * (1.0 - v) + high * v
}

fn picture(kind: &Kind, seed: u32) -> image::RgbImage {
    let whole: f32 = kind.bumps.iter().map(|(_, part)| part).sum();
    image::RgbImage::from_fn(SIDE as u32, SIDE as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let mut value = 0.0;
        for (i, &(bumps, part)) in kind.bumps.iter().enumerate() {
            let n = noise(x, y, bumps, seed + i as u32);
            // Ridges with a crease between them.
            let ridge = 1.0 - (n.abs() * 3.2).min(1.6);
            value += part * (n * (1.0 - kind.cracked) - ridge * 0.55 * kind.cracked);
        }
        let value = (value / whole * 1.9).clamp(-1.0, 1.0);
        let [dark, middle, bright] = &kind.colors;
        let to = if value < 0.0 { dark } else { bright };
        image::Rgb(std::array::from_fn(|c| {
            (middle[c] + (to[c] - middle[c]) * value.abs()).round() as u8
        }))
    })
}

/// Writes the pictures that aren't there yet into folder `ground` beside
/// a new terrain, whose assets are in `assets`; the layers with them.
/// `high` is how high the ground goes.
///
/// # Errors
/// Says which picture can't be written.
pub fn layers(assets: &Path, high: f32) -> Result<Vec<TerrainLayer>, String> {
    let mut made = Vec::new();
    for (i, kind) in KINDS.iter().enumerate() {
        let name = format!("ground/{}.png", kind.name);
        let file: PathBuf = assets.join(&name);
        if !file.exists() {
            let mut bytes = std::io::Cursor::new(Vec::new());
            let picture = picture(kind, 100 + 10 * i as u32);
            let written = picture.write_to(&mut bytes, image::ImageFormat::Png);
            written.map_err(|e| format!("{name}: {e}"))?;
            settings::write_bytes(&file, bytes.get_ref()).map_err(|e| format!("{name}: {e}"))?;
        }
        let layer = TerrainLayer::new(name).with_size(if kind.name == "rock" { 9.0 } else { 5.0 });
        made.push(match kind.name {
            "rock" => layer.with_rule(TerrainRule::steeper_than(36.0)),
            "sand" => layer.with_rule(TerrainRule::lower_than(1.4).with_max_slope(36.0)),
            "snow" if high >= 60.0 => layer.with_rule(TerrainRule::higher_than(high * 0.6).with_max_slope(48.0)),
            _ => layer,
        });
    }
    if high < 60.0 {
        made.pop();
    }
    Ok(made)
}
