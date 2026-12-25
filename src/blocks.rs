//! Levels of blocks: floors, walls, ramps and stairs on a 3D grid.
//!
//! ```
//! use ponko::blocks::{Block, BlockMap};
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     let mut map = BlockMap::new(vec3(2.0, 2.0, 2.0)); // how large a cell is
//!     map.fill_floor(ivec3(0, 0, 0), ivec3(5, 0, 3), Some(Block::new("floor")));
//!     map.fill(ivec3(0, 0, 0), ivec3(5, 0, 0), Some(Block::new("wall")));
//!     map.set(ivec3(2, 0, 0), Some(Block::new("door")));
//!     ctx.world.spawn((d3::Transform::default(), map));
//! }
//! ```
//!
//! See [Block maps](https://ponko.dev/guide/blocks.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{IVec3, Quat, Vec3};
use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};

mod build;
mod follow;
mod pieces;
mod saved;

pub(crate) use follow::{BlockMaps, follow, forget};
pub use pieces::GREY_BLOCKS;

/// Cells along each side of the part of a map that is one mesh and one
/// collider.
const SIDE: i32 = 16;

/// Cells in such a part.
const VOLUME: usize = (SIDE * SIDE * SIDE) as usize;

/// The most parts a map has: 67 million cells.
const MAX_CHUNKS: usize = 16_384;

/// How far from the middle a cell may be, along each axis.
const FAR: i32 = 1 << 20;

/// What is in a cell of a [`BlockMap`]: which block, and how it is turned.
///
/// ```
/// use ponko::prelude::*;
/// let wall = Block::new("wall").turned(1);
/// assert_eq!((wall.name(), wall.turns()), ("wall", 1));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Block {
    name: Arc<str>,
    turned: u8,
}

impl Block {
    /// The block called `name`: one of [`GREY_BLOCKS`], or an object of the
    /// map's own model file.
    #[must_use]
    pub fn new(name: impl Into<Arc<str>>) -> Self {
        Self {
            name: name.into(),
            turned: 0,
        }
    }

    /// The same, after `quarters` more quarter turns to the left, seen from
    /// above.
    #[must_use]
    pub fn turned(mut self, quarters: i32) -> Self {
        self.turned = (i32::from(self.turned) + quarters.rem_euclid(4)).rem_euclid(4) as u8;
        self
    }

    /// Which block it is.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its quarter turns to the left, 0 to 3.
    #[must_use]
    pub fn turns(&self) -> u8 {
        self.turned
    }

    /// Its turn as a rotation.
    #[must_use]
    pub fn rotation(&self) -> Quat {
        turn(self.turned)
    }
}

fn turn(quarters: u8) -> Quat {
    Quat::from_rotation_y(f32::from(quarters) * std::f32::consts::FRAC_PI_2)
}

/// 16 × 16 × 16 cells. A cell is 0 if it is empty, else 1 + 4 × the number of
/// its block + its turns.
#[derive(Clone, Debug)]
struct Chunk {
    cells: Box<[u32; VOLUME]>,
    count: usize,
    /// Another one after every change: two chunks with the same are the same.
    stamp: u64,
}

fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The chunk that has `cell`, and the cell's place there.
fn place(cell: IVec3) -> (IVec3, usize) {
    let side = IVec3::splat(SIDE);
    let at = cell.rem_euclid(side);
    (cell.div_euclid(side), (at.x + SIDE * (at.z + SIDE * at.y)) as usize)
}

/// The cell of a chunk that is at `slot`.
fn cell_of(chunk: IVec3, slot: usize) -> IVec3 {
    let slot = slot as i32;
    chunk * SIDE + IVec3::new(slot % SIDE, slot / (SIDE * SIDE), slot / SIDE % SIDE)
}

