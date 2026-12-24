//! Tile maps on a stage: the engine spawns them from their files, and what
//! is painted since then is put into what it spawned, cell by cell.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use image::{Rgba, RgbaImage};
use ponko::d2;
use ponko::prelude::*;
use ponko::tilemap::{LevelLayer, LevelOptions, LevelRoot, LevelTile, TileMap};
use serde_json::Value;

use super::{Folder, Stage};
use crate::document::Id;
use crate::maps::{self, Since, cells};
use crate::places::Quad;
use crate::shapes::Picture;

/// A map that an entity shows.
struct Shown {
    file: PathBuf,
    name: String,
    /// What was painted until then is there.
    seen: u64,
    /// What can be hit of it isn't as it is drawn.
    reshape: bool,
    /// It was looked at why it isn't there.
    told: bool,
}

/// The layer of a map that is painted: the others are faint.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Focus {
    pub map: Id,
    /// By the engine's numbers.
    pub layer: Option<usize>,
    pub hidden: HashSet<usize>,
}

#[derive(Default)]
pub(super) struct Maps {
    shown: BTreeMap<Id, Shown>,
    focus: Option<Focus>,
    /// The colours that layers have by themselves.
    colors: HashMap<Entity, Color>,
}

/// How much is seen of layers that aren't painted.
const FAINT: f32 = 0.35;

/// More cells than this across have a coarse outline.
const CELLS: i32 = 2048;

/// The tile of cell `gid` as the engine says it, by where the numbers of
/// each tileset begin.
pub fn as_tile(gid: u32, firsts: &[u32]) -> Option<LevelTile> {
    let number = cells::tile(gid);
    if number == 0 {
        return None;
    }
    let set = firsts.iter().rposition(|first| *first <= number)?;
    let bit = |of: u32, flip: u8| if gid & of == 0 { 0 } else { flip };
    let mut tile = LevelTile::new(set as u16, number - firsts[set]);
    tile.flip = bit(cells::FLIP_X, TileMap::FLIP_X)
        | bit(cells::FLIP_Y, TileMap::FLIP_Y)
        | bit(cells::FLIP_D, TileMap::FLIP_DIAGONAL)
        | bit(cells::TURN_120, TileMap::TURN_120);
    Some(tile)
}

impl Stage {
    /// Entity `id` shows the map its component says now, or none.
    pub(super) fn map_applied(&mut self, id: Id, file: Option<&Value>) {
        self.maps.shown.remove(&id);
        let name = file
            .and_then(|file| file["path"].as_str())
            .filter(|name| !name.is_empty());
        let Some((name, assets)) = name.zip(self.assets.clone()) else {
            return;
        };
        let Ok(file) = Folder(assets).path(name) else { return };
        // It is read here too, for what is painted.
        if let Ok(map) = maps::get(&file) {
            let sets = maps::sets(&map, &file);
            let lost = sets
                .iter()
                .filter_map(maps::sets::Set::image)
                .find(|image| !image.exists());
            if let Some(image) = lost {
                let image = image.file_name().map(|n| n.to_string_lossy().into_owned());
                self.missing.insert(id, image.unwrap_or_default());
            }
        }
        let shown = Shown {
            file,
            name: name.to_string(),
            seen: maps::now(),
            reshape: true,
            told: false,
        };
        self.maps.shown.insert(id, shown);
    }

    /// Puts what was painted since the last time into the maps.
    pub(super) fn follow_maps(&mut self) {
        let mut reshaped = Vec::new();
        let world = &mut self.game.ctx().world;
        let mut work = Vec::new();
        for (&id, shown) in &mut self.maps.shown {
            let root = Entity::from_bits(id);
            match maps::since(&shown.file, shown.seen) {
                Since::Nothing if shown.reshape => {
                    shown.reshape = false;
                    reshaped.push(id);
                    continue;
                }
                Since::Nothing => continue,
                Since::Painted(list) if world.has::<LevelRoot>(root) => work.push((root, shown.file.clone(), list)),
                // The engine spawns it again from what the file is about to
                // have.
                _ => {
                    world.remove::<LevelRoot>(root);
                }
            }
            (shown.seen, shown.reshape, shown.told) = (maps::now(), true, false);
            self.frames = self.frames.max(3);
        }
        for (root, file, list) in work {
            let Ok(map) = maps::get(&file) else { continue };
            let firsts: Vec<u32> = maps::sets(&map, &file).iter().map(|set| set.first).collect();
            let layers = map.layers();
            for painted in list {
                let Some(layer) = layers.iter().find(|layer| layer.id == painted.layer) else {
                    continue;
                };
                let tiles = painted.cells.iter().map(|(cell, gid)| (*cell, as_tile(*gid, &firsts)));
                let tiles: Vec<_> = tiles.collect();
                self.game.ctx().set_level_tiles(root, layer.index, &tiles);
            }
        }
        for id in reshaped {
            if let Some(spot) = self.spots.get(&id).cloned() {
                self.place(id, spot);
            }
        }
    }

