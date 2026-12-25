//! Sees into rooms from outside: which ceilings and near walls stand between
//! the eye and an inside. A place is inside if there is something over it,
//! something under it, and walls most of the way around.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ponko::blocks::BlockMap;
use ponko::d3;
use ponko::prelude::*;

use crate::document::Id;
use crate::shapes::Shape;

/// The cells of a block map; `true` for the floors.
pub type Cells = HashSet<(IVec3, bool)>;

/// What stands between the eye and the rooms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Before {
    pub things: HashSet<Id>,
    pub cells: HashMap<Id, Cells>,
}

/// A box as it stands in the level: of a model, or of some blocks in a row.
struct Block {
    /// From the level to where the box goes from -1 to 1.
    to: Mat4,
    middle: Vec3,
    /// From the middle to the middle of three sides.
    half: [Vec3; 3],
    /// What it is of, if it can be left out as one.
    of: Option<Id>,
    exact: Option<(d3::Transform, Arc<Shape>)>,
    /// It goes around nearly everything: a sky, or a sea.
    around_all: bool,
    min: Vec3,
    max: Vec3,
}

impl Block {
    fn new(at: &d3::Transform, min: Vec3, max: Vec3) -> Self {
        // A plane has a thickness too.
        let half = ((max - min) / 2.0).max(Vec3::splat(1e-3));
        let from = at.matrix() * Mat4::from_translation((min + max) / 2.0) * Mat4::from_scale(half);
        let half = [0, 1, 2].map(|i| from.col(i).truncate());
        let middle = from.col(3).truncate();
        let reach: Vec3 = half.iter().map(|h| h.abs()).sum();
        Self {
            to: from.inverse(),
            middle,
            half,
            min: middle - reach,
            max: middle + reach,
            of: None,
            exact: None,
            around_all: false,
        }
    }

    fn of(id: Id, at: &d3::Transform, shape: &Arc<Shape>) -> Self {
        let exact = shape.is_ground() || shape.corner_count() <= EXACT;
        Self {
            of: Some(id),
            exact: exact.then(|| (*at, shape.clone())),
            ..Self::new(at, shape.min, shape.max)
        }
    }

    /// A terrain is only its surface.
    fn is_filled(&self) -> bool {
        !self.around_all && !self.exact.as_ref().is_some_and(|(_, shape)| shape.is_ground())
    }

    fn holds(&self, point: Vec3) -> bool {
        point.cmpgt(self.min).all()
            && point.cmplt(self.max).all()
            && self.to.transform_point3(point).abs().max_element() < 1.0
    }