/// A level built of blocks: walls, ramps and stairs, one to a cell of a 3D
/// grid, and a floor under each that has one. It is the quick way to rooms
/// that can be walked in, painted in the editor (**Add > Block Map**) or set
/// from code, also while the game runs.
///
/// ```
/// use ponko::prelude::*;
/// let mut map = BlockMap::new(vec3(2.0, 2.0, 2.0));
/// // A floor of 8 by 6 cells at height 0.
/// map.fill_floor(ivec3(0, 0, 0), ivec3(7, 0, 5), Some(Block::new("floor")));
/// map.set(ivec3(3, 0, 2), Some(Block::new("wall").turned(1)));
/// let cell = map.cell_at(vec3(7.0, 0.5, 5.0));
/// assert_eq!(cell, ivec3(3, 0, 2));
/// assert_eq!(map.get(cell).unwrap().name(), "wall");
/// ```
///
/// On an entity it is drawn and solid, with cell (0, 0, 0) beginning at the
/// entity's [`d3::Transform`](crate::d3::Transform). A new map has the
/// [grey blocks](GREY_BLOCKS), which need no file;
/// [`with_set`](Self::with_set) takes others from a model file, by their
/// names.
///
/// Reflected as `BlockMap`, so levels, prefabs and saves can have it.
#[derive(Clone, Debug, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockMap {
    /// A model file whose objects are the blocks, by their names. Empty for
    /// the grey ones.
    #[field(asset = "model")]
    set: String,
    /// How large a cell is.
    #[field(limit = 0.1..=100.0, unit = "m")]
    size: Vec3,
    /// Whether things bump into it.
    pub solid: bool,
    /// The material file grey blocks are drawn with instead, but for floors
    /// and slopes. Its picture repeats every 2 m.
    #[field(asset = "material")]
    pub walls: String,
    /// The same for what [`set_floor`](Self::set_floor) puts there.
    #[field(asset = "material")]
    pub floor: String,
    /// The same for the upper and lower sides of ramps and stairs, which
    /// make roofs.
    #[field(asset = "material")]
    pub slopes: String,
    /// Which block is where: runs of cells along X, each its first cell and
    /// how many there are.
    #[serde(with = "saved")]
    cells: Cells,
    /// What the cells have for a floor, written the same way.
    #[serde(with = "saved")]
    floors: Cells,
}

/// The cells of a map.
#[derive(Clone, Debug, Default)]
struct Cells {
    kinds: Vec<Arc<str>>,
    chunks: BTreeMap<[i32; 3], Arc<Chunk>>,
}

impl Default for BlockMap {
    /// An empty map of grey blocks, 2 m along each side.
    fn default() -> Self {
        Self::new(Vec3::splat(2.0))
    }
}

impl PartialEq for BlockMap {
    fn eq(&self, other: &Self) -> bool {
        let of = |map: &Self| (map.size, map.solid, map.cells.len(), map.floors.len());
        self.set == other.set
            && self.materials() == other.materials()
            && of(self) == of(other)
            && self.cells().all(|(cell, b)| other.get(cell) == Some(b))
            && self.floors().all(|(cell, b)| other.floor(cell) == Some(b))
    }
}

impl Cells {
    fn raw(&self, cell: IVec3) -> u32 {
        let (chunk, slot) = place(cell);
        self.chunks.get(&chunk.to_array()).map_or(0, |c| c.cells[slot])
    }

    /// The number of the block called `name`, a new one if there is none.
    fn kind(&mut self, name: &Arc<str>) -> u32 {
        let at = self.kinds.iter().position(|k| k == name).unwrap_or_else(|| {
            self.kinds.push(name.clone());
            self.kinds.len() - 1
        });
        at as u32
    }

    fn put(&mut self, cell: IVec3, value: u32) -> bool {
        if cell.cmplt(IVec3::splat(-FAR)).any() || cell.cmpgt(IVec3::splat(FAR)).any() {
            return false;
        }
        let (chunk, slot) = place(cell);
        let key = chunk.to_array();
        let Some(there) = self.chunks.get_mut(&key) else {
            if value == 0 {
                return true;
            }
            if self.chunks.len() >= MAX_CHUNKS {
                return false;
            }
            let mut cells = Box::new([0; VOLUME]);
            cells[slot] = value;
            let (count, stamp) = (1, stamp());
            self.chunks.insert(key, Arc::new(Chunk { cells, count, stamp }));
            return true;
        };
        let was = there.cells[slot];
        if was == value {
            return true;
        }
        let chunk = Arc::make_mut(there);
        chunk.cells[slot] = value;
        chunk.count = chunk.count + usize::from(value != 0) - usize::from(was != 0);
        chunk.stamp = stamp();
        if chunk.count == 0 {
            self.chunks.remove(&key);
        }
        true
    }

