//! Sees in a picture which tiles join up on which side: a side that looks
//! like that of the full tile goes on there.

use std::collections::{BTreeMap, HashSet};

use glam::{IVec2, Vec4, ivec2, vec4};
use image::RgbaImage;
use ponko::tilemap::{TerrainKind, TerrainMarks};

use super::sets::Set;

/// What was seen.
#[derive(Debug)]
pub struct Seen {
    pub kind: TerrainKind,
    /// The first terrain is 1; 2 is what its corners blend into.
    pub marks: BTreeMap<u32, TerrainMarks>,
    pub terrains: usize,
}

/// How a tile looks at its eight places and in the middle, as premultiplied
/// colors. Of a side both halves are looked at, of a corner twice the same.
struct Look {
    id: u32,
    around: [[Vec4; 2]; 8],
    middle: Vec4,
}

fn look(picture: &RgbaImage, set: &Set, id: u32) -> Option<Look> {
    let (from, size) = (set.pixel(id), set.tile());
    let mean = |lo: IVec2, hi: IVec2| {
        let mut sum = Vec4::ZERO;
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let at = from + ivec2(x, y);
                let pixel = u32::try_from(at.x).ok().zip(u32::try_from(at.y).ok());
                let Some(pixel) = pixel.and_then(|(x, y)| picture.get_pixel_checked(x, y)) else {
                    continue;
                };
                let [r, g, b, a] = pixel.0.map(|v| f32::from(v) / 255.0);
                sum += vec4(r * a, g * a, b * a, a);
            }
        }
        sum / ((hi - lo).element_product().max(1) as f32)
    };
    // The outermost pixels, and of a side the half in its middle.
    let deep = (size / 12).max(IVec2::ONE);
    let part = |at: i32, size: i32, deep: i32, half: i32| match at {
        -1 => (0, deep),
        1 => (size - deep, size),
        _ => {
            let long = (size / 4).max(1);
            let from = (size / 2 - long + half * long).max(0);
            (from, (from + long).min(size))
        }
    };
    let around = TerrainMarks::PLACES.map(|by| {
        [0, 1].map(|half| {
            let (x, y) = (part(by.x, size.x, deep.x, half), part(by.y, size.y, deep.y, half));
            mean(ivec2(x.0, y.0), ivec2(x.1, y.1))
        })
    });
    let middle = mean(size / 3, (size - size / 3).max(size / 3 + 1));
    let any = around.iter().flatten().any(|color| color.w > 0.02) || middle.w > 0.02;
    any.then_some(Look { id, around, middle })
}

/// The value between two heaps of numbers, and how far these are apart.
fn split(values: &mut [f32]) -> Option<(f32, f32)> {
    values.sort_by(f32::total_cmp);
    let sum: f32 = values.iter().sum();
    let count = values.len() as f32;
    let mut best: Option<(f32, f32, f32)> = None;
    let mut low = 0.0;
    for i in 1..values.len() {
        low += values[i - 1];
        let (a, b) = (low / i as f32, (sum - low) / (count - i as f32));
        let apart = i as f32 * (count - i as f32) * (b - a) * (b - a);
        if values[i] > values[i - 1] && best.is_none_or(|best| apart > best.0) {
            best = Some((apart, (a + b) / 2.0, b - a));
        }
    }
    best.map(|(_, at, apart)| (at, apart))
}