    /// Where a ray from outside comes in, and where it goes out.
    fn cross(&self, from: Vec3, dir: Vec3) -> Option<[f32; 2]> {
        let (from, dir) = (self.to.transform_point3(from), self.to.transform_vector3(dir));
        let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
        for axis in 0..3 {
            if dir[axis].abs() < 1e-9 {
                if from[axis].abs() >= 1.0 {
                    return None;
                }
                continue;
            }
            let (a, b) = ((-1.0 - from[axis]) / dir[axis], (1.0 - from[axis]) / dir[axis]);
            (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
        }
        (near <= far && far >= 0.0).then_some([near, far])
    }

    fn meets(&self, from: Vec3, dir: Vec3) -> bool {
        // Most are nowhere near.
        let beside = from.cmplt(self.min) & dir.cmple(Vec3::ZERO) | from.cmpgt(self.max) & dir.cmpge(Vec3::ZERO);
        if beside.any() {
            return false;
        }
        let Some([near, _]) = self.cross(from, dir) else {
            return false;
        };
        match &self.exact {
            // In the box of a house one is in its rooms, not in a wall.
            Some((at, shape)) if near <= 0.0 => shape.hit(at, from, dir).is_some(),
            _ => near > 0.0,
        }
    }
}

/// How many things one behind the other count as one wall.
const LAYERS: usize = 8;
/// Of eight ways to go, in how many there has to be a wall.
const WALLS: usize = 5;
/// The box of a model with more corners stands for it.
const EXACT: usize = 2000;

/// A side of a thing that rooms are behind.
struct Side {
    of: Id,
    middle: Vec3,
    out: Vec3,
}

/// The blocks of a map that rooms are behind.
struct Walls {
    of: Id,
    to: Mat4,
    /// The cell, whether it is its floor, and the [`ways`] to look along.
    cells: Vec<(IVec3, bool, u32)>,
}

/// Where the rooms of a level are, and what stands around them.
pub struct Rooms {
    solid: Solid,
    sides: Vec<Side>,
    walls: Vec<Walls>,
}

/// Every way to look along a cell, out of it: over its sides, edges and
/// corners.
fn ways() -> impl Iterator<Item = (u32, IVec3)> {
    let all = (0..27).map(|i| ivec3(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1));
    all.enumerate()
        .filter(|(_, way)| *way != IVec3::ZERO)
        .map(|(i, way)| (1 << i, way))
}

impl Rooms {
    pub fn new<'a>(
        things: impl Iterator<Item = (Id, &'a d3::Transform, &'a Arc<Shape>)>,
        maps: &[(Id, d3::Transform, BlockMap)],
    ) -> Self {
        let mut blocks: Vec<Block> = things.map(|(id, at, shape)| Block::of(id, at, shape)).collect();
        // One without a size is nowhere.
        blocks.retain(|block| block.to.is_finite());
        let own = blocks.len();
        for (_, at, map) in maps {
            blocks.extend(rows(at, map));
        }
        let solid = Solid::new(blocks);
        let sides = solid.all_sides(own);
        let walls = maps.iter().map(|(id, at, map)| solid.walls(*id, at, map)).collect();
        Self { solid, sides, walls }
    }

    /// Whether no block map was looked at.
    pub const fn is_without_blocks(&self) -> bool {
        self.walls.is_empty()
    }

    /// Whether `point` is in one of them.
    pub fn hold(&self, point: Vec3) -> bool {
        self.solid.is_inside(point, &mut Known::new())
    }

    /// What `eye` has to look through to see the rooms: nothing, once it is
    /// in one.
    pub fn before(&self, eye: Vec3) -> Before {
        let mut before = Before::default();
        if self.solid.is_inside(eye, &mut Known::new()) {
            return before;
        }
        let seen = self.sides.iter().filter(|side| (eye - side.middle).dot(side.out) > 0.0);
        before.things = seen.map(|side| side.of).collect();
        for walls in &self.walls {
            let eye = walls.to.transform_point3(eye);
            let sees = |cell: IVec3, way: IVec3| {
                let (low, high) = (cell.as_vec3(), (cell + 1).as_vec3());
                (0..3).all(|i| match way[i] {
                    0 => true,
                    1 => eye[i] > high[i],
                    _ => eye[i] < low[i],
                })
            };
            let seen = walls.cells.iter().filter(|(cell, floor, open)| {
                // A floor is seen as the upper side of the cell below.
                let cell = *cell - IVec3::Y * i32::from(*floor);
                ways().any(|(bit, way)| open & bit != 0 && sees(cell, way))
            });
            let cells: Cells = seen.map(|(cell, floor, _)| (*cell, *floor)).collect();
            if !cells.is_empty() {
                before.cells.insert(walls.of, cells);
            }
        }
        before
    }
}

/// The blocks of `map` as boxes, those side by side as one.
fn rows(at: &d3::Transform, map: &BlockMap) -> Vec<Block> {
    let size = map.cell_size();
    let mut cells: Vec<IVec3> = map.cells().map(|(cell, _)| cell).collect();
    cells.sort_unstable_by_key(|cell| (cell.y, cell.z, cell.x));
    let mut rows: Vec<[IVec3; 2]> = Vec::new();
    for cell in cells {
        match rows.last_mut() {
            Some([_, last]) if *last + IVec3::X == cell => *last = cell,
            _ => rows.push([cell, cell]),
        }
    }
    let blocks = rows
        .into_iter()
        .map(|[from, to]| Block::new(at, from.as_vec3() * size, (to + 1).as_vec3() * size));
    let floors = map.floors().map(|(cell, _)| {
        let low = cell.as_vec3() * size;
        Block::new(at, low - Vec3::Y * size.y * 0.02, low + size * vec3(1.0, 0.0, 1.0))
    });
    blocks.chain(floors).collect()
}

