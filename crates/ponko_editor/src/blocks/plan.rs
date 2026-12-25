//! What a click or a drag builds: cells and what goes into them, without a
//! view.

use std::collections::{BTreeMap, HashSet};

use ponko::blocks::{Block, BlockMap};
use ponko::prelude::*;

/// A cell, or the floor of one, and what it gets.
#[derive(Debug, Clone, PartialEq)]
pub struct Put {
    pub floor: bool,
    pub cell: IVec3,
    pub block: Option<Block>,
}

/// The most cells one drag or fill changes.
pub const MOST: usize = 40_000;

/// Whether blocks called `name` are what one stands on, under a cell.
pub fn is_floor(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("floor") || name.starts_with("ceiling")
}

/// Whether it stands at one side of its cell, and another such can take its
/// place: a door that of a wall.
pub fn is_wall(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    !name.contains("corner") && ["wall", "door", "window"].iter().any(|part| name.contains(part))
}

/// Whether its upper side has the material for slopes.
pub fn is_slope(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("ramp") || name == "stairs"
}

/// What `map` has there.
pub fn there(map: &BlockMap, floor: bool, cell: IVec3) -> Option<Block> {
    if floor { map.floor(cell) } else { map.get(cell) }
}

/// Makes the changes; whether there was one.
pub fn build(map: &mut BlockMap, puts: &[Put]) -> bool {
    let mut any = false;
    for put in puts {
        if there(map, put.floor, put.cell) == put.block {
            continue;
        }
        any |= if put.floor {
            map.set_floor(put.cell, put.block.clone())
        } else {
            map.set(put.cell, put.block.clone())
        };
    }
    any
}

/// The way to the next cell at a side, in the order of the turns: a block
/// that stands at the first one stands at the next after a quarter turn.
const WAYS: [IVec3; 4] = [IVec3::NEG_Z, IVec3::NEG_X, IVec3::Z, IVec3::X];

/// The sides of its cell that `block` closes, a bit for each of the
/// [`WAYS`].
fn sides(block: Option<&Block>) -> u8 {
    let Some(block) = block else { return 0 };
    let turned = |sides: u8| (sides << block.turns() | sides >> (4 - block.turns())) & 15;
    if is_wall(block.name()) {
        turned(1)
    } else if block.name().to_ascii_lowercase().contains("corner") {
        turned(3)
    } else if block.name().eq_ignore_ascii_case("cube") {
        15
    } else {
        0
    }
}

/// A wall or a corner at `sides`; `None` if no block is like that.
fn wall_at(sides: u8) -> Option<Block> {
    (0..4).find_map(|turn| {
        let wall = Block::new("wall").turned(turn);
        let corner = Block::new("corner").turned(turn);
        [wall, corner].into_iter().find(|b| self::sides(Some(b)) == sides)
    })
}

/// The side of `cell` of `map` that is closed there and nearest to `point`,
/// as a turn: which of the two walls of a corner a ray met.
pub fn side_at(map: &BlockMap, cell: IVec3, point: Vec3) -> Option<i32> {
    let closed = sides(map.get(cell).as_ref());
    let by = point / map.cell_size() - (cell.as_vec3() + 0.5);
    let near = |side: &usize| by.dot(WAYS[*side].as_vec3());
    let sides = (0..4).filter(|side| closed & (1 << side) != 0);
    sides.max_by(|a, b| near(a).total_cmp(&near(b))).map(|side| side as i32)
}

