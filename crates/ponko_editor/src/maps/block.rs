//! RPG Maker's grounds: a block of two by three tiles whose quarters are put
//! together to all 47 tiles.

use std::collections::BTreeMap;

use glam::{IVec2, ivec2};
use image::RgbaImage;
use ponko::tilemap::{AutoTile, TerrainMarks};

/// How many of the 47 tiles are beside each other.
pub const ACROSS: i32 = 8;

/// Whether these tiles are such a block: where it begins.
pub fn is_one(at: &[IVec2]) -> Option<IVec2> {
    let from = at.iter().copied().reduce(IVec2::min)?;
    let inside = at.iter().all(|at| (*at - from).cmplt(ivec2(2, 3)).all());
    (at.len() == 6 && inside).then_some(from)
}

/// The quarter of the block that a tile shows at `quarter`, whose own corner
/// is on the side of `x` and `y`, counted in quarters from the block's corner.
fn quarter(quarter: IVec2, x: bool, y: bool, corner: bool) -> IVec2 {
    if x && y && !corner {
        // Its second tile has the inner corners.
        return ivec2(2, 0) + quarter;
    }
    // Below there is a ground of two by two tiles: across the border runs
    // on the outside, within it is whole.
    let part = |q: i32, goes_on: bool| match (q, goes_on) {
        (0, true) => 2,
        (0, false) => 0,
        (_, true) => 1,
        _ => 3,
    };
    ivec2(part(quarter.x, x), 2 + part(quarter.y, y))
}

/// The picture of all 47 tiles, eight in a row, from the block at `from`,
/// and what each shows.
pub fn tiles(picture: &RgbaImage, from: IVec2, tile: IVec2) -> (RgbaImage, BTreeMap<u32, TerrainMarks>) {
    let half = tile / 2;
    let masks = AutoTile::BLOB_MASKS;
    let rows = (masks.len() as i32 + ACROSS - 1) / ACROSS;
    let mut out = RgbaImage::new((ACROSS * tile.x) as u32, (rows * tile.y) as u32);
    let mut marks = BTreeMap::new();
    for (id, mask) in (0..).zip(masks) {
        let around: [u8; 8] = std::array::from_fn(|i| mask >> i & 1);
        marks.insert(id, TerrainMarks { middle: 1, around });
        let to = ivec2(id as i32 % ACROSS, id as i32 / ACROSS) * tile;
        for (q, side, updown, corner) in [
            (ivec2(0, 0), 6, 0, 7),
            (ivec2(1, 0), 2, 0, 1),
            (ivec2(0, 1), 6, 4, 5),
            (ivec2(1, 1), 2, 4, 3),
        ] {
            let source = quarter(q, around[side] == 1, around[updown] == 1, around[corner] == 1);
            for y in 0..half.y {
                for x in 0..half.x {
                    let (read, write) = (from + source * half + ivec2(x, y), to + q * half + ivec2(x, y));
                    if let Some(pixel) = picture.get_pixel_checked(read.x as u32, read.y as u32) {
                        out.put_pixel(write.x as u32, write.y as u32, *pixel);
                    }
                }
            }
        }
    }
    (out, marks)
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn a_block_gives_tiles_whose_borders_are_where_nothing_goes_on() {
        // A block with a line of one pixel around its lower part, and a dot
        // in each inner corner.
        let mut block = RgbaImage::from_pixel(16, 24, Rgba([90, 160, 70, 255]));
        let dark = Rgba([0, 0, 0, 255]);
        for (x, y, pixel) in block.enumerate_pixels_mut() {
            let line = y >= 8 && (x == 0 || x == 15 || y == 8 || y == 23);
            let dot = y < 8 && (x == 8 || x == 15) && (y == 0 || y == 7);
            if line || dot {
                *pixel = dark;
            }
        }
        let (all, marks) = tiles(&block, IVec2::ZERO, ivec2(8, 8));
        assert_eq!((all.dimensions(), marks.len()), ((64, 48), 47));
        for (id, marks) in marks {
            for (i, by) in TerrainMarks::PLACES.into_iter().enumerate() {
                let at = |by: i32| [0, 4, 7][(by + 1) as usize];
                let (x, y) = (id % 8 * 8 + at(by.x), id / 8 * 8 + at(by.y));
                let ends = marks.around[i] == 0;
                assert_eq!(*all.get_pixel(x, y) == dark, ends, "tile {id} at {by}");
            }
        }
    }

    #[test]
    fn a_block_is_two_by_three_tiles() {
        let block = |n: i32| (0..n).map(|i| ivec2(4 + i % 2, 3 + i / 2)).collect::<Vec<_>>();
        assert_eq!(is_one(&block(6)), Some(ivec2(4, 3)));
        assert_eq!(is_one(&block(4)), None);
        assert_eq!(is_one(&(0..6).map(|x| ivec2(x, 0)).collect::<Vec<_>>()), None);
    }
}
