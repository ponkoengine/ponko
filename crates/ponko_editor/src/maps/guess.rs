//! Guesses how a picture is cut into tiles, from its name and from where
//! its colours change.

use glam::{IVec2, ivec2};
use image::RgbaImage;

use super::sets::fits;

/// How a picture is cut into tiles, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cuts {
    pub tile: IVec2,
    /// Around all of them, and between them.
    pub margin: i32,
    pub spacing: i32,
}

impl Cuts {
    pub const fn square(side: i32) -> Self {
        Self {
            tile: IVec2::splat(side),
            margin: 0,
            spacing: 0,
        }
    }
}

const SIDES: [i32; 15] = [8, 10, 12, 16, 18, 20, 21, 24, 32, 40, 48, 64, 70, 96, 128];

/// The size of tiles in a file's name: `town_16x16.png`, `grass-32.png`.
fn in_name(name: &str) -> Option<IVec2> {
    let numbers = |text: &str| text.parse::<i32>().ok().filter(|n| (4..=512).contains(n));
    let stem = name.rsplit('/').next()?.split('.').next()?.to_ascii_lowercase();
    let words: Vec<&str> = stem.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let pair = words.iter().rev().find_map(|word| {
        let (w, h) = word.trim_end_matches("px").split_once('x')?;
        Some(ivec2(numbers(w)?, numbers(h)?))
    });
    let one = || {
        let word = words.iter().rev().find_map(|word| numbers(word.trim_end_matches("px")));
        word.filter(|n| SIDES.contains(n)).map(IVec2::splat)
    };
    pair.or_else(one)
}

/// How much the colour changes in front of each column, and each row.
fn changes(image: &RgbaImage) -> [Vec<f32>; 2] {
    let (w, h) = image.dimensions();
    let pixel = |x: u32, y: u32| {
        let [r, g, b, a] = image.get_pixel(x, y).0.map(i32::from);
        [r * a / 255, g * a / 255, b * a / 255, a]
    };
    let mut out = [vec![0.0; w as usize], vec![0.0; h as usize]];
    // Some of a large one say enough.
    let (dx, dy) = ((w / 512).max(1), (h / 512).max(1));
    let off = |a: [i32; 4], b: [i32; 4]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<i32>() as f32;
    for y in (0..h).step_by(dy as usize) {
        for x in 1..w {
            out[0][x as usize] += off(pixel(x, y), pixel(x - 1, y));
        }
    }
    for y in 1..h {
        for x in (0..w).step_by(dx as usize) {
            out[1][y as usize] += off(pixel(x, y), pixel(x, y - 1));
        }
    }
    out
}

/// How much more changes where tiles of `side` begin than elsewhere.
fn stands_out(changes: &[f32], side: i32) -> f32 {
    let side = side as usize;
    let mean = |list: &mut dyn Iterator<Item = f32>| {
        let (sum, n) = list.fold((0.0, 0), |(sum, n), v| (sum + v, n + 1));
        if n == 0 { 0.0 } else { sum / n as f32 }
    };
    let on = mean(&mut changes.iter().copied().skip(side).step_by(side));
    let all = mean(&mut changes.iter().copied().skip(1));
    if all <= 0.0 { 1.0 } else { on / all }
}

/// Whether what is between tiles of these cuts holds nothing.
fn is_apart(image: &RgbaImage, by: Cuts) -> bool {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let fits = fits(ivec2(w, h), by.tile, by.margin, by.spacing);
    if fits.min_element() < 1 || fits.element_product() < 4 {
        return false;
    }
    let step = by.tile + by.spacing;
    let between = |at: i32, step: i32, tile: i32| (at - by.margin).rem_euclid(step) >= tile;
    let first = image.get_pixel(0, 0).0;
    let empty = |x: i32, y: i32| {
        let pixel = image.get_pixel(x as u32, y as u32).0;
        pixel[3] == 0 || (by.margin > 0 && pixel == first)
    };
    let columns = (0..w).filter(|x| between(*x, step.x, by.tile.x));
    let rows = (0..h).filter(|y| between(*y, step.y, by.tile.y));
    let mut seen = 0;
    for x in columns {
        seen += 1;
        if !(0..h).all(|y| empty(x, y)) {
            return false;
        }
    }
    for y in rows {
        seen += 1;
        if !(0..w).all(|x| empty(x, y)) {
            return false;
        }
    }
    seen > 0
}

