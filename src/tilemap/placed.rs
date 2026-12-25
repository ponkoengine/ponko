//! Levels that are there: a map file as a component of a level
//! ([`TileMapFile`]), and changing the tiles of a spawned level while the
//! game runs ([`Ctx::set_level_tile`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glam::{IVec2, UVec2, Vec2};
use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};

use super::level::{LayerKind, Level, LevelLayer, MAX_LAYER_CELLS, TilesOf, over};
use super::pictures::{Dressed, OfTileset};
use super::{
    Decoration, LevelOptions, LevelRoot, Parallax, PlacedTile, TerrainCell, TerrainMarks, TerrainSet, TileInfo,
    TileMap, TileShape,
};
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::ecs_core::World;
use crate::reflect::NotSaved;
use crate::reflect::parts::Part;

/// The map an entity shows: a Tiled (`.tmj`, `.tmx`) or LDtk (`.ldtk`)
/// file, with its top-left corner at the entity's
/// [`d2::Transform`](crate::d2::Transform). It is how a map is put into a
/// level of the editor; code can also call
/// [`Ctx::spawn_level`](crate::ctx::Ctx::spawn_level).
///
/// The layers, objects and colliders of the file are spawned when the entity
/// comes, as [`Ctx::spawn_level_with`](crate::ctx::Ctx::spawn_level_with)
/// does it, and the entity gets the [`LevelRoot`]. They move with the entity
/// and go with it. World saves and scenes hold only the entity: everything
/// else, prefabs on the map's object layers included, comes from the file
/// again.
///
/// It is reflected as `"TileMapFile"`:
///
/// ```json
/// { "Transform2D": { "position": [0, 0] }, "TileMapFile": { "path": "maps/meadow.tmj" } }
/// ```
///
/// ```no_run
/// # use ponko::prelude::*;
/// # use ponko::tilemap::TileMapFile;
/// # fn f(ctx: &mut Ctx) {
/// ctx.world.spawn((d2::Transform::at(vec2(0.0, 0.0)), TileMapFile::new("maps/meadow.tmj")));
/// # }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Component, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TileMapFile {
    /// The map, an asset name.
    #[field(asset = "tilemap")]
    pub path: String,
    /// Where the map is in front of and behind other things: the `z` of its
    /// first object layer. Tile layers below that count down from here, the
    /// ones above it up. Without an object layer the top layer is here.
    pub z: f32,
    /// Which level of an LDtk project; empty for the first.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub level: String,
}

impl TileMapFile {
    /// The map in file `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    fn options(&self) -> LevelOptions {
        let options = LevelOptions::default().at_z(self.z);
        if self.level.is_empty() {
            options
        } else {
            options.level(&self.level)
        }
    }
}

/// A tile in a cell of a spawned level: which one, and how it is flipped.
///
/// ```
/// use ponko::tilemap::{LevelTile, TileMap};
/// let door = LevelTile::new(0, 12); // tile 12 of the level's first tileset
/// let mirrored = LevelTile { flip: TileMap::FLIP_X, ..door };
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LevelTile {
    /// Index into [`Level::tilesets`].
    pub tileset: u16,
    /// The tile in its tileset.
    pub id: u32,
    /// [`TileMap::FLIP_X`] | [`TileMap::FLIP_Y`] | [`TileMap::FLIP_DIAGONAL`].
    pub flip: u8,
}

impl LevelTile {
    /// Tile `id` of the level's tileset number `tileset`, not flipped.
    #[must_use]
    pub const fn new(tileset: u16, id: u32) -> Self {
        Self { tileset, id, flip: 0 }
    }

    /// Stands for an empty cell in a [`Grid`].
    const NONE: Self = Self {
        tileset: 0,
        id: 0,
        flip: u8::MAX,
    };
}

/// Stands for the tileset of a map whose tiles are moved from their cells:
/// no tile is put there.
const MOVED: u16 = u16::MAX;

/// The cells of a tile layer, once one was asked for or changed.
#[derive(Clone)]
struct Grid {
    tiles: Vec<LevelTile>,
    /// What is under the tiles above, where several are in one cell (LDtk).
    under: Vec<PlacedTile>,
    /// The maps that draw them, by tileset, or [`MOVED`]. A hidden layer has
    /// none.
    maps: Vec<(u16, Entity)>,
}

/// On the root of a spawned level: what its file said, but for the tiles
/// that its maps have. Shared with the snapshots of a rewind or a rollback
/// until a tile changes.
#[derive(Clone, Component)]
pub(super) struct LevelCells(Option<Arc<Cells>>);

#[derive(Clone)]
struct Cells {
    level: Level,
    grids: HashMap<usize, Grid>,
    /// Layers whose colliders are out of date.
    stale: BTreeSet<usize>,
    /// The cells changed since the level was spawned, by layer, if somebody
    /// wants to know.
    changed: Option<HashMap<(usize, IVec2), Option<LevelTile>>>,
}

impl LevelCells {
    pub(super) fn new(mut level: Level) -> Self {
        for layer in level.layers.iter_mut().filter(|l| l.visible) {
            if let LayerKind::Tiles(tiles) = &mut layer.kind {
                tiles.tiles = Vec::new();
            }
        }
        let (grids, stale) = Default::default();
        Self(Some(Arc::new(Cells {
            level,
            grids,
            stale,
            changed: None,
        })))
    }
}

