//! What is drawn for the picture of a tileset that is missing: a box with
//! its number for every tile, so that the map can still be read.

use image::{ImageFormat, Rgba, RgbaImage};

use super::sets::Set;

/// The digits, three by five pixels each, row by row.
const DIGITS: [u16; 10] = [
    0b111_101_101_101_111,
    0b010_110_010_010_111,
    0b111_001_111_100_111,
    0b111_001_111_001_111,
    0b101_101_111_001_001,
    0b111_100_111_001_111,
    0b111_100_111_101_111,
    0b111_001_001_010_010,
    0b111_101_111_101_111,
    0b111_101_111_001_111,
];

/// The picture as the bytes of a PNG.
pub fn draw(set: &Set) -> Option<Vec<u8>> {
    let size = set.image_size();
    if size.min_element() < 1 || size.max_element() > 8192 {
        return None;
    }
    let mut image = RgbaImage::new(size.x as u32, size.y as u32);
    let tile = set.tile();
    for id in 0..set.count() {
        let corner = set.pixel(id);
        let mut put = |x: i32, y: i32, color: [u8; 4]| {
            let (x, y) = (corner.x + x, corner.y + y);
            if x < size.x && y < size.y {
                image.put_pixel(x as u32, y as u32, Rgba(color));
            }
        };
        for y in 0..tile.y {
            for x in 0..tile.x {
                let edge = x == 0 || y == 0 || x == tile.x - 1 || y == tile.y - 1;
                put(x, y, if edge { [255, 64, 190, 255] } else { [90, 30, 80, 200] });
            }
        }
        let digits: Vec<usize> = id.to_string().bytes().map(|b| usize::from(b - b'0')).collect();
        let wide = digits.len() as i32 * 4 - 1;
        let large = ((tile.x - 2) / wide.max(1)).min((tile.y - 2) / 5).clamp(1, 4);
        let from = [(tile.x - wide * large) / 2, (tile.y - 5 * large) / 2];
        for (i, digit) in digits.into_iter().enumerate() {
            for bit in 0..15 {
                if DIGITS[digit] >> (14 - bit) & 1 == 0 {
                    continue;
                }
                let (x, y) = (bit % 3 + i as i32 * 4, bit / 3);
                for dot in 0..large * large {
                    let (x, y) = (from[0] + x * large + dot % large, from[1] + y * large + dot / large);
                    if x >= 0 && y >= 0 && x < tile.x && y < tile.y {
                        put(x, y, [255, 235, 250, 255]);
                    }
                }
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}