    /// What can be hit and is drawn around of the map of `id` at `at`.
    pub(super) fn map_quad(&self, id: Id, at: &d2::Transform, file: &Value) -> Option<Quad> {
        let shown = self.maps.shown.get(&id)?;
        let map = maps::get(&shown.file).ok()?;
        let [lo, hi] = map.bounds()?;
        let lay = map.lay();
        let tile = lay.cell;
        let size = ((hi - lo) / tile).ceil().as_ivec2().max(IVec2::ONE);
        // A huge one is looked at in larger steps.
        let step = (size.max_element() / CELLS + 1).max(1);
        let small = (size + step - 1) / step;
        // Several dots for each tile, so that its corners aren't taken for
        // pixels to be smoothed.
        let dots = if small.max_element() <= 256 { 4 } else { 1 };
        let mut seen = RgbaImage::new((small.x * dots) as u32, (small.y * dots) as u32);
        for layer in map.layers() {
            let Some(grid) = map.grids.get(&layer.id) else { continue };
            if !lay.shape.is_square() {
                // Each dot by itself: those of a cell aren't a box.
                let dot = (hi - lo) / vec2(seen.width() as f32, seen.height() as f32);
                for (x, y, pixel) in seen.enumerate_pixels_mut() {
                    let at = lo + (vec2(x as f32, y as f32) + 0.5) * dot - layer.offset;
                    if grid.get(lay.cell_at(at)) != 0 {
                        *pixel = Rgba([255; 4]);
                    }
                }
                continue;
            }
            for (cell, _) in grid.tiles() {
                let at = ((cell.as_vec2() * tile + layer.offset - lo) / tile + 0.01)
                    .floor()
                    .as_ivec2();
                let at = (at / step).clamp(IVec2::ZERO, small - 1) * dots;
                for dot in cells::area(at, at + dots - 1) {
                    seen.put_pixel(dot.x as u32, dot.y as u32, Rgba([255; 4]));
                }
            }
        }
        let covers = Rect { min: lo, max: hi };
        let [lo, hi] = [lo + at.position, hi + at.position];
        Some(Quad {
            covers,
            corners: [lo, vec2(hi.x, lo.y), hi, vec2(lo.x, hi.y)],
            z: file["z"].as_f64().unwrap_or(0.0) as f32,
            region: [Vec2::ZERO, (small * dots).as_vec2()],
            image: String::new(),
            picture: Some(Arc::new(Picture::new(&seen))),
        })
    }

    /// Says why maps aren't there that should be.
    pub(super) fn look_for_maps(&mut self) {
        let ctx = self.game.ctx();
        for (&id, shown) in &mut self.maps.shown {
            if shown.told || ctx.world.has::<LevelRoot>(Entity::from_bits(id)) {
                continue;
            }
            shown.told = true;
            if let Err(why) = ctx.assets.load_level(&shown.name, &LevelOptions::default()) {
                self.problems.insert((id, "TileMapFile".into()), why.to_string());
            }
        }
    }

    /// The file of the map that entity `id` shows.
    pub fn map_file(&self, id: Id) -> Option<&std::path::Path> {
        self.maps.shown.get(&id).map(|shown| shown.file.as_path())
    }

    /// The size of the tiles of the first map there is.
    pub fn tile_size(&self) -> Option<Vec2> {
        let shown = self.maps.shown.values().next()?;
        Some(maps::get(&shown.file).ok()?.tile())
    }

    /// The corner of a tile of map `id` that is nearest to `at`.
    pub fn tile_corner(&self, id: Id, at: Vec2) -> Option<Vec2> {
        let shown = self.maps.shown.get(&id)?;
        let from = self.spot(id)?.flat?.position;
        let map = maps::get(&shown.file).ok()?;
        let lay = map.lay();
        let tile = lay.cell;
        let layers = map.layers();
        let near = layers
            .iter()
            .filter(|layer| layer.parallax == Vec2::ONE)
            .filter_map(|layer| {
                let grid = map.grids.get(&layer.id)?;
                let origin = from + layer.offset;
                if !lay.shape.is_square() {
                    let cell = lay.cell_at(at - origin);
                    let around = lay.shape.neighbours(cell).chain([cell]);
                    let corners = around
                        .filter(|cell| grid.get(*cell) != 0)
                        .flat_map(|cell| lay.outline(cell));
                    let near = corners.map(|corner| origin + corner);
                    return near.min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
                }
                let corner = ((at - origin) / tile).round();
                let first = corner.as_ivec2() - 1;
                let there = cells::area(first, first + 1).any(|cell| grid.get(cell) != 0);
                there.then_some(origin + corner * tile)
            });
        near.min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
    }

    /// Has the layers of a map but one be faint, and some not seen at all.
    pub fn focus_on(&mut self, focus: Option<Focus>) {
        if self.maps.focus != focus {
            self.maps.focus = focus;
            self.frames = self.frames.max(1);
        }
    }

    pub(super) fn dim_layers(&mut self) {
        let focus = self.maps.focus.clone();
        if focus.is_none() && self.maps.colors.is_empty() {
            return;
        }
        let world = &mut self.game.ctx().world;
        let colors = &mut self.maps.colors;
        colors.retain(|e, _| world.is_alive(*e));
        for &id in self.maps.shown.keys() {
            let Some(root) = world.get::<LevelRoot>(Entity::from_bits(id)) else {
                continue;
            };
            let focus = focus.as_ref().filter(|focus| focus.map == id);
            for e in root.entities.clone() {
                let Some(layer) = world.get::<LevelLayer>(e).map(|l| l.index) else {
                    continue;
                };
                let hide = focus.is_some_and(|focus| focus.hidden.contains(&layer));
                if world.is_hidden(e) != hide {
                    world.set_hidden(e, hide);
                }
                let Some(map) = world.get_mut::<TileMap>(e) else {
                    continue;
                };
                let own = *colors.entry(e).or_insert(map.color);
                let faint = focus.is_some_and(|f| f.layer.is_some_and(|of| of != layer));
                let a = if faint { own.a * FAINT } else { own.a };
                map.color = Color { a, ..own };
            }
        }
        if focus.is_none() {
            self.maps.colors.clear();
        }
    }
}