/// What a click with `block` puts into `cell`: a second wall makes a corner
/// of the first, and walls that something else takes the place of stand on
/// at the same edge, in the cells beyond it. Nothing if a wall would be lost
/// to a door or another wall.
pub fn one(map: &BlockMap, cell: IVec3, block: &Block) -> Vec<Put> {
    let put = |cell: IVec3, block: Block| Put {
        floor: is_floor(block.name()),
        cell,
        block: Some(block),
    };
    // A wall, a door or a window that stands beyond the edge instead.
    let beyond = |name: &str, side: usize| put(cell + WAYS[side], Block::new(name).turned((side as i32 + 2) % 4));
    let free = |side: usize| map.get(cell + WAYS[side]).is_none();
    let closed = |side: usize| free(side) || sides(map.get(cell + WAYS[side]).as_ref()) & across(side) != 0;
    let whole = vec![put(cell, block.clone())];
    let old = map.get(cell).filter(|old| (1..15).contains(&sides(Some(old))));
    let Some(old) = old.filter(|_| !is_floor(block.name())) else {
        return whole;
    };
    let (has, gets) = (sides(Some(&old)), sides(Some(block)));
    let lost: Vec<usize> = (0..4).filter(|side| has & !gets & (1 << side) != 0).collect();
    if gets == 15 || lost.is_empty() {
        return whole;
    }
    if block.name() == "wall" && !is_wall(old.name()) && has & gets == gets {
        return vec![put(cell, old)]; // the corner has that wall
    }
    if block.name() == "wall"
        && old.name() == "wall"
        && let Some(both) = wall_at(has | gets)
    {
        return vec![put(cell, both)];
    }
    let name = if is_wall(old.name()) { old.name() } else { "wall" };
    if gets != 0 && !lost.iter().all(|side| closed(*side)) {
        // What is there stays, and this one stands beyond it.
        let side = (0..4).find(|side| gets == 1 << side && free(*side));
        let Some(side) = side else { return Vec::new() };
        let mut puts = vec![beyond(block.name(), side)];
        if has & gets != 0 {
            puts.extend(wall_at(has & !gets).map(|rest| put(cell, rest)));
        }
        return puts;
    }
    let lost = lost.into_iter().filter(|side| free(*side));
    lost.map(|side| beyond(name, side)).chain(whole).collect()
}

/// The cells from `a` to `b`; none if they are too many.
fn cells(a: IVec3, b: IVec3) -> Vec<IVec3> {
    let (lo, hi) = (a.min(b), a.max(b));
    let size = (hi - lo + 1).as_i64vec3();
    if size.element_product() > MOST as i64 {
        return Vec::new();
    }
    let rows = (lo.y..=hi.y).flat_map(move |y| (lo.z..=hi.z).map(move |z| (y, z)));
    rows.flat_map(|(y, z)| (lo.x..=hi.x).map(move |x| ivec3(x, y, z)))
        .collect()
}

/// `block` in every cell from `a` to `b`, or nothing.
pub fn rectangle(map: &BlockMap, floor: bool, a: IVec3, b: IVec3, block: Option<&Block>) -> Vec<Put> {
    let mut all = Vec::new();
    for cell in cells(a, b) {
        match block {
            Some(block) => all.extend(one(map, cell, block)),
            None => all.push(Put {
                floor,
                cell,
                block: None,
            }),
        }
    }
    all
}

/// A floor from `a` to `b` with walls around it. Doors and windows that are
/// there stay, and so does the wall of the room beside it: they share it.
pub fn room(map: &BlockMap, a: IVec3, b: IVec3) -> Vec<Put> {
    let (lo, hi) = (a.min(b), a.max(b));
    let mut puts = Vec::new();
    let mut walls: BTreeMap<[i32; 3], u8> = BTreeMap::new();
    for cell in cells(a, b) {
        let ground = map.get(cell - IVec3::Y).is_some_and(|b| b.name() == "cube");
        if !ground && map.floor(cell).is_none() {
            puts.push(Put {
                floor: true,
                cell,
                block: Some(Block::new("floor")),
            });
        }
        let ends = [cell.z == lo.z, cell.x == lo.x, cell.z == hi.z, cell.x == hi.x];
        let mut need = 0u8;
        for (side, way) in WAYS.iter().enumerate().filter(|(side, _)| ends[*side]) {
            let beyond = sides(map.get(cell + way).as_ref());
            if beyond & across(side) == 0 {
                need |= 1 << side;
            }
        }
        let old = map.get(cell);
        let has = sides(old.as_ref()) & need;
        if need == 0 || has == need {
            continue;
        }
        let keeps = old.as_ref().is_some_and(|b| b.name() != "wall" && is_wall(b.name())) && has != 0;
        let mut here = if keeps { has } else { 0 };
        for (side, way) in WAYS.iter().enumerate() {
            let one = need & (1 << side);
            if one == 0 || here & one != 0 {
                continue;
            }
            if !keeps && wall_at(here | one).is_some() {
                here |= one;
            } else if map.get(cell + *way).is_none() {
                // A cell has no block with walls at two sides that don't
                // meet: the cell beyond gets the other one.
                *walls.entry((cell + *way).to_array()).or_default() |= across(side);
            }
        }
        if !keeps {
            *walls.entry(cell.to_array()).or_default() |= here;
        }
    }
    puts.extend(walls.into_iter().filter_map(|(cell, sides)| {
        Some(Put {
            floor: false,
            cell: IVec3::from_array(cell),
            block: Some(wall_at(sides)?),
        })
    }));
    puts
}