fn from_above(point: Vec3) -> Vec2 {
    vec2(point.x, point.z)
}

/// What is solid in a level, by where it is seen from above.
struct Solid {
    blocks: Vec<Block>,
    by_place: HashMap<IVec2, Vec<u32>>,
    /// Those that reach over a lot of places.
    wide: Vec<u32>,
    /// How wide a place is.
    place: f32,
    /// The places there are.
    reach: [IVec2; 2],
    /// So near, two things touch.
    close: f32,
}

/// The places that were looked at, and whether they are inside.
type Known = HashMap<IVec3, bool>;

impl Solid {
    fn new(mut blocks: Vec<Block>) -> Self {
        let mut sizes: Vec<f32> = blocks
            .iter()
            .map(|b| (b.half[0] + b.half[1] + b.half[2]).length())
            .collect();
        sizes.sort_by(f32::total_cmp);
        let usual = sizes.get(sizes.len() / 2).copied().unwrap_or(1.0).max(1e-3);
        // Some of them tell for all.
        let some = blocks.iter().step_by(blocks.len() / 64 + 1);
        let middles: Vec<Vec3> = some.map(|b| b.middle).collect();
        for block in &mut blocks {
            let within = middles.iter().filter(|m| block.holds(**m)).count();
            block.around_all = middles.len() > 3 && within * 10 >= middles.len() * 9;
        }
        let bounds: Vec<[Vec3; 2]> = blocks.iter().map(|b| [b.min, b.max]).collect();
        let min = blocks.iter().fold(Vec3::INFINITY, |all, b| all.min(b.min));
        let max = blocks.iter().fold(Vec3::NEG_INFINITY, |all, b| all.max(b.max));
        let place = (usual * 2.0).max(from_above(max - min).max_element() / 256.0);
        let at = |p: Vec3| (from_above(p) / place).floor().as_ivec2();
        let mut solid = Self {
            by_place: HashMap::new(),
            wide: Vec::new(),
            place,
            reach: [at(min), at(max)],
            close: usual * 0.02,
            blocks,
        };
        for (i, [min, max]) in (0..).zip(bounds) {
            let (from, to) = (at(min), at(max));
            if (to - from + 1).as_i64vec2().element_product() > 256 {
                solid.wide.push(i);
                continue;
            }
            for (x, y) in (from.x..=to.x).flat_map(|x| (from.y..=to.y).map(move |y| (x, y))) {
                solid.by_place.entry(ivec2(x, y)).or_default().push(i);
            }
        }
        solid
    }

    /// What may be at the place `at` seen from above.
    fn near(&self, at: IVec2) -> impl Iterator<Item = &Block> {
        let here = self.by_place.get(&at).into_iter().flatten();
        here.chain(&self.wide).map(|i| &self.blocks[*i as usize])
    }

    fn place_of(&self, point: Vec3) -> IVec2 {
        (from_above(point) / self.place).floor().as_ivec2()
    }

    /// Whether something stands in the way from `from` along `dir`, which
    /// goes up, down or level.
    fn meets(&self, from: Vec3, dir: Vec3) -> bool {
        let mut place = self.place_of(from);
        let hits = |place: IVec2| self.near(place).any(|b| !b.around_all && b.meets(from, dir));
        if dir.y != 0.0 {
            return hits(place);
        }
        // From place to place, over the nearer border each time.
        let (step, flat) = (from_above(dir).signum().as_ivec2(), from_above(dir));
        let border = (place + step.max(IVec2::ZERO)).as_vec2() * self.place;
        let mut next = (border - from_above(from)) / flat;
        next = Vec2::select(flat.abs().cmplt(Vec2::splat(1e-6)), Vec2::INFINITY, next);
        let [min, max] = self.reach;
        loop {
            if hits(place) {
                return true;
            }
            let axis = usize::from(next.y < next.x);
            place[axis] += step[axis];
            next[axis] += self.place / flat[axis].abs();
            if place[axis] < min[axis] && step[axis] < 0 || place[axis] > max[axis] && step[axis] > 0 {
                return false;
            }
        }
    }