    fn block(&self, value: u32) -> Option<Block> {
        let value = value.checked_sub(1)?;
        Some(Block {
            name: self.kinds.get((value / 4) as usize)?.clone(),
            turned: (value % 4) as u8,
        })
    }

    fn fill(&mut self, from: IVec3, to: IVec3, block: Option<Block>) -> bool {
        let value = block.map_or(0, |b| 1 + 4 * self.kind(&b.name) + u32::from(b.turned));
        let edge = IVec3::splat(FAR);
        let (lo, hi) = (from.min(to).max(-edge), from.max(to).min(edge));
        if value == 0 {
            // Only what is there: the box may be large.
            let inside = |cell: &IVec3| cell.cmpge(lo).all() && cell.cmple(hi).all();
            let there: Vec<IVec3> = if lo == hi {
                vec![lo]
            } else {
                self.iter().map(|(cell, _)| cell).filter(inside).collect()
            };
            return there.into_iter().all(|cell| self.put(cell, 0));
        }
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    if !self.put(IVec3::new(x, y, z), value) {
                        return false;
                    }
                }
            }
        }
        lo == from.min(to) && hi == from.max(to)
    }

    fn iter(&self) -> impl Iterator<Item = (IVec3, Block)> + '_ {
        self.chunks.iter().flat_map(move |(at, chunk)| {
            let at = IVec3::from_array(*at);
            let full = chunk.cells.iter().enumerate().filter(|(_, v)| **v != 0);
            full.filter_map(move |(slot, v)| Some((cell_of(at, slot), self.block(*v)?)))
        })
    }

    fn len(&self) -> usize {
        self.chunks.values().map(|c| c.count).sum()
    }
}

impl BlockMap {
    /// An empty map of [grey blocks](GREY_BLOCKS) whose cells are `size`
    /// large.
    #[must_use]
    pub fn new(size: Vec3) -> Self {
        Self {
            set: String::new(),
            size,
            solid: true,
            walls: String::new(),
            floor: String::new(),
            slopes: String::new(),
            cells: Cells::default(),
            floors: Cells::default(),
        }
    }

    /// The material files of its walls, floors and slopes.
    fn materials(&self) -> [&str; 3] {
        [&self.walls, &self.floor, &self.slopes]
    }

    /// The same map with grey blocks drawn with these material files:
    /// [`walls`](Self::walls), [`floor`](Self::floor) and
    /// [`slopes`](Self::slopes). An empty name leaves them grey.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let house = BlockMap::default().with_materials("materials/plaster.json", "materials/planks.json", "materials/tiles.json");
    /// assert_eq!(house.slopes, "materials/tiles.json");
    /// ```
    #[must_use]
    pub fn with_materials(
        mut self,
        walls: impl Into<String>,
        floor: impl Into<String>,
        slopes: impl Into<String>,
    ) -> Self {
        (self.walls, self.floor, self.slopes) = (walls.into(), floor.into(), slopes.into());
        self
    }

    fn layers(&self) -> [&Cells; 2] {
        [&self.cells, &self.floors]
    }

    /// The same map with the blocks of model file `set`: its objects, by
    /// their names. The middle of an object's lower side belongs at the
    /// object's origin. A block the file doesn't have stays grey, so a level
    /// can be painted first and get its real walls later.
    #[must_use]
    pub fn with_set(mut self, set: impl Into<String>) -> Self {
        self.set = set.into();
        self
    }

    /// The model file its blocks are from; empty for the grey ones.
    #[must_use]
    pub fn set_file(&self) -> &str {
        &self.set
    }

    /// How large a cell is.
    #[must_use]
    pub fn cell_size(&self) -> Vec3 {
        let fine = |side: f32| if side.is_finite() { side.clamp(0.1, 100.0) } else { 2.0 };
        Vec3::from_array(self.size.to_array().map(fine))
    }