/// The side of the next cell that touches this one's `side`.
fn across(side: usize) -> u8 {
    1 << ((side + 2) % 4)
}

/// The cells of a level that are as `cell` is and hang together, up to the
/// walls. `None` if nothing ends them.
pub fn alike(map: &BlockMap, floor: bool, cell: IVec3) -> Option<Vec<IVec3>> {
    let (lo, hi) = map.bounds()?;
    let what = there(map, floor, cell);
    let name = |block: &Option<Block>| block.as_ref().map(|b| b.name().to_string());
    let what = name(&what);
    let mut seen = HashSet::from([cell]);
    let mut found = vec![cell];
    let mut at = 0;
    while at < found.len() {
        let cell = found[at];
        at += 1;
        let outside = cell.x < lo.x || cell.x > hi.x || cell.z < lo.z || cell.z > hi.z;
        if outside || found.len() > MOST {
            return None;
        }
        // A full block isn't walls to itself.
        let closed = |cell: IVec3| match map.get(cell) {
            Some(block) if block.name() == "cube" && !floor => 0,
            block => sides(block.as_ref()),
        };
        let own = closed(cell);
        for (side, way) in WAYS.iter().enumerate() {
            let next = cell + way;
            if own & (1 << side) == 0
                && closed(next) & across(side) == 0
                && name(&there(map, floor, next)) == what
                && seen.insert(next)
            {
                found.push(next);
            }
        }
    }
    Some(found)
}

/// Which block, or which cell's floor, a ray met at `point`, where the side
/// it met faces along `normal`; all in the map's own space.
pub fn met(map: &BlockMap, point: Vec3, normal: Vec3) -> Option<(bool, IVec3)> {
    let size = map.cell_size();
    let inside = point - normal * 0.01 * size.min_element();
    let cell = map.cell_at(inside);
    let above = cell + IVec3::Y;
    let near = 0.1 * size.y;
    let on_top = normal.y > 0.5;
    let up = above.y as f32 * size.y - inside.y;
    let floor = |cell: IVec3| map.floor(cell).is_some().then_some((true, cell));
    let under = floor(above).filter(|_| on_top && up < near);
    let own = floor(cell).filter(|_| on_top && inside.y - (cell.y as f32) * size.y < near);
    let block = map.get(cell).map(|_| (false, cell));
    under.or(own).or(block).or_else(|| floor(above)).or_else(|| floor(cell))
}

/// How high the upper side is that a ray met at `point`, as a number of
/// cells, if one more block can stand on it.
pub fn stands_on(map: &BlockMap, point: Vec3, normal: Vec3) -> Option<i32> {
    let high = point.y / map.cell_size().y;
    let whole = normal.y > 0.7 && (high - high.round()).abs() < 0.02;
    let (floor, cell) = met(map, point, normal).filter(|_| whole)?;
    let broad = floor
        || map
            .get(cell)
            .is_some_and(|b| sides(Some(&b)) == 15 || sides(Some(&b)) == 0);
    let thin = map.get(cell).is_some_and(|b| b.name() == "pillar") && !floor;
    (broad && !thin).then_some(high.round() as i32)
}