/// Where in a layer of `size` whose first cell is `origin` `cell` is.
fn index(cell: IVec2, origin: IVec2, size: UVec2) -> Option<usize> {
    let at = cell.checked_sub(origin)?;
    let inside = at.cmpge(IVec2::ZERO).all() && at.as_uvec2().cmplt(size).all();
    inside.then(|| at.y as usize * size.x as usize + at.x as usize)
}

/// Copies `from`, `size` cells whose first is `origin`, into the larger
/// layer that starts at `to` and has `now` cells.
fn grown<T: Copy>(from: &[T], [origin, to]: [IVec2; 2], [size, now]: [UVec2; 2], empty: T) -> Vec<T> {
    let mut out = vec![empty; now.x as usize * now.y as usize];
    let (by, wide) = ((origin - to).as_uvec2(), size.x as usize);
    if wide > 0 {
        for (y, row) in from.chunks_exact(wide).enumerate() {
            let at = (by.y as usize + y) * now.x as usize + by.x as usize;
            out[at..at + wide].copy_from_slice(row);
        }
    }
    out
}

impl Cells {
    /// Layer `layer`'s cells, read from its maps the first time.
    fn grid(&mut self, ctx: &Ctx, root: Entity, layer: usize) -> Option<&mut Grid> {
        if !self.grids.contains_key(&layer) {
            let LayerKind::Tiles(tiles) = &mut self.level.layers.get_mut(layer)?.kind else {
                return None;
            };
            let size = tiles.size;
            let mut grid = Grid {
                tiles: vec![LevelTile::NONE; size.x as usize * size.y as usize],
                under: Vec::new(),
                maps: Vec::new(),
            };
            let mut put = |t: PlacedTile| {
                // One that is moved is drawn there, but isn't the cell's.
                if t.offset != IVec2::ZERO {
                    grid.under.push(t);
                    return;
                }
                let Some(slot) = index(t.cell.as_ivec2(), IVec2::ZERO, size) else {
                    return;
                };
                let (tileset, id, flip) = (t.tileset, t.id, t.flip);
                let was = std::mem::replace(&mut grid.tiles[slot], LevelTile { tileset, id, flip });
                if was != LevelTile::NONE {
                    let (tileset, id, flip) = (was.tileset, was.id, was.flip);
                    grid.under.push(PlacedTile { tileset, id, flip, ..t });
                }
            };
            std::mem::take(&mut tiles.tiles).into_iter().for_each(&mut put);
            let LayerKind::Tiles(tiles) = &self.level.layers.get(layer)?.kind else {
                return None;
            };
            let entities = &ctx.world.get::<LevelRoot>(root)?.entities;
            let mut maps: Vec<(TilesOf, Entity, &TileMap)> = entities
                .iter()
                .filter(|e| ctx.world.get::<LevelLayer>(**e).is_some_and(|l| l.index == layer))
                .filter_map(|&e| Some((*ctx.world.get::<TilesOf>(e)?, e, ctx.world.get::<TileMap>(e)?)))
                .collect();
            maps.sort_by(|a, b| a.2.z.total_cmp(&b.2.z));
            for &(TilesOf { tileset, moved }, _, map) in &maps {
                // The cell and the picture's place together say how far.
                let offset = match map.image_rect {
                    Some(image) if moved => (image.min - self.level.tile_place(tileset, tiles).min)
                        .round()
                        .as_ivec2(),
                    _ => IVec2::ZERO,
                };
                for (i, &tile) in map.tiles.iter().enumerate().filter(|(_, t)| **t != TileMap::EMPTY) {
                    let i = i as u32;
                    put(PlacedTile {
                        cell: UVec2::new(i % size.x, i / size.x),
                        tileset,
                        id: u32::from(tile),
                        flip: map.flips.get(i as usize).copied().unwrap_or(0),
                        offset,
                    });
                }
            }
            grid.maps = maps
                .into_iter()
                .map(|(of, e, _)| (if of.moved { MOVED } else { of.tileset }, e))
                .collect();
            self.grids.insert(layer, grid);
        }
        self.grids.get_mut(&layer)
    }

