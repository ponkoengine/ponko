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
    /// The first terrain is 1; the others are what its corners blend into.
    pub marks: BTreeMap<u32, TerrainMarks>,
    /// What color each terrain has, in a word.
    pub names: Vec<&'static str>,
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

/// The word for a color.
fn word(color: Vec4) -> &'static str {
    let [r, g, b] = (color.truncate() / color.w.max(0.01)).to_array();
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let strong = (high - low) / high.max(0.01);
    if strong < 0.15 || high < 0.1 {
        return match high {
            high if high < 0.2 => "Black",
            high if high < 0.8 => "Grey",
            _ => "White",
        };
    }
    let turn = if high == r {
        ((g - b) / (high - low)).rem_euclid(6.0)
    } else if high == g {
        (b - r) / (high - low) + 2.0
    } else {
        (r - g) / (high - low) + 4.0
    };
    match turn * 60.0 {
        turn if (15.0..68.0).contains(&turn) && high > 0.7 && strong < 0.6 => "Sand",
        turn if (10.0..50.0).contains(&turn) && high < 0.75 => "Brown",
        turn if (15.0..45.0).contains(&turn) => "Orange",
        turn if (45.0..68.0).contains(&turn) => "Yellow",
        turn if (68.0..165.0).contains(&turn) => "Green",
        turn if (165.0..255.0).contains(&turn) => "Blue",
        turn if (255.0..335.0).contains(&turn) => "Purple",
        _ => "Red",
    }
}

/// The word for what is in the middle of the tiles of a picture.
pub fn color_word(picture: &RgbaImage, tile: IVec2) -> &'static str {
    let mut sum = Vec4::ZERO;
    for (x, y, pixel) in picture.enumerate_pixels() {
        let at = ivec2(x as i32, y as i32) % tile.max(IVec2::ONE);
        if (at - tile / 2).abs().cmple(tile / 6).all() {
            let [r, g, b, a] = pixel.0.map(f32::from);
            sum += vec4(r * a, g * a, b * a, a * 255.0);
        }
    }
    word(sum / sum.w.max(1.0))
}

/// The grounds that have a tile of their own, one that looks the same all
/// over, and what each corner belongs to. Nothing if there are less than two.
fn grounds(looks: &[Look]) -> Option<Seen> {
    let even = |look: &&Look| {
        look.middle.w > 0.5
            && look
                .around
                .iter()
                .flatten()
                .all(|color| color.distance(look.middle) < 0.12)
    };
    let mut colors: Vec<Vec4> = Vec::new();
    for look in looks.iter().filter(even) {
        if colors.iter().all(|color| color.distance(look.middle) > 0.16) {
            colors.push(look.middle);
        }
    }
    if !(2..=8).contains(&colors.len()) {
        return None;
    }
    let nearest = |to: Vec4| {
        let far = colors.iter().map(|color| color.distance(to));
        let near = far.enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((near.0 as u8 + 1, near.1))
    };
    let mut off = 0;
    let marks: BTreeMap<u32, TerrainMarks> = looks
        .iter()
        .map(|look| {
            let around = std::array::from_fn(|i| {
                if i % 2 == 0 {
                    return 0;
                }
                let (mark, far) = nearest(look.around[i][0]).unwrap_or((0, 0.0));
                off += usize::from(far > 0.16);
                mark
            });
            let middle = TerrainKind::Corners.middle(&around);
            (look.id, TerrainMarks { middle, around })
        })
        .collect();
    let mut names: Vec<&str> = Vec::new();
    for color in &colors {
        names.push(word(*color));
    }
    // Corners of something else: this is no sheet of such grounds alone.
    (off * 8 <= looks.len() * 4).then_some(Seen {
        kind: TerrainKind::Corners,
        marks,
        names,
    })
}

/// Finds out how `ids` join up; empty if they don't seem to. More than one if
/// there are the border tiles of several grounds that don't go over into one
/// another, like earth and below it water.
pub fn guess(picture: &RgbaImage, set: &Set, ids: &[u32]) -> Vec<Seen> {
    let looks: Vec<Look> = ids.iter().filter_map(|&id| look(picture, set, id)).take(256).collect();
    let all = join(&looks);
    if all.as_ref().is_some_and(|seen| seen.kind == TerrainKind::Corners) {
        return all.into_iter().collect();
    }
    let apart = by_color(looks).into_iter().map(|looks| join(&looks));
    match apart.collect::<Option<Vec<Seen>>>() {
        Some(apart) if are_alike(&apart) => apart,
        _ => all.into_iter().collect(),
    }
}

/// Tiles whose middles have the same color, those of which there are many.
fn by_color(looks: Vec<Look>) -> Vec<Vec<Look>> {
    let mut heaps: Vec<(Vec4, Vec<Look>)> = Vec::new();
    for look in looks {
        let near = heaps
            .iter_mut()
            .map(|heap| (heap.0.distance(look.middle), heap))
            .filter(|(far, _)| *far < 0.16)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match near {
            Some((_, (color, heap))) => {
                heap.push(look);
                *color += (heap[heap.len() - 1].middle - *color) / heap.len() as f32;
            }
            None => heaps.push((look.middle, vec![look])),
        }
    }
    heaps
        .into_iter()
        .map(|heap| heap.1)
        .filter(|heap| heap.len() >= 12)
        .collect()
}