/// `map` without what is over `level`.
pub fn up_to(mut map: BlockMap, level: i32) -> BlockMap {
    let above = |(cell, _): &(IVec3, Block)| cell.y > level;
    let blocks: Vec<_> = map.cells().filter(above).collect();
    let floors: Vec<_> = map.floors().filter(above).collect();
    for (cell, _) in blocks {
        map.set(cell, None);
    }
    for (cell, _) in floors {
        map.set_floor(cell, None);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(map: &BlockMap, x: i32, z: i32) -> String {
        map.get(ivec3(x, 0, z))
            .map_or_else(String::new, |b| format!("{} {}", b.name(), b.turns()))
    }

    fn with(mut map: BlockMap, puts: &[Put]) -> BlockMap {
        build(&mut map, puts);
        map
    }

    #[test]
    fn a_room_has_a_floor_and_walls_that_meet_in_corners() {
        let empty = BlockMap::default();
        let map = with(empty.clone(), &room(&empty, ivec3(3, 0, 2), ivec3(0, 0, 0)));
        assert_eq!(map.floors().count(), 12);
        let row = |z| [0, 1, 2, 3].map(|x| name(&map, x, z));
        assert_eq!(row(0), ["corner 0", "wall 0", "wall 0", "corner 3"]);
        assert_eq!(row(1), ["wall 1", "", "", "wall 3"]);
        assert_eq!(row(2), ["corner 1", "wall 2", "wall 2", "corner 2"]);
        assert!(
            !build(&mut map.clone(), &room(&map, IVec3::ZERO, ivec3(3, 0, 2))),
            "the same again"
        );
    }

    #[test]
    fn rooms_side_by_side_share_a_wall_and_its_door() {
        let map = BlockMap::default();
        let mut map = with(map.clone(), &room(&map, IVec3::ZERO, ivec3(3, 0, 3)));
        map.set(ivec3(3, 0, 1), Some(Block::new("door").turned(3)));
        let map = with(map.clone(), &room(&map, ivec3(4, 0, 0), ivec3(6, 0, 3)));
        assert_eq!(name(&map, 3, 1), "door 3");
        assert_eq!(name(&map, 4, 1), "", "nothing stands in the door");
        assert_eq!(name(&map, 4, 0), "wall 0");
        assert_eq!(name(&map, 6, 0), "corner 3");
    }

    #[test]
    fn a_corridor_one_cell_wide_has_both_walls() {
        let map = BlockMap::default();
        let map = with(map.clone(), &room(&map, IVec3::ZERO, ivec3(4, 0, 0)));
        for x in 1..4 {
            assert_eq!(name(&map, x, 0), "wall 0");
            assert_eq!(name(&map, x, 1), "wall 0", "the other one is beyond");
        }
        // Nobody gets out: what is filled ends there.
        let inside = alike(&map, true, ivec3(2, 0, 0)).unwrap();
        assert_eq!(inside.len(), 5);
    }

    #[test]
    fn a_second_wall_in_a_cell_makes_a_corner() {
        let mut map = BlockMap::default();
        for turn in [1, 0] {
            let put = one(&map, IVec3::ZERO, &Block::new("wall").turned(turn));
            build(&mut map, &put);
        }
        assert_eq!(name(&map, 0, 0), "corner 0");
    }

    #[test]
    fn a_door_in_a_corner_leaves_the_other_wall_standing() {
        let map = BlockMap::default();
        let map = with(map.clone(), &room(&map, IVec3::ZERO, ivec3(3, 0, 3)));
        let put = |map: &BlockMap, turn| {
            let puts = one(map, IVec3::ZERO, &Block::new("door").turned(turn));
            (with(map.clone(), &puts), puts.len())
        };
        assert_eq!(name(&map, 0, 0), "corner 0", "walls at the back and at the left");
        let (back, _) = put(&map, 0);
        assert_eq!(name(&back, 0, 0), "door 0");
        assert_eq!(name(&back, -1, 0), "wall 3", "the left one, from beyond");
        let (left, _) = put(&map, 1);
        assert_eq!(name(&left, 0, 0), "door 1");
        assert_eq!(name(&left, 0, -1), "wall 2");

        // Something stands at the left: the door goes beyond instead.
        let mut full = map.clone();
        full.set(ivec3(-1, 0, 0), Some(Block::new("pillar")));
        let (back, _) = put(&full, 0);
        assert_eq!(name(&back, 0, 0), "wall 1");
        assert_eq!(name(&back, 0, -1), "door 2");
        full.set(ivec3(0, 0, -1), Some(Block::new("pillar")));
        assert_eq!(put(&full, 0).1, 0, "no room for it");

        // The room beside it has that wall already.
        let mut beside = map.clone();
        beside.set(ivec3(-1, 0, 0), Some(Block::new("wall").turned(3)));
        assert_eq!(put(&beside, 0).1, 1);

        // A wall where there is one changes nothing.
        let same = one(&map, IVec3::ZERO, &Block::new("wall").turned(1));
        assert!(!build(&mut map.clone(), &same));
    }

    #[test]
    fn a_corner_knows_which_of_its_walls_is_meant() {
        let mut map = BlockMap::default();
        map.set(IVec3::ZERO, Some(Block::new("corner")));
        let size = map.cell_size();
        assert_eq!(side_at(&map, IVec3::ZERO, vec3(0.6, 0.5, 0.05) * size), Some(0));
        assert_eq!(side_at(&map, IVec3::ZERO, vec3(0.05, 0.5, 0.6) * size), Some(1));
        assert_eq!(side_at(&map, IVec3::ONE, Vec3::ZERO), None);
    }

    #[test]
    fn stairs_at_a_wall_leave_it_standing() {
        let map = BlockMap::default();
        let mut map = with(map.clone(), &room(&map, IVec3::ZERO, ivec3(3, 0, 3)));
        map.set(ivec3(1, 0, 0), Some(Block::new("door")));
        for (x, z, beyond) in [(1, 0, (1, -1, "door 2")), (3, 3, (4, 3, "wall 1"))] {
            let puts = one(&map, ivec3(x, 0, z), &Block::new("stairs"));
            build(&mut map, &puts);
            assert_eq!(name(&map, x, z), "stairs 0");
            assert_eq!(name(&map, beyond.0, beyond.1), beyond.2);
        }
        assert_eq!(name(&map, 3, 4), "wall 0", "a corner is two walls");
    }

    #[test]
    fn fill_ends_at_walls_and_not_at_nothing() {
        let map = BlockMap::default();
        let map = with(map.clone(), &room(&map, IVec3::ZERO, ivec3(5, 0, 5)));
        assert_eq!(alike(&map, false, ivec3(2, 0, 2)).unwrap().len(), 16);
        assert_eq!(alike(&map, true, ivec3(0, 0, 0)).unwrap().len(), 36);
        assert_eq!(alike(&map, false, ivec3(9, 0, 9)), None);
        assert_eq!(alike(&BlockMap::default(), false, IVec3::ZERO), None);
    }

    #[test]
    fn a_ray_knows_a_floor_from_the_cube_below_and_the_wall_on_it() {
        let mut map = BlockMap::default();
        map.set(ivec3(0, -1, 0), Some(Block::new("cube")));
        map.set(ivec3(0, 0, 0), Some(Block::new("wall")));
        let top = vec3(1.0, 0.0, 1.0);
        assert_eq!(met(&map, top, Vec3::Y), Some((false, ivec3(0, -1, 0))));
        map.set_floor(IVec3::ZERO, Some(Block::new("floor")));
        assert_eq!(met(&map, top, Vec3::Y), Some((true, IVec3::ZERO)));
        assert_eq!(met(&map, vec3(1.0, 1.0, 0.2), Vec3::Z), Some((false, IVec3::ZERO)));
        assert_eq!(stands_on(&map, top, Vec3::Y), Some(0));
        assert_eq!(
            stands_on(&map, vec3(1.0, 2.0, 0.1), Vec3::Y),
            None,
            "the edge of a wall"
        );
        assert_eq!(up_to(map, -1).len(), 1);
    }
}