    /// Makes layer `layer` large enough for the cells from `lo` to `hi`, as
    /// far as a layer may grow.
    fn reach(&mut self, ctx: &mut Ctx, layer: usize, lo: IVec2, hi: IVec2) {
        /// Layers grow by whole blocks, so painting on doesn't move them for
        /// every cell.
        const BLOCK: i32 = 16;
        let Some(grid) = self.grids.get_mut(&layer) else { return };
        let of = &mut self.level.layers[layer];
        let LayerKind::Tiles(tiles) = &mut of.kind else { return };
        let (origin, size) = (tiles.origin, tiles.size);
        let end = origin + size.as_ivec2();
        let (mut min, mut max) = (lo, hi + 1);
        if size.min_element() > 0 {
            (min, max) = (min.min(origin), max.max(end));
            if min == origin && max == end {
                return;
            }
        }
        let min = min.div_euclid(IVec2::splat(BLOCK)) * BLOCK;
        let max = (max + BLOCK - 1).div_euclid(IVec2::splat(BLOCK)) * BLOCK;
        let now = (max.as_i64vec2() - min.as_i64vec2()).as_u64vec2();
        if now.x.saturating_mul(now.y) > MAX_LAYER_CELLS {
            return;
        }
        let now = now.as_uvec2();
        let origin = if size.min_element() > 0 { origin } else { min };
        let (from, sizes) = ([origin, min], [size, now]);
        grid.tiles = grown(&grid.tiles, from, sizes, LevelTile::NONE);
        let by = (origin - min).as_uvec2();
        let (shape, cell) = (self.level.shape, tiles.cell_size);
        // Blocks are even: in moved rows and columns, all stays where it is.
        let moved = shape.corner(origin, cell) - shape.corner(min, cell);
        for under in &mut grid.under {
            under.cell += by;
        }
        for &(_, e) in &grid.maps {
            if let Some(map) = ctx.world.get_mut::<TileMap>(e) {
                map.tiles = grown(&map.tiles, from, sizes, TileMap::EMPTY);
                if !map.flips.is_empty() {
                    map.flips = grown(&map.flips, from, sizes, 0);
                }
                map.size = now;
            }
            if let Some(t) = ctx.world.get_mut::<Transform2D>(e) {
                t.position -= moved;
            }
        }
        of.offset += shape.corner(min, cell) - shape.corner(tiles.origin, cell);
        (tiles.origin, tiles.size) = (min, now);
    }

    /// The map of layer `layer` for the tiles of `tileset`, made if there is
    /// none. `None` if its picture isn't there.
    fn map_for(&mut self, ctx: &mut Ctx, root: Entity, layer: usize, tileset: u16) -> Option<Entity> {
        let grid = self.grids.get_mut(&layer)?;
        if let Some((_, e)) = grid.maps.iter().find(|(set, _)| *set == tileset) {
            return Some(*e);
        }
        let of = &self.level.layers[layer];
        let LayerKind::Tiles(tiles) = &of.kind else { return None };
        if !of.visible {
            return None;
        }
        let dressed = match Dressed::new(ctx, self.level.tilesets.get(usize::from(tileset))?) {
            Ok(dressed) => OfTileset(dressed.into()),
            Err(e) => {
                ctx.level_classes.say_once(e.to_string());
                return None;
            }
        };
        let at = ctx.world.get::<Transform2D>(root)?.position;
        let map = self
            .level
            .tile_map(of, tiles, tileset, dressed.0.sheet, at + self.level.parallax_origin);
        let e = ctx.world.spawn((
            Transform2D::at(at + of.offset),
            map,
            LevelLayer::of(layer, of),
            TilesOf { tileset, moved: false },
            dressed,
            NotSaved,
        ));
        grid.maps.push((tileset, e));
        let world = &mut ctx.world;
        let rises = |world: &ponko_ecs::World, e: Entity| world.get::<TileMap>(e).map_or(0.0, over);
        grid.maps
            .sort_by(|a, b| rises(world, a.1).total_cmp(&rises(world, b.1)));
        let options = world.get::<LevelRoot>(root)?.options.clone();
        if let Some(shadows) = self.level.map_shadows(&self.level.layers[layer], tileset, &options) {
            world.insert(e, shadows);
        }
        for (i, (_, e)) in grid.maps.iter().enumerate() {
            if let Some(map) = world.get_mut::<TileMap>(*e) {
                map.z = self.level.map_z(layer, &options, i);
            }
        }
        world.get_mut::<LevelRoot>(root)?.entities.push(e);
        Some(e)
    }

    /// Has `cells` of layer `layer` be terrain `name`, and mends the borders
    /// around them; `None` takes away what is there.
    fn paint(&mut self, ctx: &mut Ctx, root: Entity, layer: usize, at: &[IVec2], name: Option<&str>) -> bool {
        if self.grid(ctx, root, layer).is_none() {
            return false;
        }
        let LayerKind::Tiles(of) = &self.level.layers[layer].kind else {
            return false;
        };
        let (infinite, tiles) = (self.level.infinite, &self.grids[&layer].tiles);
        let shape = self.level.shape;
        let holds = |cell: IVec2| match index(cell, of.origin, of.size) {
            Some(i) => Some(tiles[i])
                .filter(|t| *t != LevelTile::NONE)
                .ok_or(TerrainCell::Empty),
            None if infinite => Err(TerrainCell::Empty),
            None => Err(TerrainCell::Outside),
        };
        let paint = |tileset: u16, set: &TerrainSet, cells: &[IVec2], terrain: u8| {
            // Terrains have straight rows, also where those of the map aren't.
            let cells: Vec<IVec2> = cells.iter().map(|cell| shape.straight(*cell)).collect();
            let changes = set.paint(&cells, terrain, false, |cell| match holds(shape.bent(cell)) {
                Ok(tile) if tile.tileset == tileset => TerrainCell::Tile(tile.id, tile.flip),
                Ok(_) => TerrainCell::Other,
                Err(cell) => cell,
            });
            changes.into_iter().map(move |change| {
                let tile = change.tile.map(|(id, flip)| LevelTile { tileset, id, flip });
                (shape.bent(change.cell), tile)
            })
        };
        let sets = || {
            let tilesets = self.level.tilesets.iter().enumerate();
            tilesets.flat_map(|(i, tileset)| tileset.terrains.iter().map(move |set| (i as u16, set)))
        };
        let mut all = true;
        let changes: Vec<_> = if let Some(name) = name {
            let Some((tileset, set, terrain)) = sets().find_map(|(i, set)| Some((i, set, set.terrain(name)?))) else {
                return false;
            };
            all = !at.iter().any(|cell| holds(*cell) == Err(TerrainCell::Outside));
            paint(tileset, set, at, terrain).collect()
        } else {
            let mut changes: HashMap<IVec2, Option<LevelTile>> = at.iter().map(|cell| (*cell, None)).collect();
            for (tileset, set) in sets() {
                let own =
                    |cell: &IVec2| holds(*cell).is_ok_and(|t| t.tileset == tileset && set.tiles.contains_key(&t.id));
                let cells: Vec<IVec2> = at.iter().copied().filter(own).collect();
                if !cells.is_empty() {
                    changes.extend(paint(tileset, set, &cells, 0));
                }
            }
            changes.into_iter().collect()
        };
        let all = self.set(ctx, root, layer, &changes) && all;
        self.decorate(ctx, root, layer, changes.iter().map(|(cell, _)| *cell));
        all
    }