    /// Whether `point` is in a room.
    fn is_inside(&self, point: Vec3, known: &mut Known) -> bool {
        // So fine that both sides of a thin wall are apart.
        let key = (point / self.close).floor().as_ivec3();
        if let Some(inside) = known.get(&key) {
            return *inside;
        }
        let inside = self.meets(point, Vec3::Y) && self.meets(point, Vec3::NEG_Y) && {
            // Not along the walls, which mostly stand square.
            let around = (0..8).map(|i| Vec2::from_angle((i as f32 + 0.25) * std::f32::consts::FRAC_PI_4));
            let walls = around.filter(|to| self.meets(point, vec3(to.x, 0.0, to.y)));
            walls.count() >= WALLS
        };
        known.insert(key, inside);
        inside
    }

    /// Whether `point` is in the box of something.
    fn is_filled(&self, point: Vec3) -> bool {
        let mut near = self.near(self.place_of(point));
        near.any(|b| b.is_filled() && b.holds(point))
    }

    /// The first place along `dir` from `point` that nothing is in.
    fn beyond(&self, mut point: Vec3, dir: Vec3) -> Option<Vec3> {
        for _ in 0..LAYERS {
            let mut holding = self
                .near(self.place_of(point))
                .filter(|b| b.is_filled() && b.holds(point));
            let Some([_, far]) = holding.find_map(|b| b.cross(point, dir)) else {
                return Some(point);
            };
            point += dir * (far + self.close);
        }
        None
    }

    /// The [`sides`](Self::sides) of the first `count` blocks.
    fn all_sides(&self, count: usize) -> Vec<Side> {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        // For a few it isn't worth it.
        let each = count.div_ceil(cores.min(8)).max(200);
        std::thread::scope(|scope| {
            let parts = (0..count).step_by(each).map(|from| {
                scope.spawn(move || {
                    let mut known = Known::new();
                    let part = from..(from + each).min(count);
                    part.flat_map(|i| self.sides(i, &mut known)).collect::<Vec<_>>()
                })
            });
            let parts: Vec<_> = parts.collect();
            let sides = parts.into_iter().map(|part| part.join().expect("it only calculates"));
            sides.flatten().collect()
        })
    }

    /// The sides of block `i` that have a room behind them, and none before.
    fn sides(&self, i: usize, known: &mut Known) -> Vec<Side> {
        let block = &self.blocks[i];
        let (Some(of), false) = (block.of.filter(|_| block.is_filled()), block.around_all) else {
            return Vec::new();
        };
        let (middle, half) = (block.middle, block.half);
        let beside = |out: Vec3| middle + out + out.normalize_or_zero() * self.close;
        let points: Vec<Vec3> = half.iter().flat_map(|h| [beside(*h), beside(-*h)]).collect();
        // The sides that look up and down.
        let upright = (0..3)
            .max_by(|a, b| {
                half[*a]
                    .normalize_or_zero()
                    .y
                    .abs()
                    .total_cmp(&half[*b].normalize_or_zero().y.abs())
            })
            .unwrap_or(1);
        let above = points[2 * upright + usize::from(half[upright].y < 0.0)];
        let around = (0..6).filter(|side| side / 2 != upright);
        let around = around.filter(|side| self.is_inside(points[*side], known)).count();
        // Over a wall is its ceiling, not the room.
        let is_low = !self.is_filled(above) && self.is_inside(above, known);
        let mut sides = Vec::new();
        for side in 0..6 {
            // What stands or hangs in a room isn't its wall or its ceiling.
            if if side / 2 == upright { around >= 3 } else { is_low } {
                continue;
            }
            let to = half[side / 2] * if side % 2 == 0 { 1.0 } else { -1.0 };
            let (across, along) = (half[(side / 2 + 1) % 3], half[(side / 2 + 2) % 3]);
            let Some(out) = to.try_normalize() else { continue };
            let part = |i: i32| i as f32 * 0.4 - 0.8;
            let spots = (0..25).map(|i| across * part(i % 5) + along * part(i / 5));
            let opens = spots.filter(|off| {
                let before = self.beyond(middle + *off + to + out * self.close, out);
                let behind = self.beyond(middle + *off - to - out * self.close, -out);
                behind.is_some_and(|p| self.is_inside(p, known)) && !before.is_some_and(|p| self.is_inside(p, known))
            });
            if opens.take(5).count() == 5 {
                sides.push(Side {
                    of,
                    middle: middle + to,
                    out,
                });
            }
        }
        sides
    }