/// How `image`, a file called `name`, is probably cut into tiles.
pub fn cuts(image: &RgbaImage, name: &str) -> Cuts {
    let size = ivec2(image.width() as i32, image.height() as i32);
    let whole = |tile: IVec2| (size % tile) == IVec2::ZERO;
    let named = in_name(name);
    if let Some(tile) = named.filter(|tile| whole(*tile)) {
        return Cuts {
            tile,
            ..Cuts::square(1)
        };
    }
    let sides: Vec<IVec2> = named.map_or_else(|| SIDES.map(IVec2::splat).to_vec(), |tile| vec![tile]);
    for &tile in &sides {
        for (margin, spacing) in [(0, 1), (1, 1), (0, 2), (2, 2), (1, 2)] {
            let by = Cuts { tile, margin, spacing };
            let used = fits(size, tile, margin, spacing) * (tile + spacing) - spacing + 2 * margin;
            if used == size && is_apart(image, by) {
                return by;
            }
        }
    }
    let [across, down] = changes(image);
    let good = |side: i32| stands_out(&across, side).min(stands_out(&down, side) * 1.2);
    let fitting: Vec<(i32, f32)> = SIDES
        .into_iter()
        .filter(|side| whole(IVec2::splat(*side)) && size.min_element() >= *side)
        .map(|side| (side, good(side)))
        .collect();
    let best = fitting.iter().map(|(_, good)| *good).fold(0.0, f32::max);
    // Every second tile's edge stands out as much: the smallest is it.
    let clear = fitting.iter().find(|(_, good)| best > 1.2 && *good >= best * 0.8);
    let usual = || [16, 32, 8].into_iter().find(|side| whole(IVec2::splat(*side)));
    Cuts::square(clear.map(|(side, _)| *side).or_else(usual).unwrap_or(16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// Tiles of `side` in noisy colours of their own, `gap` pixels apart.
    fn sheet(side: u32, gap: u32) -> RgbaImage {
        let (across, down) = (6, 4);
        let step = side + gap;
        RgbaImage::from_fn(across * step - gap, down * step - gap, |x, y| {
            if x % step >= side || y % step >= side {
                return Rgba([0; 4]);
            }
            let n = (x / step * 7 + y / step * 13) as u8;
            let noise = (x * 31 ^ y * 17) as u8 % 24;
            let color = [
                n.wrapping_mul(23),
                200u8.wrapping_sub(n.wrapping_mul(11)),
                n.wrapping_mul(5),
            ];
            let [r, g, b] = color.map(|c| c.wrapping_add(noise));
            Rgba([r, g, b, 255])
        })
    }

    #[test]
    fn the_size_of_tiles_is_seen_in_the_picture() {
        for side in [8, 16, 18, 32] {
            let by = cuts(&sheet(side, 0), "tiles.png");
            assert_eq!(by, Cuts::square(side as i32));
        }
        let by = cuts(&sheet(16, 1), "tiles.png");
        assert_eq!((by.tile, by.margin, by.spacing), (IVec2::splat(16), 0, 1));
    }

    #[test]
    fn a_name_that_says_the_size_is_believed_if_it_can_be() {
        assert_eq!(cuts(&sheet(16, 0), "art/town_32x16.png").tile, ivec2(32, 16));
        assert_eq!(cuts(&sheet(16, 0), "grass-32.png").tile, IVec2::splat(32));
        assert_eq!(cuts(&sheet(16, 0), "grass-70.png").tile, IVec2::splat(16));
        assert_eq!(in_name("level2.png"), None);
    }
}