    /// Has the layer with the decorations of layer `layer`, if there is one,
    /// be right around `cells`.
    fn decorate(&mut self, ctx: &mut Ctx, root: Entity, layer: usize, cells: impl Iterator<Item = IVec2>) {
        let id = i64::from(self.level.layers[layer].id);
        let on = |of: &super::Layer| of.properties.i64(Decoration::ON) == Some(id);
        let Some(to) = self.level.layers.iter().position(on).filter(|_| id != 0) else {
            return;
        };
        if self.grid(ctx, root, to).is_none() {
            return;
        }
        let LayerKind::Tiles(of) = &self.level.layers[layer].kind else {
            return;
        };
        let tilesets = &self.level.tilesets;
        let rules = || tilesets.iter().flat_map(|tileset| &tileset.decorations);
        let tiles = &self.grids[&layer].tiles;
        let shape = self.level.shape;
        let shown = |cell: IVec2| {
            let tile =
                Some(tiles[index(shape.bent(cell), of.origin, of.size)?]).filter(|tile| *tile != LevelTile::NONE)?;
            let mut sets = tilesets.get(usize::from(tile.tileset))?.terrains.iter();
            sets.find_map(|set| Some((set, set.tiles.get(&tile.id)?.flipped(tile.flip))))
        };
        let numbered = |(name, id): &(String, u32)| {
            let tileset = tilesets.iter().position(|tileset| tileset.name == *name)?;
            Some(LevelTile {
                tileset: tileset as u16,
                id: *id,
                flip: 0,
            })
        };
        let known: HashSet<LevelTile> = rules().flat_map(|rule| &rule.tiles).filter_map(numbered).collect();
        let around = TerrainMarks::PLACES.into_iter().chain([IVec2::ZERO]);
        let cells: HashSet<IVec2> = cells
            .flat_map(|cell| around.clone().map(move |by| shape.bent(shape.straight(cell) + by)))
            .collect();
        let mut changes = Vec::new();
        for cell in cells {
            let now = self.held(to, cell);
            // What was put there by hand stays.
            if now.is_some_and(|now| !known.contains(&now)) {
                continue;
            }
            let tile = Decoration::pick(rules(), shape.straight(cell), shown).and_then(numbered);
            if tile != now {
                changes.push((cell, tile));
            }
        }
        self.set(ctx, root, to, &changes);
    }

    /// The tile in a cell of a layer that was read.
    fn held(&self, layer: usize, cell: IVec2) -> Option<LevelTile> {
        let LayerKind::Tiles(of) = &self.level.layers[layer].kind else {
            return None;
        };
        let tile = self.grids.get(&layer)?.tiles[index(cell, of.origin, of.size)?];
        (tile != LevelTile::NONE).then_some(tile)
    }