    /// The block in `cell`.
    #[must_use]
    pub fn get(&self, cell: IVec3) -> Option<Block> {
        self.cells.block(self.cells.raw(cell))
    }

    /// Puts `block` into `cell`, or takes away what is there. The map is
    /// drawn and solid that way from the next tick on. `false` if the cell
    /// is too far away for the map to have it.
    pub fn set(&mut self, cell: IVec3, block: Option<Block>) -> bool {
        self.fill(cell, cell, block)
    }

    /// Puts `block` into every cell of the box from `from` to `to`, both
    /// included, or empties them. `false` if the map couldn't have all of
    /// them.
    pub fn fill(&mut self, from: IVec3, to: IVec3, block: Option<Block>) -> bool {
        self.cells.fill(from, to, block)
    }

    /// What `cell` has for a floor, beside the block in it.
    #[must_use]
    pub fn floor(&self, cell: IVec3) -> Option<Block> {
        self.floors.block(self.floors.raw(cell))
    }

    /// Gives `cell` a floor, or takes it away. A wall or a door in the cell
    /// stands on it, and it is the ceiling of the cell below: the way to
    /// rooms over each other. `false` as for [`set`](Self::set).
    pub fn set_floor(&mut self, cell: IVec3, floor: Option<Block>) -> bool {
        self.fill_floor(cell, cell, floor)
    }

    /// Gives every cell of the box from `from` to `to` a floor, both
    /// included, or takes them away. `false` as for [`fill`](Self::fill).
    pub fn fill_floor(&mut self, from: IVec3, to: IVec3, floor: Option<Block>) -> bool {
        self.floors.fill(from, to, floor)
    }

    /// Takes every block and floor away.
    pub fn clear(&mut self) {
        self.cells = Cells::default();
        self.floors = Cells::default();
    }

    /// Every block and where it is, without the floors.
    pub fn cells(&self) -> impl Iterator<Item = (IVec3, Block)> + '_ {
        self.cells.iter()
    }

    /// Every floor and where it is.
    pub fn floors(&self) -> impl Iterator<Item = (IVec3, Block)> + '_ {
        self.floors.iter()
    }

    /// How many blocks and floors it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cells.len() + self.floors.len()
    }

    /// Whether it has no block and no floor.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.chunks.is_empty() && self.floors.chunks.is_empty()
    }

    /// The smallest box of cells that has every block and floor: its first
    /// and its last cell. `None` for an empty map.
    #[must_use]
    pub fn bounds(&self) -> Option<(IVec3, IVec3)> {
        let all = self.cells().chain(self.floors()).map(|(cell, _)| (cell, cell));
        all.reduce(|(lo, hi), (cell, _)| (lo.min(cell), hi.max(cell)))
    }

    /// The cell that `point` is in, in the map's own space: that of the world
    /// for a map at the origin, else
    /// `transform.to_local(&Transform::at(point)).position`.
    ///
    /// Where a ray hits a block is right at its surface: go half a cell along
    /// the normal for the empty cell in front of it, half a cell back for the
    /// block.
    #[must_use]
    pub fn cell_at(&self, point: Vec3) -> IVec3 {
        (point / self.cell_size()).floor().as_ivec3()
    }

    /// The middle of `cell`'s lower side, in the map's own space: where
    /// somebody in it stands.
    #[must_use]
    pub fn floor_of(&self, cell: IVec3) -> Vec3 {
        (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) * self.cell_size()
    }
}

/// On the entities that draw a [`BlockMap`] and are solid for it: whose they
/// are. What a ray or a collision tells of is one of them.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # use ponko::blocks::BlockPart;
/// # fn dig(ctx: &mut Ctx, hit: ponko::d3::Hit) {
/// // The pickaxe takes away the block it hits.
/// if let Some(&BlockPart(map)) = ctx.world.get(hit.entity)
///     && let Some(map) = ctx.world.get_mut::<BlockMap>(map)
/// {
///     let cell = map.cell_at(hit.point - hit.normal * 0.01);
///     map.set(cell, None);
/// }
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Component)]
pub struct BlockPart(pub Entity);