/// Whether each of these has the borders the others have: then they are
/// grounds of their own, not parts of one.
fn are_alike(all: &[Seen]) -> bool {
    let borders = |seen: &Seen| seen.marks.values().map(|marks| marks.around).collect::<HashSet<_>>();
    let sets: Vec<_> = all.iter().map(borders).collect();
    let alike = |a: &HashSet<[u8; 8]>, b: &HashSet<[u8; 8]>| a.intersection(b).count() * 3 >= a.len().max(b.len()) * 2;
    all.len() > 1
        && all
            .iter()
            .all(|seen| seen.kind == all[0].kind && seen.kind != TerrainKind::Corners)
        && sets.iter().skip(1).all(|set| alike(set, &sets[0]))
}

impl Seen {
    /// Whether nearly every border is there more than once: tiles to choose
    /// from, or those of a second ground that looks much the same.
    pub fn is_double(&self) -> bool {
        let borders: HashSet<_> = self.marks.values().map(|marks| marks.around).collect();
        borders.len() >= 12 && self.marks.len() * 4 >= borders.len() * 7
    }
}

/// Finds out how these join up as one ground, or as such that blend.
fn join(looks: &[Look]) -> Option<Seen> {
    if looks.len() < 5 {
        return None;
    }
    let mut best: Option<(f32, Seen)> = None;
    for full in looks {
        let far = |look: &Look, i: usize| [0, 1].map(|half| look.around[i][half].distance(full.around[i][half]));
        let all = |from: usize| {
            let places = move |look| (from..8).step_by(2).flat_map(move |i| far(look, i));
            looks.iter().flat_map(places).collect::<Vec<f32>>()
        };
        let (mut sides, mut corners) = (all(0), all(1));
        // Where all look the same nothing ends.
        let limit = |found: Option<(f32, f32)>| found.filter(|(_, apart)| *apart > 0.06);
        let (side, corner) = (limit(split(&mut sides)), limit(split(&mut corners)));
        let halves = |look: &Look, i: usize| far(look, i).map(|far| side.is_none_or(|(at, _)| far < at));
        // Where grounds blend, a border runs through the middle of sides.
        let torn = looks
            .iter()
            .flat_map(|look| (0..8).step_by(2).map(move |i| halves(look, i)))
            .filter(|[a, b]| a != b)
            .count();
        let blends = corner.is_some() && torn > looks.len();
        // Otherwise only a corner between two sides that go on says something:
        // the outer ones are often cut away, and further off than all inner.
        let mut inner = Vec::new();
        for look in looks {
            let on: [bool; 4] = std::array::from_fn(|i| halves(look, i * 2) == [true; 2]);
            let between = (0..4).filter(|&i| on[i] && on[(i + 1) % 4]);
            inner.extend(between.map(|i| far(look, i * 2 + 1)[0]));
        }
        let corner = if blends { corner } else { limit(split(&mut inner)) };
        let goes_on = |look: &Look, i: usize| match i % 2 {
            0 => halves(look, i) == [true; 2],
            _ => corner.is_none_or(|(at, _)| far(look, i)[0] < at),
        };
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
            names: if two {
                vec![word(full.middle), "Other"]
            } else {
                vec![word(full.middle)]
            },
        };
        best = Some((score, seen));
    }
    let (_, seen) = best?;
    if seen.kind == TerrainKind::Corners
        && let Some(all) = grounds(looks)
    {
        return Some(all);
    }
    Some(seen)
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

    fn alone(mut seen: Vec<Seen>) -> Seen {
        assert_eq!(seen.len(), 1);
        seen.remove(0)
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
            let seen = alone(guess(&picture, &set, &ids));
            check(&all, &seen, TerrainKind::Both);
            assert!(seen.marks.values().all(|marks| marks.middle == 1));
        }
    }

    #[test]
    fn small_inner_corners_are_seen_beside_outer_ones_that_are_cut_away() {
        let both = |mask: u8| std::array::from_fn(|i| mask >> i & 1);
        let all = mix(ponko::tilemap::AutoTile::BLOB_MASKS
            .iter()
            .map(|mask| both(*mask))
            .collect());
        let (picture, set) = sheet(&all, |marks: &[u8; 8], x, y| {
            let corner = [
                x > 0.8 && y < -0.8,
                x > 0.8 && y > 0.8,
                x < -0.8 && y > 0.8,
                x < -0.8 && y < -0.8,
            ];
            let cut = (0..4).any(|i| corner[i] && marks[i * 2] == 0 && marks[(i * 2 + 2) % 8] == 0);
            if cut {
                [0, 0, 0, 0]
            } else if ends(marks, x, y, 0.1) {
                [44, 30, 30, 255]
            } else {
                [140, 96, 64, 255]
            }
        });
        let ids: Vec<u32> = (0..47).collect();
        check(&all, &alone(guess(&picture, &set, &ids)), TerrainKind::Both);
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
        check(&all, &alone(guess(&picture, &set, &ids)), TerrainKind::Edges);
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
        let seen = alone(guess(&picture, &set, &ids));
        assert_eq!((seen.kind, seen.names.len()), (TerrainKind::Corners, 2));
        // Which of the two is the first is all the same.
        let swap = seen.marks[&0].around != all[0];
        for (id, marks) in all.iter().enumerate() {
            let marks = marks.map(|mark| if swap && mark > 0 { 3 - mark } else { mark });
            assert_eq!(seen.marks[&(id as u32)].around, marks, "tile {id}");
        }
    }

    #[test]
    fn three_grounds_in_one_sheet_are_told_apart() {
        let pair = |a: u8, b: u8| {
            (0..16).map(move |mask: u8| -> [u8; 8] {
                std::array::from_fn(|i| match i % 2 {
                    0 => 0,
                    _ if mask >> (i / 2) & 1 == 0 => a,
                    _ => b,
                })
            })
        };
        let all = mix(pair(1, 2).chain(pair(2, 3).skip(1)).collect());
        let (picture, set) = sheet(&all, |marks, x, y| {
            let part = |x: f32, y: f32| (1.0 + x) * (1.0 + y) / 4.0;
            let near = [part(x, -y), part(x, y), part(-x, y), part(-x, -y)];
            let much = |of: u8| -> f32 { (0..4).filter(|i| marks[i * 2 + 1] == of).map(|i| near[i]).sum() };
            let most = (1..=3).max_by(|a, b| much(*a).total_cmp(&much(*b)));
            [[70, 150, 60, 255], [220, 200, 130, 255], [50, 110, 200, 255]][usize::from(most.unwrap_or(1)) - 1]
        });
        let ids: Vec<u32> = (0..all.len() as u32).collect();
        let seen = alone(guess(&picture, &set, &ids));
        let mut names = seen.names.clone();
        names.sort_unstable();
        assert_eq!(names, ["Blue", "Green", "Sand"]);
        let own = |name| 1 + seen.names.iter().position(|n| *n == name).unwrap() as u8;
        let own = [0, own("Green"), own("Sand"), own("Blue")];
        for (id, marks) in all.iter().enumerate() {
            let marks = marks.map(|mark| own[usize::from(mark)]);
            assert_eq!(seen.marks[&(id as u32)].around, marks, "tile {id}");
        }
    }

    #[test]
    fn two_sets_of_border_tiles_are_two_grounds() {
        let both = |mask: u8| std::array::from_fn(|i| mask >> i & 1);
        let one: Vec<[u8; 8]> = ponko::tilemap::AutoTile::BLOB_MASKS
            .iter()
            .map(|mask| both(*mask))
            .collect();
        let all: Vec<[u8; 8]> = mix(one.clone()).into_iter().chain(mix(one)).collect();
        // The second half is water, or more of the same earth.
        for second in [[50, 110, 200, 255], [150, 100, 60, 255]] {
            let (mut picture, set) = sheet(&all, |marks, x, y| {
                if ends(marks, x, y, 0.2) {
                    [0, 0, 0, 0]
                } else {
                    [150, 100, 60, 255]
                }
            });
            for id in 47..94_u32 {
                for (x, y) in (0..16).flat_map(|y| (0..16).map(move |x| (x, y))) {
                    let pixel = picture.get_pixel_mut(id % 8 * 16 + x, id / 8 * 16 + y);
                    if pixel.0[3] > 0 {
                        *pixel = Rgba(second);
                    }
                }
            }
            let seen = guess(&picture, &set, &(0..94).collect::<Vec<_>>());
            if second[2] == 200 {
                assert_eq!(seen.len(), 2);
                assert_eq!([seen[0].names[0], seen[1].names[0]], ["Brown", "Blue"]);
                assert!(seen.iter().all(|seen| seen.marks.len() == 47 && !seen.is_double()));
                for (id, marks) in all.iter().enumerate() {
                    let of = &seen[usize::from(id >= 47)];
                    assert_eq!(of.marks[&(id as u32)].around, *marks, "tile {id}");
                }
            } else {
                assert_eq!(seen.len(), 1);
                assert!(seen[0].is_double());
            }
        }
    }

    #[test]
    fn a_heap_of_other_tiles_is_no_ground() {
        let all = vec![[0; 8]; 24];
        let (picture, set) = sheet(&all, |_, x, y| {
            [(x * 100.0 + 120.0) as u8, (y * 9.0 + 40.0) as u8, 60, 255]
        });
        assert!(guess(&picture, &set, &(0..24).collect::<Vec<_>>()).is_empty());
    }
}