    /// Puts `tiles` into layer `layer`; whether all of them are there now.
    fn set(&mut self, ctx: &mut Ctx, root: Entity, layer: usize, tiles: &[(IVec2, Option<LevelTile>)]) -> bool {
        if tiles.is_empty() {
            return true;
        }
        if self.grid(ctx, root, layer).is_none() {
            return false;
        }
        if self.level.infinite {
            let new = tiles.iter().filter(|(_, tile)| tile.is_some()).map(|(cell, _)| *cell);
            let bounds = new.fold(None, |b: Option<(IVec2, IVec2)>, c| {
                Some(b.map_or((c, c), |(lo, hi)| (lo.min(c), hi.max(c))))
            });
            if let Some((lo, hi)) = bounds {
                self.reach(ctx, layer, lo, hi);
            }
        }
        // Their maps first: making one may change the others' order.
        let mut sets: Vec<u16> = tiles.iter().filter_map(|(_, t)| Some((*t)?.tileset)).collect();
        sets.sort_unstable();
        sets.dedup();
        for set in sets {
            self.map_for(ctx, root, layer, set);
        }
        let LayerKind::Tiles(of) = &self.level.layers[layer].kind else {
            return false;
        };
        let Some(grid) = self.grids.get_mut(&layer) else {
            return false;
        };
        let known = self.level.tilesets.len();
        let mut all = true;
        let mut cells: Vec<(UVec2, Option<LevelTile>)> = Vec::with_capacity(tiles.len());
        for &(cell, tile) in tiles {
            let Some(i) = index(cell, of.origin, of.size) else {
                all &= tile.is_none();
                continue;
            };
            if tile.is_some_and(|t| usize::from(t.tileset) >= known) {
                all = false;
                continue;
            }
            let tile = tile.map(|t| LevelTile {
                flip: t.flip & TileMap::FLIPS,
                ..t
            });
            grid.tiles[i] = tile.unwrap_or(LevelTile::NONE);
            if let Some(changed) = &mut self.changed {
                changed.insert((layer, cell), tile);
            }
            cells.push(((cell - of.origin).as_uvec2(), tile));
        }
        if !grid.under.is_empty() {
            grid.under.retain(|t| !cells.iter().any(|(cell, _)| *cell == t.cell));
        }
        for &(set, e) in &grid.maps {
            let Some(map) = ctx.world.get_mut::<TileMap>(e) else {
                continue;
            };
            for (cell, tile) in &cells {
                let own = tile.filter(|t| t.tileset == set);
                let frame = own.and_then(|t| u16::try_from(t.id).ok());
                map.set_flipped(cell.x, cell.y, frame, own.map_or(0, |t| t.flip));
            }
        }
        if !cells.is_empty() {
            self.stale.insert(layer);
        }
        all
    }
}

/// # Tile levels
impl Ctx {
    /// Lets `with` have the cells of the level at `root`.
    fn with_cells<R>(&mut self, root: Entity, with: impl FnOnce(&mut Cells, &mut Self) -> R) -> Option<R> {
        let mut cells = self.world.get_mut::<LevelCells>(root)?.0.take()?;
        let out = with(Arc::make_mut(&mut cells), self);
        if let Some(back) = self.world.get_mut::<LevelCells>(root) {
            back.0 = Some(cells);
        }
        Some(out)
    }

    fn level_cells(&self, root: Entity) -> Option<&Cells> {
        self.world.get::<LevelCells>(root)?.0.as_deref()
    }

    /// The number of the layer called `name` of the spawned level at `root`,
    /// for [`set_level_tile`](Self::set_level_tile): its index in
    /// [`Level::layers`].
    #[must_use]
    pub fn level_layer(&self, root: Entity, name: &str) -> Option<usize> {
        let layers = &self.level_cells(root)?.level.layers;
        layers.iter().position(|layer| layer.name == name)
    }

    /// The cell of tile layer `layer` that the world point `at` is in, for
    /// the spawned level at `root`. Cells are counted as in the map's editor,
    /// from the map's corner; there are cells also where no tile is, left of
    /// it and above it too.
    #[must_use]
    pub fn level_cell_at(&self, root: Entity, layer: usize, at: Vec2) -> Option<IVec2> {
        let origin = self.world.get::<Transform2D>(root)?.position;
        let level = &self.level_cells(root)?.level;
        let layer = level.layers.get(layer)?;
        let LayerKind::Tiles(tiles) = &layer.kind else {
            return None;
        };
        let cell = level.shape.cell_at(at - origin - layer.offset, tiles.cell_size);
        Some(cell + tiles.origin)
    }

    /// The middle of `cell` of tile layer `layer` of the spawned level at
    /// `root`, in the world: where a unit on it stands.
    /// [`level_cell_at`](Self::level_cell_at) gives the cell back.
    #[must_use]
    pub fn level_cell_center(&self, root: Entity, layer: usize, cell: IVec2) -> Option<Vec2> {
        let origin = self.world.get::<Transform2D>(root)?.position;
        let level = &self.level_cells(root)?.level;
        let layer = level.layers.get(layer)?;
        let LayerKind::Tiles(tiles) = &layer.kind else {
            return None;
        };
        let at = level.shape.center(cell - tiles.origin, tiles.cell_size);
        Some(origin + layer.offset + at)
    }

    /// How the cells of the spawned level at `root` lie, to ask for the
    /// [neighbours](TileShape::neighbours) of one or the
    /// [steps](TileShape::distance) between two.
    #[must_use]
    pub fn level_shape(&self, root: Entity) -> Option<TileShape> {
        Some(self.level_cells(root)?.level.shape)
    }

    /// The tile in `cell` of layer `layer` of the spawned level at `root`;
    /// the top one where a cell has several.
    pub fn level_tile(&mut self, root: Entity, layer: usize, cell: IVec2) -> Option<LevelTile> {
        let read = |cells: &Cells| {
            let LayerKind::Tiles(of) = &cells.level.layers[layer].kind else {
                return None;
            };
            let at = index(cell, of.origin, of.size)?;
            Some(cells.grids[&layer].tiles[at]).filter(|t| *t != LevelTile::NONE)
        };
        // Only the first look at a layer writes something down.
        if let Some(cells) = self.level_cells(root).filter(|cells| cells.grids.contains_key(&layer)) {
            return read(cells);
        }
        self.with_cells(root, |cells, ctx| {
            cells.grid(ctx, root, layer)?;
            read(cells)
        })?
    }