    /// The blocks of `map` that have a room behind them, and none before.
    fn walls(&self, of: Id, at: &d3::Transform, map: &BlockMap) -> Walls {
        let size = map.cell_size();
        let from = at.matrix() * Mat4::from_scale(size);
        let mut known = Known::new();
        let mut open = |cell: IVec3, way: IVec3| {
            let mut free = (1..=LAYERS as i32).map(|by| cell + way * by);
            let free = free.find(|cell| map.get(*cell).is_none());
            free.is_some_and(|cell| self.is_inside(from.transform_point3(cell.as_vec3() + 0.5), &mut known))
        };
        let mut cells = Vec::new();
        for (cell, _) in map.cells() {
            let ways = ways().filter(|(_, way)| open(cell, -*way) && !open(cell, *way));
            let ways = ways.fold(0, |all, (bit, _)| all | bit);
            if ways != 0 {
                cells.push((cell, false, ways));
            }
        }
        for (cell, _) in map.floors() {
            // It lies between its cell and the one below.
            let below = cell - IVec3::Y;
            let ways = ways().filter(|(_, way)| way.y > 0 && open(cell, -*way) && !open(below, *way));
            let ways = ways.fold(0, |all, (bit, _)| all | bit);
            if ways != 0 {
                cells.push((cell, true, ways));
            }
        }
        Walls {
            of,
            to: from.inverse(),
            cells,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::Body;

    fn cube() -> Arc<Shape> {
        Arc::new(Shape::new(&ponko::render::MeshData::cube(1.0)).unwrap())
    }

    /// A box with that middle and size.
    fn put(id: Id, middle: Vec3, size: Vec3) -> (Id, Body) {
        let at = d3::Transform {
            scale: size,
            ..d3::Transform::at(middle)
        };
        (id, Body::new(at, cube()))
    }

    const FLOOR: Id = 1;
    const CEILING: Id = 2;
    /// Those at +x, -x, +z and -z.
    const WALLS: [Id; 4] = [3, 4, 5, 6];
    const TABLE: Id = 7;

    fn cellar() -> Vec<(Id, Body)> {
        vec![
            put(FLOOR, vec3(0.0, -0.1, 0.0), vec3(8.0, 0.2, 6.0)),
            put(CEILING, vec3(0.0, 3.1, 0.0), vec3(8.0, 0.2, 6.0)),
            put(WALLS[0], vec3(3.9, 1.5, 0.0), vec3(0.2, 3.0, 6.0)),
            put(WALLS[1], vec3(-3.9, 1.5, 0.0), vec3(0.2, 3.0, 6.0)),
            put(WALLS[2], vec3(0.0, 1.5, 2.9), vec3(7.6, 3.0, 0.2)),
            put(WALLS[3], vec3(0.0, 1.5, -2.9), vec3(7.6, 3.0, 0.2)),
            // At the near wall, as high as a cupboard.
            put(TABLE, vec3(3.3, 1.0, 0.0), vec3(1.0, 2.0, 1.0)),
        ]
    }

    fn seen(bodies: &[(Id, Body)], maps: &[(Id, d3::Transform, BlockMap)], eye: Vec3) -> Before {
        Rooms::new(bodies.iter().map(|(id, body)| (*id, &body.at, &body.shape)), maps).before(eye)
    }

    fn things(eye: Vec3) -> Vec<Id> {
        let mut things: Vec<Id> = seen(&cellar(), &[], eye).things.into_iter().collect();
        things.sort_unstable();
        things
    }

    #[test]
    fn the_ceiling_and_the_near_walls_are_before_a_room() {
        assert_eq!(things(vec3(9.0, 8.0, 7.0)), [CEILING, WALLS[0], WALLS[2]]);
        assert_eq!(things(vec3(-9.0, 1.5, 0.0)), [WALLS[1]]);
        assert_eq!(things(vec3(0.0, 20.0, 0.0)), [CEILING]);
        assert!(things(vec3(0.0, 1.5, 0.0)).is_empty(), "in the room itself");
    }

    #[test]
    fn without_a_ceiling_nothing_is_before_a_room() {
        let mut open = cellar();
        open.remove(1);
        assert_eq!(seen(&open, &[], vec3(9.0, 8.0, 7.0)), Before::default());
        // Nor is what goes over a road.
        let bridge = [cellar().remove(0), cellar().remove(1)];
        assert_eq!(seen(&bridge, &[], vec3(9.0, 8.0, 7.0)), Before::default());
    }

    #[test]
    fn of_two_storeys_the_upper_one_is_seen_from_above() {
        let mut house = cellar();
        let upper = cellar().into_iter().skip(1).map(|(id, body)| {
            let at = body.at.position + Vec3::Y * 3.2;
            put(id + 10, at, body.at.scale)
        });
        house.extend(upper);
        let before = seen(&house, &[], vec3(0.0, 30.0, 0.0));
        assert_eq!(before.things, HashSet::from([CEILING + 10]));
    }

    #[test]
    fn a_sky_around_the_level_makes_no_room_of_it() {
        let mut level = cellar();
        level.push(put(50, Vec3::ZERO, Vec3::splat(500.0)));
        let before = seen(&level, &[], vec3(0.0, 20.0, 0.0));
        assert_eq!(before.things, HashSet::from([CEILING]));
        level.retain(|(id, _)| [FLOOR, TABLE, 50, 3].contains(id));
        assert_eq!(seen(&level, &[], vec3(0.0, 20.0, 0.0)), Before::default());
    }

    #[test]
    fn the_blocks_before_a_room_go_and_the_far_ones_stay() {
        let mut map = BlockMap::new(Vec3::ONE);
        let wall = || Some(ponko::blocks::Block::new("wall"));
        map.fill(ivec3(0, 0, 0), ivec3(7, 4, 7), wall());
        map.fill(ivec3(1, 1, 1), ivec3(6, 3, 6), None);
        let at = d3::Transform::at(vec3(20.0, 0.0, 0.0));
        let before = seen(&[], &[(9, at, map.clone())], vec3(40.0, 20.0, 20.0));
        let cells = &before.cells[&9];
        let gone = |x, y, z| cells.contains(&(ivec3(x, y, z), false));
        // The ceiling, both near walls, and the edge and corner between them.
        assert!(gone(3, 4, 3) && gone(7, 2, 3) && gone(3, 2, 7) && gone(7, 2, 7) && gone(7, 4, 7));
        assert!(!gone(0, 2, 3) && !gone(3, 2, 0) && !gone(3, 0, 3) && !gone(0, 2, 0));
        // With thin floors for a ceiling.
        map.fill(ivec3(0, 4, 0), ivec3(7, 4, 7), None);
        map.fill_floor(ivec3(0, 4, 0), ivec3(7, 4, 7), wall());
        let before = seen(&[], &[(9, at, map)], vec3(24.0, 20.0, 4.0));
        assert!(before.cells[&9].contains(&(ivec3(3, 4, 3), true)));
        assert!(!before.cells[&9].contains(&(ivec3(7, 2, 3), false)));
    }
}