/// Finds out how `ids` join up; nothing if they don't seem to.
pub fn guess(picture: &RgbaImage, set: &Set, ids: &[u32]) -> Option<Seen> {
    let looks: Vec<Look> = ids.iter().filter_map(|&id| look(picture, set, id)).take(256).collect();
    if looks.len() < 5 {
        return None;
    }
    let mut best: Option<(f32, Seen)> = None;
    for full in &looks {
        let far = |look: &Look, i: usize| [0, 1].map(|half| look.around[i][half].distance(full.around[i][half]));
        let all = |from: usize| {
            let places = move |look| (from..8).step_by(2).flat_map(move |i| far(look, i));
            looks.iter().flat_map(places).collect::<Vec<f32>>()
        };
        let (mut sides, mut corners) = (all(0), all(1));
        // Where all look the same nothing ends.
        let limit = |found: Option<(f32, f32)>| found.filter(|(_, apart)| *apart > 0.06);
        let (side, corner) = (limit(split(&mut sides)), limit(split(&mut corners)));
        let halves = |look: &Look, i: usize| {
            let limit = if i % 2 == 0 { side } else { corner };
            far(look, i).map(|far| limit.is_none_or(|(at, _)| far < at))
        };
        let goes_on = |look: &Look, i: usize| halves(look, i) == [true; 2];
        // Where grounds blend, a border runs through the middle of sides.
        let torn = looks
            .iter()
            .flat_map(|look| (0..8).step_by(2).map(move |i| halves(look, i)))
            .filter(|[a, b]| a != b)
            .count();
        let seen: Vec<(&Look, [bool; 8])> = looks
            .iter()
            .map(|look| (look, std::array::from_fn(|i| goes_on(look, i))))
            .collect();
        let patterns = |of: &dyn Fn(&[bool; 8]) -> [bool; 8]| {
            let all: HashSet<[bool; 8]> = seen.iter().map(|(_, on)| of(on)).collect();
            all.len()
        };
        let sides_of = |on: &[bool; 8]| std::array::from_fn(|i| i % 2 == 0 && on[i]);
        let corners_of = |on: &[bool; 8]| std::array::from_fn(|i| i % 2 == 1 && on[i]);
        let blob = |on: &[bool; 8]| std::array::from_fn(|i| on[i] && (i % 2 == 0 || on[i - 1] && on[(i + 1) % 8]));
        let (by_side, by_corner, by_both) = (patterns(&sides_of), patterns(&corners_of), patterns(&blob));
        let blends = corner.is_some() && torn > looks.len();
        let (kind, count, apart) = if blends {
            (TerrainKind::Corners, by_corner, corner)
        } else if by_both > by_side && corner.is_some() {
            (TerrainKind::Both, by_both, side)
        } else {
            (TerrainKind::Edges, by_side, side)
        };
        let Some((_, apart)) = apart else { continue };
        // The full tile looks the same up to its border, in each corner too.
        let places = (0..8).step_by(if kind == TerrainKind::Edges { 2 } else { 1 });
        let far = places.map(|i| full.around[i][0].distance(full.middle));
        let own = far.fold(0.0, f32::max);
        let score = count as f32 / seen.len() as f32 * (0.5 + apart.min(1.0)) / (1.0 + 6.0 * own);
        let enough = count >= 5 && count * 10 >= seen.len() * 5;
        if !enough || best.as_ref().is_some_and(|best| best.0 >= score) {
            continue;
        }
        // What corners blend into is a ground too, if there is a picture of
        // it.
        let other = |on: &[bool; 8]| (1..8).step_by(2).all(|i| !on[i]);
        let two = kind == TerrainKind::Corners
            && seen
                .iter()
                .any(|(look, on)| other(on) && look.around.iter().flatten().all(|c| c.w > 0.5));
        let marks = seen.iter().map(|(look, on)| {
            let on: [bool; 8] = match kind {
                TerrainKind::Corners => corners_of(on),
                TerrainKind::Edges => sides_of(on),
                TerrainKind::Both => blob(on),
            };
            let around = std::array::from_fn(|i| match (on[i], two && i % 2 == 1) {
                (true, _) => 1,
                (false, true) => 2,
                _ => 0,
            });
            let middle = if kind == TerrainKind::Corners {
                kind.middle(&around)
            } else {
                1
            };
            (look.id, TerrainMarks { middle, around })
        });
        let seen = Seen {
            kind,
            marks: marks.filter(|(_, marks)| *marks != TerrainMarks::default()).collect(),
            terrains: 1 + usize::from(two),
        };
        best = Some((score, seen));
    }
    best.map(|(_, seen)| seen)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use image::Rgba;
    use serde_json::json;

    use super::*;

    /// A sheet of eight tiles in a row, each drawn by `paint` from its marks
    /// and a place in it from -1 to 1.
    fn sheet(all: &[[u8; 8]], paint: impl Fn(&[u8; 8], f32, f32) -> [u8; 4]) -> (RgbaImage, Set) {
        let rows = all.len().div_ceil(8) as u32;
        let mut picture = RgbaImage::new(128, rows * 16);
        for (id, marks) in all.iter().enumerate() {
            let (x0, y0) = (id as u32 % 8 * 16, id as u32 / 8 * 16);
            for y in 0..16 {
                for x in 0..16 {
                    let at = |v: u32| (v as f32 - 7.5) / 8.0;
                    let mut color = paint(marks, at(x), at(y));
                    // No picture is quite even.
                    let noise = (x * 7 + y * 13 + id as u32 * 5) % 11;
                    color[0] = color[0].saturating_add(noise as u8);
                    picture.put_pixel(x0 + x, y0 + y, Rgba(color));
                }
            }
        }
        let json = json!({ "imagewidth": 128, "imageheight": rows * 16, "tilewidth": 16, "tileheight": 16,
            "tilecount": all.len(), "columns": 8 });
        let map = Path::new("m.tmj");
        (picture, Set::new(0, 1, None, map, Arc::new(json), None))
    }

    fn mix(mut all: Vec<[u8; 8]>) -> Vec<[u8; 8]> {
        for i in 0..all.len() {
            let to = (i * 31 + 7) % all.len();
            all.swap(i, to);
        }
        all
    }

    /// Whether the border at a place is where something ends.
    fn ends(marks: &[u8; 8], x: f32, y: f32, wide: f32) -> bool {
        let far = 1.0 - wide;
        let side = [y < -far, x > far, y > far, x < -far];
        let corner = [
            x > far && y < -far,
            x > far && y > far,
            x < -far && y > far,
            x < -far && y < -far,
        ];
        (0..4).any(|i| side[i] && marks[i * 2] == 0 || corner[i] && marks[i * 2 + 1] == 0)
    }

    fn check(all: &[[u8; 8]], seen: &Seen, kind: TerrainKind) {
        assert_eq!(seen.kind, kind);
        for (id, marks) in all.iter().enumerate() {
            assert_eq!(seen.marks[&(id as u32)].around, *marks, "tile {id}");
        }
    }

    #[test]
    fn the_borders_of_47_tiles_in_any_order_are_seen() {
        let both = |mask: u8| std::array::from_fn(|i| mask >> i & 1);
        let all = mix(ponko::tilemap::AutoTile::BLOB_MASKS
            .iter()
            .map(|mask| both(*mask))
            .collect());
        let ids: Vec<u32> = (0..47).collect();
        // Over nothing, with a dark line, and over another ground.
        for end in [[0, 0, 0, 0], [30, 20, 20, 255], [180, 160, 90, 255]] {
            let (picture, set) = sheet(&all, |marks, x, y| {
                if ends(marks, x, y, 0.2) {
                    end
                } else {
                    [70, 150, 60, 255]
                }
            });
            let seen = guess(&picture, &set, &ids).unwrap();
            check(&all, &seen, TerrainKind::Both);
            assert!(seen.marks.values().all(|marks| marks.middle == 1));
        }
    }

    #[test]
    fn roads_are_seen_by_their_sides() {
        let sides = |mask: u8| std::array::from_fn(|i| if i % 2 == 0 { mask >> (i / 2) & 1 } else { 0 });
        let all = mix((0..16).map(sides).collect());
        let (picture, set) = sheet(&all, |marks, x, y| {
            let road = |side: usize, along: f32, across: f32| marks[side] == 1 && along > -0.4 && across.abs() < 0.4;
            let on = road(0, -y, x) || road(2, x, y) || road(4, y, x) || road(6, -x, y);
            let middle = x.abs() < 0.4 && y.abs() < 0.4;
            if on || middle {
                [150, 140, 130, 255]
            } else {
                [60, 130, 60, 255]
            }
        });
        let ids: Vec<u32> = (0..16).collect();
        check(&all, &guess(&picture, &set, &ids).unwrap(), TerrainKind::Edges);
    }

    #[test]
    fn grounds_that_blend_are_seen_by_their_corners() {
        let corners = |mask: u8| std::array::from_fn(|i| if i % 2 == 1 { 1 + (mask >> (i / 2) & 1) } else { 0 });
        let all = mix((0..16).map(corners).collect());
        let (picture, set) = sheet(&all, |marks, x, y| {
            let part = |x: f32, y: f32| (1.0 + x) * (1.0 + y) / 4.0;
            let near = [part(x, -y), part(x, y), part(-x, y), part(-x, -y)];
            let first: f32 = (0..4).filter(|i| marks[i * 2 + 1] == 1).map(|i| near[i]).sum();
            if first > 0.5 {
                [220, 200, 130, 255]
            } else {
                [50, 110, 200, 255]
            }
        });
        let ids: Vec<u32> = (0..16).collect();
        let seen = guess(&picture, &set, &ids).unwrap();
        assert_eq!((seen.kind, seen.terrains), (TerrainKind::Corners, 2));
        // Which of the two is the first is all the same.
        let swap = seen.marks[&0].around != all[0];
        for (id, marks) in all.iter().enumerate() {
            let marks = marks.map(|mark| if swap && mark > 0 { 3 - mark } else { mark });
            assert_eq!(seen.marks[&(id as u32)].around, marks, "tile {id}");
        }
    }

    #[test]
    fn a_heap_of_other_tiles_is_no_ground() {
        let all = vec![[0; 8]; 24];
        let (picture, set) = sheet(&all, |_, x, y| {
            [(x * 100.0 + 120.0) as u8, (y * 9.0 + 40.0) as u8, 60, 255]
        });
        assert!(guess(&picture, &set, &(0..24).collect::<Vec<_>>()).is_none());
    }
}