    /// What the level's editor says about a tile of the spawned level at
    /// `root`: its class, properties, animation and shapes. `None` for a
    /// tile it says nothing about.
    #[must_use]
    pub fn level_tile_info(&self, root: Entity, tile: LevelTile) -> Option<&TileInfo> {
        self.level_cells(root)?.level.tile_info(tile.tileset, tile.id)
    }

    /// Puts `tile` into `cell` of layer `layer` of the spawned level at
    /// `root`, or empties the cell with `None`: what is dug out or built
    /// while the game runs. The level's colliders follow before the next
    /// frame. `false` if there is no such layer or tileset, or the cell is
    /// past the edge of the map; one that is infinite in Tiled gets larger.
    ///
    /// The file stays as it is: spawning it again gives the level as it was
    /// drawn. A level that was [entered](Self::enter_level) remembers its
    /// changed cells.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn dig(ctx: &mut Ctx, level: Entity) {
    /// let ground = ctx.level_layer(level, "Ground").expect("a layer called Ground");
    /// let at = ctx.mouse_world();
    /// if let Some(cell) = ctx.level_cell_at(level, ground, at) {
    ///     ctx.set_level_tile(level, ground, cell, None);
    /// }
    /// # }
    /// ```
    pub fn set_level_tile(&mut self, root: Entity, layer: usize, cell: IVec2, tile: Option<LevelTile>) -> bool {
        self.set_level_tiles(root, layer, &[(cell, tile)])
    }

    /// Changes many cells at once, as [`set_level_tile`](Self::set_level_tile)
    /// does one. `false` if one of them couldn't be.
    pub fn set_level_tiles(&mut self, root: Entity, layer: usize, tiles: &[(IVec2, Option<LevelTile>)]) -> bool {
        self.with_cells(root, |cells, ctx| cells.set(ctx, root, layer, tiles))
            .unwrap_or(false)
    }

    /// Has `cells` of layer `layer` of the spawned level at `root` be of
    /// terrain `name`, as it is called in the map's editor, with the borders
    /// and corners that belong there: those of the cells around change too.
    /// `None` takes away what is there, as when a wall is dug through.
    ///
    /// `false` if there is no such layer or terrain, or a cell is past the
    /// edge of the map.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn dig(ctx: &mut Ctx, level: Entity) {
    /// let ground = ctx.level_layer(level, "Ground").expect("a layer called Ground");
    /// ctx.paint_level_terrain(level, ground, &[ivec2(4, 7), ivec2(5, 7)], Some("grass"));
    /// ctx.paint_level_terrain(level, ground, &[ivec2(9, 7)], None);
    /// # }
    /// ```
    pub fn paint_level_terrain(&mut self, root: Entity, layer: usize, cells: &[IVec2], name: Option<&str>) -> bool {
        self.with_cells(root, |level, ctx| level.paint(ctx, root, layer, cells, name))
            .unwrap_or(false)
    }

    /// The terrain in `cell` of layer `layer` of the spawned level at `root`:
    /// what somebody there walks on. `None` where there is no tile of one.
    pub fn level_terrain(&mut self, root: Entity, layer: usize, cell: IVec2) -> Option<String> {
        let tile = self.level_tile(root, layer, cell)?;
        let tileset = self.level_cells(root)?.level.tilesets.get(usize::from(tile.tileset))?;
        let mut of = tileset.terrains.iter().filter_map(|set| {
            let at = set.tiles.get(&tile.id)?.middle.checked_sub(1)?;
            Some(set.terrains.get(usize::from(at))?.name.clone())
        });
        of.next()
    }

    /// From now on, notes which cells of the level at `root` change.
    pub(crate) fn log_level_tiles(&mut self, root: Entity) {
        self.with_cells(root, |cells, _| cells.changed = Some(HashMap::new()));
    }

    /// The cells noted since [`log_level_tiles`](Self::log_level_tiles), with
    /// their layers' names.
    pub(crate) fn changed_level_tiles(&self, root: Entity) -> ChangedTiles {
        let Some(cells) = self.level_cells(root) else {
            return Vec::new();
        };
        let mut out: Vec<_> = cells
            .changed
            .iter()
            .flatten()
            .filter_map(|(&(layer, cell), tile)| {
                Some((cells.level.layers.get(layer)?.name.clone(), cell.to_array(), *tile))
            })
            .collect();
        out.sort_unstable_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        out
    }

    /// Puts `tiles` back that [`changed_level_tiles`](Self::changed_level_tiles)
    /// gave.
    pub(crate) fn bring_level_tiles(&mut self, root: Entity, tiles: &ChangedTiles) {
        for layer in tiles.chunk_by(|a, b| a.0 == b.0) {
            if let Some(index) = self.level_layer(root, &layer[0].0) {
                let cells: Vec<_> = layer
                    .iter()
                    .map(|(_, cell, t)| (IVec2::from_array(*cell), *t))
                    .collect();
                self.set_level_tiles(root, index, &cells);
            }
        }
    }

    /// Makes the colliders of the layers of the level at `root` that changed
    /// what the tiles say now.
    #[cfg(feature = "physics")]
    fn renew_level_colliders(&mut self, root: Entity) {
        use super::level::BodyOf;
        use crate::physics::Collider;
        let Some(at) = self.world.get::<Transform2D>(root).map(|t| t.position) else {
            return;
        };
        let Some(options) = self.world.get::<LevelRoot>(root).map(|r| r.options.clone()) else {
            return;
        };
        let at_place = |t: &Transform2D| [t.position.x, t.position.y, t.rotation].map(f32::to_bits);
        self.with_cells(root, |cells, ctx| {
            for layer in std::mem::take(&mut cells.stale) {
                if options.no_colliders {
                    continue;
                }
                let Some(grid) = cells.grids.get(&layer) else { continue };
                let LayerKind::Tiles(tiles) = &mut cells.level.layers[layer].kind else {
                    continue;
                };
                let wide = tiles.size.x;
                tiles.tiles.clone_from(&grid.under);
                let there = grid.tiles.iter().enumerate();
                tiles
                    .tiles
                    .extend(there.filter(|(_, t)| **t != LevelTile::NONE).map(|(i, t)| PlacedTile {
                        cell: UVec2::new(i as u32 % wide, i as u32 / wide),
                        tileset: t.tileset,
                        id: t.id,
                        flip: t.flip,
                        offset: IVec2::ZERO,
                    }));
                let bodies = ctx.level_bodies(&cells.level, at, &options, Some(layer));
                if let LayerKind::Tiles(tiles) = &mut cells.level.layers[layer].kind {
                    tiles.tiles = Vec::new();
                }
                // What is as it was stays: whatever stands on it does too.
                let Some(level) = ctx.world.get_mut::<LevelRoot>(root) else {
                    return;
                };
                let mut entities = std::mem::take(&mut level.entities);
                let mut old: HashMap<[u32; 3], Vec<Entity>> = HashMap::new();
                entities.retain(|&e| {
                    let of = ctx.world.get::<BodyOf>(e).is_some_and(|of| of.0 == layer);
                    let place = ctx.world.get::<Transform2D>(e).filter(|_| of).map(at_place);
                    if let Some(place) = place {
                        old.entry(place).or_default().push(e);
                    }
                    place.is_none()
                });
                for body in bodies {
                    let same = |e: &Entity| {
                        let made_of = ctx.world.get::<crate::collision::Surface>(*e).map(|s| s.name);
                        ctx.world.get::<Collider>(*e) == Some(&body.1) && made_of.unwrap_or_default() == body.2
                    };
                    let kept = old.get_mut(&at_place(&body.0)).and_then(|there| {
                        let i = there.iter().position(same)?;
                        Some(there.swap_remove(i))
                    });
                    entities.push(kept.unwrap_or_else(|| ctx.spawn_level_body(body)));
                }
                for e in old.into_values().flatten() {
                    ctx.world.despawn(e);
                }
                if let Some(level) = ctx.world.get_mut::<LevelRoot>(root) {
                    level.entities = entities;
                }
            }
        });
    }
}

/// The cells of a level that aren't as its file has them: layer, cell, tile.
pub(crate) type ChangedTiles = Vec<(String, [i32; 2], Option<LevelTile>)>;

/// A map that a [`TileMapFile`] had spawned.
struct PlacedMap {
    file: TileMapFile,
    at: Vec2,
    entities: Vec<Entity>,
    /// It couldn't be: when that was tried, and what was said about it.
    failed: Option<(f64, String)>,
}

/// The maps of the entities with a [`TileMapFile`], and the cells that maps
/// get back once they are there ([`Ctx::enter_level`]).
#[derive(Default)]
pub(crate) struct PlacedMaps(HashMap<Entity, PlacedMap>, Vec<(Entity, ChangedTiles)>);

/// The world was replaced by another: its maps went with it.
pub(crate) fn forget_maps(ctx: &mut Ctx) {
    ctx.placed_maps = PlacedMaps::default();
}

/// The cells of the map of `e` that aren't as in its file.
pub(crate) fn changed_map_tiles(ctx: &Ctx, e: Entity) -> ChangedTiles {
    match ctx.placed_maps.1.iter().find(|(of, _)| *of == e) {
        Some((_, tiles)) => tiles.clone(),
        None => ctx.changed_level_tiles(e),
    }
}

/// The map of `e` gets these cells as soon as it is there.
pub(crate) fn expect_map_tiles(ctx: &mut Ctx, e: Entity, tiles: &ChangedTiles) {
    ctx.placed_maps.1.retain(|(of, _)| *of != e);
    ctx.placed_maps.1.push((e, tiles.clone()));
}

/// Gives the maps that are there now the cells they wait for.
fn bring_expected_tiles(ctx: &mut Ctx) {
    for (e, tiles) in std::mem::take(&mut ctx.placed_maps.1) {
        if ctx.world.get::<LevelRoot>(e).is_some() {
            ctx.bring_level_tiles(e, &tiles);
        } else if ctx.world.get::<TileMapFile>(e).is_some() {
            ctx.placed_maps.1.push((e, tiles));
        }
    }
}

/// The step that keeps maps with their entities, run at the start of every
/// frame: an entity with a [`TileMapFile`] gets the map, and what was spawned
/// for it moves and goes with it. Colliders follow the cells that changed.
pub(crate) fn follow_maps(ctx: &mut Ctx) {
    /// Seconds until a file that didn't load is tried again.
    const AGAIN: f64 = 1.0;
    #[cfg(feature = "physics")]
    {
        let stale = |(e, c): (Entity, &LevelCells)| c.0.as_ref().is_some_and(|c| !c.stale.is_empty()).then_some(e);
        let mut cells = ctx.world.query::<(Entity, &LevelCells)>().include_disabled();
        let roots: Vec<Entity> = cells.iter().filter_map(stale).collect();
        for root in roots {
            ctx.renew_level_colliders(root);
        }
    }
    let mut wanted: Vec<(Entity, Vec2, TileMapFile)> = Vec::new();
    let maps = &ctx.placed_maps.0;
    let mut count = 0;
    let now = ctx.time.elapsed();
    ctx.world
        .query::<(Entity, &Transform2D, &TileMapFile, Option<&LevelRoot>)>()
        .include_disabled()
        .for_each(|(e, t, file, root)| {
            count += 1;
            let same = maps.get(&e).is_some_and(|map| {
                map.file == *file && {
                    let there = map.at == t.position && root.is_some();
                    let waits = map.failed.as_ref().is_some_and(|(at, _)| (now - at).abs() < AGAIN);
                    there || waits
                }
            });
            if !same {
                wanted.push((e, t.position, file.clone()));
            }
        });
    if wanted.is_empty() && count == maps.len() {
        // A level that was changed since has other entities.
        for (e, map) in &mut ctx.placed_maps.0 {
            if let Some(root) = ctx.world.get::<LevelRoot>(*e)
                && root.entities != map.entities
            {
                map.entities.clone_from(&root.entities);
            }
        }
        bring_expected_tiles(ctx);
        return;
    }
    let mut gone: Vec<Entity> = ctx.placed_maps.0.keys().copied().collect();
    gone.retain(|e| ctx.world.get::<TileMapFile>(*e).is_none());
    // In the same order on every machine: they are taken from a map.
    gone.sort_unstable_by_key(|e| e.to_bits());
    for e in gone {
        if let Some(map) = ctx.placed_maps.0.remove(&e) {
            take_away(ctx, e, map);
        }
    }
    for (e, at, file) in wanted {
        let before = ctx.placed_maps.0.remove(&e);
        let mut said = None;
        if let Some(mut map) = before {
            if map.file == file && map.failed.is_none() && ctx.world.get::<LevelRoot>(e).is_some() {
                move_map(ctx, e, &mut map, at);
                ctx.placed_maps.0.insert(e, map);
                continue;
            }
            said = map.failed.take().map(|(_, said)| said);
            take_away(ctx, e, map);
        }
        if file.path.is_empty() {
            continue;
        }
        let made = crate::assets::named::by_data(|| ctx.spawn_level_on(e, at, &file.path, file.options()));
        let failed = made.err().map(|error| {
            let error = error.to_string();
            if said.as_ref() != Some(&error) {
                ponko_base::messages::say_plain(ponko_base::messages::Level::Error, Some(&file.path), &error);
            }
            (now, error)
        });
        let root = ctx.world.get::<LevelRoot>(e);
        let entities = root.map(|root| root.entities.clone()).unwrap_or_default();
        for &part in &entities {
            // The file brings them back: a save has only the map's entity.
            ctx.world.insert(part, NotSaved);
        }
        ctx.placed_maps.0.insert(
            e,
            PlacedMap {
                file,
                at,
                entities,
                failed,
            },
        );
        ctx.log_level_tiles(e);
    }
    bring_expected_tiles(ctx);
}

// Made again from the entity's [`TileMapFile`]: a save needn't have them.
::inventory::submit! {
    Part::MadeAgain {
        component: World::component_id::<LevelRoot>,
        by: World::component_id::<TileMapFile>,
    }
}
::inventory::submit! {
    Part::MadeAgain {
        component: World::component_id::<LevelCells>,
        by: World::component_id::<TileMapFile>,
    }
}

/// Takes what was spawned for the map at `root` out of the world.
fn take_away(ctx: &mut Ctx, root: Entity, map: PlacedMap) {
    let now = ctx.world.get::<LevelRoot>(root).map(|root| root.entities.clone());
    for e in now.unwrap_or(map.entities) {
        ctx.despawn_with_all(e);
    }
    ctx.world.remove::<LevelRoot>(root);
    ctx.world.remove::<LevelCells>(root);
}

/// Moves what was spawned for the map at `root` along with that.
fn move_map(ctx: &mut Ctx, root: Entity, map: &mut PlacedMap, at: Vec2) {
    let by = at - map.at;
    map.at = at;
    if let Some(level) = ctx.world.get::<LevelRoot>(root) {
        map.entities.clone_from(&level.entities);
    }
    for &e in &map.entities {
        if let Some(t) = ctx.world.get_mut::<Transform2D>(e) {
            t.position += by;
        }
        if let Some(tiles) = ctx.world.get_mut::<TileMap>(e) {
            tiles.parallax_origin += by;
        }
        if let Some(parallax) = ctx.world.get_mut::<Parallax>(e) {
            parallax.origin += by;
        }
    }
}
