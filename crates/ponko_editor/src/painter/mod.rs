//! Painting tile maps: the tool in the view, the Tiles panel beside it, and
//! what the two share. The maps themselves are in [`crate::maps`].

mod areas;
mod decor;
mod panel;
mod sheet;
pub mod start;
mod terrain;
mod tile;
mod tool;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui::Key;
use ponko::prelude::*;
use ponko::tilemap::{TerrainCell, TileMap};

use crate::document::{Document, Id};
use crate::editor::{Editor, Request};
use crate::icons;
use crate::level::Selection;
use crate::maps::cells::{self, Stamp};
use crate::maps::sets::{self, Set};
use crate::maps::{self, Change, Kind, Layer, Map};
use crate::stage::Stage;
use crate::stage::maps::Focus;

/// The tool and the panel have the same name.
pub const TILES: &str = "tiles";

/// What the left button does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Brush,
    Rectangle,
    Line,
    Fill,
    Select,
    Eraser,
}

impl Mode {
    pub const ALL: [(Self, &'static str, &'static str, &'static str); 6] = [
        (Self::Brush, icons::PENCIL_SIMPLE, "Brush", "B"),
        (Self::Rectangle, icons::SQUARE, "Rectangle", "R"),
        (Self::Line, icons::LINE_SEGMENT, "Line", "L"),
        (Self::Fill, icons::PAINT_BUCKET, "Fill", "F"),
        (Self::Select, icons::SELECTION, "Select", "S"),
        (Self::Eraser, icons::ERASER, "Eraser", "E"),
    ];
}

/// Tiles by the files of their tilesets, so they mean the same in any map.
pub type Clip = (IVec2, Vec<(IVec2, Option<PathBuf>, u32)>);

/// A terrain: the place of its tileset in the map, that of its set there,
/// and its number in the set, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ground {
    pub tileset: usize,
    pub set: usize,
    pub terrain: u8,
}

/// What the tool and the panel know.
#[derive(Default)]
pub struct Painter {
    pub mode: Mode,
    /// The map is one of hexagons: tiles turn by 60°.
    pub hexagons: bool,
    /// The map painted last, and its file.
    map: Option<(Id, PathBuf)>,
    /// The layer that is painted, by the file of its map.
    layers: HashMap<PathBuf, u32>,
    /// Layers that are hidden, and that are locked, in the editor alone.
    pub hidden: HashMap<PathBuf, HashSet<u32>>,
    pub locked: HashMap<PathBuf, HashSet<u32>>,
    /// The tiles in hand, by their numbers in the map.
    pub stamp: Stamp,
    /// The terrain in hand instead of them.
    pub terrain: Option<Ground>,
    /// The one that was in hand last.
    pub had: Option<Ground>,
    /// The one whose tiles are marked in the panel now.
    pub marked: Option<Ground>,
    /// Cells of a map's layer for which there was no tile that fits, and the
    /// one they got.
    unfit: HashMap<(PathBuf, u32), HashMap<IVec2, u32>>,
    /// Those of the number keys.
    pub kept: BTreeMap<u8, (Stamp, Option<Ground>)>,
    /// Paints one of the tiles in hand at a time, whichever comes.
    pub dice: bool,
    /// The layers that aren't painted are seen as clearly as the one that is.
    pub bright: bool,
    /// A click selects all equal tiles that touch.
    pub wand: bool,
    pub chosen: HashSet<IVec2>,
    pub clip: Option<Clip>,
    /// The cell painted last: a line goes on from it.
    last: Option<IVec2>,
    /// The cell under the pointer.
    pub over: Option<IVec2>,
    /// What was chosen in a menu that is about the tiles now.
    asked: Vec<Key>,
    /// Said for a while, and until when.
    note: Option<(String, f64)>,
    /// Whether the tool was in use a frame ago.
    on: bool,
}

thread_local! {
    /// Only the window's thread draws.
    static PAINTER: RefCell<Painter> = RefCell::default();
}

/// Lets `with` have what the tool and the panel share.
pub fn with<R>(with: impl FnOnce(&mut Painter) -> R) -> R {
    PAINTER.with_borrow_mut(with)
}

/// Whether the command with `key` is for the tiles, as they are painted.
pub fn takes(editor: &Editor, key: Key) -> bool {
    let tiles = editor.tool == TILES;
    if tiles {
        with(|p| p.asked.push(key));
    }
    tiles
}

/// A map that is painted.
#[derive(Debug, Clone)]
pub struct Target {
    pub id: Id,
    /// Its file, and as levels name it. Without one it isn't begun yet.
    pub file: PathBuf,
    pub name: String,
    /// Where it stands.
    pub at: Vec2,
}

/// The name of the file that entity `id` shows, if it is a tile map.
pub fn file_of(doc: &Document, id: Id) -> Option<&str> {
    doc.component(id, "TileMapFile")
        .map(|file| file["path"].as_str().unwrap_or(""))
}

impl Painter {
    /// The map to paint: the selected one, else the one painted last, else
    /// the first there is.
    pub fn target(&mut self, doc: &Document, selection: &Selection, stage: &Stage) -> Option<Target> {
        let primary = selection.primary().filter(|&id| file_of(doc, id).is_some());
        let last = self
            .map
            .as_ref()
            .map(|map| map.0)
            .filter(|&id| file_of(doc, id).is_some());
        let first = || doc.ids().iter().copied().find(|&id| file_of(doc, id).is_some());
        let id = primary.or(last).or_else(first)?;
        let name = file_of(doc, id)?.to_string();
        let file = stage.map_file(id).map(Path::to_path_buf).unwrap_or_default();
        let at = stage
            .spot(id)
            .and_then(|spot| spot.flat)
            .map_or(Vec2::ZERO, |at| at.position);
        if self.map.as_ref().is_none_or(|map| map.1 != file) {
            let before = self.map.take().map(|map| map.1);
            self.bring(before.as_deref(), &file);
            self.chosen.clear();
            self.last = None;
        }
        self.map = Some((id, file.clone()));
        Some(Target { id, file, name, at })
    }

    /// Has the tiles in hand mean the same in another map.
    fn bring(&mut self, from: Option<&Path>, to: &Path) {
        let Some((from, to_map)) = from.zip(maps::get(to).ok()) else {
            return;
        };
        let Ok(from_map) = maps::get(from) else { return };
        let (old, new) = (maps::sets(&from_map, from), maps::sets(&to_map, to));
        let clip = |stamp: &Stamp| named(stamp, &old);
        self.stamp = numbered(&clip(&self.stamp), &new).unwrap_or_default();
        (self.terrain, self.had, self.marked) = (None, None, None);
        let kept = std::mem::take(&mut self.kept).into_iter();
        self.kept = kept
            .filter_map(|(key, (stamp, _))| Some((key, (numbered(&clip(&stamp), &new)?, None))))
            .collect();
    }

    /// The layer of `map` that is painted.
    pub fn layer(&self, file: &Path, map: &Map) -> Option<Layer> {
        let layers = map.layers();
        let tiles = |layer: &&Layer| layer.kind == Kind::Tiles;
        let chosen = self.layers.get(file);
        let chosen = layers.iter().filter(tiles).find(|layer| Some(&layer.id) == chosen);
        // What comes by itself is hardly painted.
        let own = || layers.iter().filter(tiles).rfind(|layer| layer.decorates.is_none());
        chosen.or_else(own).or_else(|| layers.iter().rfind(tiles)).cloned()
    }

    pub fn choose_layer(&mut self, file: &Path, id: u32) {
        if self.layers.insert(file.to_path_buf(), id) != Some(id) {
            self.chosen.clear();
        }
    }

    pub fn is_hidden(&self, file: &Path, layer: u32) -> bool {
        self.hidden.get(file).is_some_and(|set| set.contains(&layer))
    }

    pub fn is_locked(&self, file: &Path, layer: u32) -> bool {
        self.locked.get(file).is_some_and(|set| set.contains(&layer))
    }

    /// The layer above or below the painted one, for the wheel.
    pub fn step_layer(&mut self, file: &Path, map: &Map, up: bool) -> Option<String> {
        let now = self.layer(file, map)?.id;
        let layers = map.layers();
        let list: Vec<_> = layers.iter().filter(|layer| layer.kind == Kind::Tiles).collect();
        let at = list.iter().position(|layer| layer.id == now)?;
        let to = if up {
            (at + 1).min(list.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        self.choose_layer(file, list[to].id);
        Some(list[to].name.clone())
    }

    /// What the stage shows less of while `target` is painted.
    fn focus(&self, target: &Target, map: &Map) -> Focus {
        let now = self.layer(&target.file, map);
        let hidden = map
            .layers()
            .into_iter()
            .filter(|layer| self.is_hidden(&target.file, layer.id));
        Focus {
            map: target.id,
            layer: now.map(|layer| layer.index).filter(|_| !self.bright),
            hidden: hidden.map(|layer| layer.index).collect(),
        }
    }

    pub fn say(&mut self, now: f64, text: impl Into<String>) {
        self.note = Some((text.into(), now + 4.0));
    }

    /// Takes tiles in hand, to paint with them.
    pub fn take(&mut self, stamp: Stamp) {
        self.stamp = stamp;
        self.terrain = None;
        if matches!(self.mode, Mode::Eraser | Mode::Select) {
            self.mode = Mode::Brush;
        }
    }

    /// Takes a terrain in hand; `stamp` is the tile that stands for it.
    pub fn take_ground(&mut self, ground: Ground, stamp: Stamp) {
        self.take(stamp);
        self.dice = false;
        self.terrain = Some(ground);
        self.had = Some(ground);
    }

    /// What `cells` and those around them get when the terrain in hand is
    /// painted there, or taken away: their tiles and whether these fit.
    fn grounded(
        &self,
        map: &Map,
        sets: &[Set],
        layer: u32,
        cells: &[IVec2],
        erase: bool,
        alone: bool,
    ) -> Option<Vec<(IVec2, u32, bool)>> {
        let ground = self.terrain?;
        let set = sets.iter().find(|set| set.index == ground.tileset)?;
        let terrains = maps::terrain::of(set);
        let terrains = terrains.get(ground.set)?;
        let grid = map.grids.get(&layer)?;
        let ends = !map.is_infinite();
        // Terrains have straight rows, also where those of the map aren't.
        let shape = map.lay().shape;
        let cells: Vec<IVec2> = cells.iter().map(|cell| shape.straight(*cell)).collect();
        let changes = terrains.paint(&cells, if erase { 0 } else { ground.terrain }, alone, |cell| {
            let cell = shape.bent(cell);
            if ends && !grid.contains(cell) {
                return TerrainCell::Outside;
            }
            match grid.get(cell) {
                0 => TerrainCell::Empty,
                gid if set.has(gid) => TerrainCell::Tile(cells::tile(gid) - set.first, stage_flips(gid)),
                _ => TerrainCell::Other,
            }
        });
        let gid = |(id, flip): (u32, u8)| (set.first + id) | map_flips(flip);
        let list = changes.into_iter();
        Some(
            list.map(|c| (shape.bent(c.cell), c.tile.map_or(0, gid), c.fits))
                .collect(),
        )
    }

    /// What cell `cell` gets of the tiles in hand, in an area painted from
    /// `from` on. With dice, `chance` says which.
    fn tile_for(&self, cell: IVec2, from: IVec2, sets: &[Set], chance: u64) -> u32 {
        if !self.dice {
            return self.stamp.repeated(cell - from);
        }
        let weight = |gid: u32| {
            let set = sets.iter().rfind(|set| set.first <= cells::tile(gid));
            set.map_or(1.0, |set| {
                sets::weight(set.about(cells::tile(gid) - set.first)).max(0.0)
            })
        };
        let all: f32 = self.stamp.tiles().map(|(_, gid)| weight(gid)).sum();
        let mut left = part_of(cell, chance) * all;
        let mut last = 0;
        for (_, gid) in self.stamp.tiles() {
            last = gid;
            left -= weight(gid);
            if left < 0.0 {
                break;
            }
        }
        last
    }
}

/// The flips of a number in a map, as the engine has them.
pub fn stage_flips(gid: u32) -> u8 {
    let one = |on: u32, flip: u8| if gid & on == 0 { 0 } else { flip };
    one(cells::FLIP_X, TileMap::FLIP_X)
        | one(cells::FLIP_Y, TileMap::FLIP_Y)
        | one(cells::FLIP_D, TileMap::FLIP_DIAGONAL)
        | one(cells::TURN_120, TileMap::TURN_120)
}

fn map_flips(flip: u8) -> u32 {
    let one = |on: u8, bit: u32| if flip & on == 0 { 0 } else { bit };
    one(TileMap::FLIP_X, cells::FLIP_X)
        | one(TileMap::FLIP_Y, cells::FLIP_Y)
        | one(TileMap::FLIP_DIAGONAL, cells::FLIP_D)
        | one(TileMap::TURN_120, cells::TURN_120)
}

/// A number from 0 to 1 that is always the same for a cell and a `seed`.
fn part_of(cell: IVec2, seed: u64) -> f32 {
    let mut x = (u64::from(cell.x as u32) << 32 | u64::from(cell.y as u32)) ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u32 << 24) as f32
}

/// The tiles of a stamp by the files of their tilesets.
pub fn named(stamp: &Stamp, sets: &[Set]) -> Clip {
    let tiles = stamp.tiles().map(|(at, gid)| {
        let number = cells::tile(gid);
        match sets.iter().rfind(|set| set.first <= number) {
            Some(set) => (at, set.file.clone(), (number - set.first) | cells::flips(gid)),
            None => (at, None, gid),
        }
    });
    (stamp.size, tiles.collect())
}

/// The same with the numbers they have among `sets`; none if there are none
/// of them.
pub fn numbered(clip: &Clip, sets: &[Set]) -> Option<Stamp> {
    let mut stamp = Stamp {
        size: clip.0,
        cells: vec![0; (clip.0.x * clip.0.y).max(0) as usize],
    };
    for (at, file, tile) in &clip.1 {
        if let Some(set) = sets.iter().find(|set| set.file.is_some() && set.file == *file) {
            stamp.cells[(at.y * clip.0.x + at.x) as usize] = (set.first + cells::tile(*tile)) | cells::flips(*tile);
        }
    }
    (!stamp.is_empty()).then_some(stamp)
}

/// Has the engine show less of the layers that aren't painted, and brings
/// the panel up when painting starts and the inspector when it ends.
pub fn watch(editor: &mut Editor) {
    let on = editor.tool == TILES;
    let was = with(|p| std::mem::replace(&mut p.on, on));
    if on != was {
        editor.request(Request::Panel(if on { TILES } else { "inspector" }));
    }
    if on {
        return;
    }
    if was {
        with(|p| {
            p.chosen.clear();
            p.over = None;
        });
        if let Some(stage) = editor.level_mut().and_then(|level| level.at_hand().stage) {
            stage.focus_on(None);
        }
    }
}

/// Whether Tab means painting now.
pub fn can_start(editor: &Editor) -> bool {
    editor.level().is_some_and(|level| {
        level.camera.kind == crate::view::Kind::Flat
            && (editor.tool == TILES
                || level
                    .selection
                    .primary()
                    .is_some_and(|id| file_of(&level.doc, id).is_some()))
    })
}

/// Does a change of a layer's cells, and has the decorations on it follow.
fn put(tx: &mut crate::document::Tx, change: Change) {
    let around = match &change {
        Change::Cells { map, layer, cells } => Some((
            map.clone(),
            *layer,
            cells.iter().map(|(cell, ..)| *cell).collect::<Vec<_>>(),
        )),
        _ => None,
    };
    tx.map(change);
    if let Some((file, layer, cells)) = around {
        maps::decor::refresh(tx, &file, layer, &cells);
    }
}

/// The cells of `layer` that become other ones, as a change; what is
/// outside of a map with an edge is left out, and `lost` says so.
fn painted(map: &Map, file: &Path, layer: u32, new: impl IntoIterator<Item = (IVec2, u32)>) -> (Option<Change>, bool) {
    let mut lost = false;
    let Some(grid) = map.grids.get(&layer) else {
        return (None, false);
    };
    let ends = !map.is_infinite();
    let mut seen = HashSet::new();
    let mut list = Vec::new();
    for (cell, gid) in new {
        if ends && !grid.contains(cell) {
            lost |= gid != 0;
            continue;
        }
        let before = grid.get(cell);
        if before != gid && seen.insert(cell) {
            list.push((cell, before, gid));
        }
    }
    let change = (!list.is_empty()).then(|| Change::Cells {
        map: file.to_path_buf(),
        layer,
        cells: list,
    });
    (change, lost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_depends_on_the_cell_alone() {
        let some: Vec<f32> = (0..1000).map(|x| part_of(ivec2(x, x / 7), 3)).collect();
        assert!(some.iter().all(|v| (0.0..1.0).contains(v)));
        let middle = some.iter().sum::<f32>() / 1000.0;
        assert!((middle - 0.5).abs() < 0.05, "{middle}");
        assert!((part_of(ivec2(4, 5), 1) - part_of(ivec2(4, 5), 1)).abs() < f32::EPSILON);
    }

    #[test]
    fn a_large_stamp_goes_on_in_its_own_pattern() {
        let mut painter = Painter {
            stamp: Stamp {
                size: ivec2(2, 1),
                cells: vec![1, 2],
            },
            ..Painter::default()
        };
        let row: Vec<u32> = (-2..3)
            .map(|x| painter.tile_for(ivec2(x, 0), IVec2::ZERO, &[], 0))
            .collect();
        assert_eq!(row, [1, 2, 1, 2, 1]);
        painter.dice = true;
        let row: Vec<u32> = (0..64)
            .map(|x| painter.tile_for(ivec2(x, 0), IVec2::ZERO, &[], 0))
            .collect();
        assert!(row.contains(&1) && row.contains(&2) && !row.contains(&0));
    }

    /// A project with a picture of 4 x 2 tiles, called `name`.
    fn project(name: &str) -> crate::project::Project {
        let root = crate::settings::folder().unwrap().join("painter").join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("assets/art")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"tiles\"\n").unwrap();
        for (file, light) in [("ground", 40), ("walls", 90)] {
            let mut picture = image::RgbaImage::new(64, 32);
            for (x, y, pixel) in picture.enumerate_pixels_mut() {
                let edge = x % 16 == 0 || y % 16 == 0;
                pixel.0 = [if edge { 255 } else { light + (x / 16 * 20) as u8 }, 60, 30, 255];
            }
            picture.save(root.join(format!("assets/art/{file}_16x16.png"))).unwrap();
        }
        crate::project::Project::open(&root, &eframe::egui::Context::default()).unwrap()
    }

    /// An empty map with the tiles of picture `art`.
    fn map_of(project: &crate::project::Project, name: &str, art: &str) -> Target {
        let (tiles, count) = start::tileset(project, art).unwrap();
        assert_eq!(count, 8);
        let file = project.file(name);
        let mut map = Map::new(ivec2(16, 16));
        assert_eq!(map.add_set(&file, &tiles, count), 1);
        crate::settings::write_file(&file, &map.text(false)).unwrap();
        let (name, at) = (name.to_string(), Vec2::ZERO);
        Target { id: 1, file, name, at }
    }

    fn tiles(target: &Target) -> Vec<(IVec2, u32)> {
        let map = maps::get(&target.file).unwrap();
        let mut list: Vec<_> = map.grids[&map.layers()[0].id].tiles().collect();
        list.sort_by_key(|(cell, _)| (cell.y, cell.x));
        list
    }

    #[test]
    fn an_area_is_moved_and_pasted_into_another_map_and_each_is_undone_in_one_step() {
        let project = project("areas");
        let one = map_of(&project, "maps/one.tmj", "art/ground_16x16.png");
        let two = map_of(&project, "maps/two.tmj", "art/walls_16x16.png");
        let mut doc = Document::new();
        let layer = maps::get(&one.file).unwrap().layers()[0].id;
        let cells = [(ivec2(0, 0), 3), (ivec2(1, 0), 4)];
        let (change, _) = painted(&maps::get(&one.file).unwrap(), &one.file, layer, cells);
        doc.edit("Paint", |tx| tx.map(change.unwrap()));

        let mut painter = Painter {
            chosen: cells.iter().map(|(cell, _)| *cell).collect(),
            ..Painter::default()
        };
        painter.move_chosen(&mut doc, &one, layer, [IVec2::ZERO, ivec2(1, 0)], false);
        assert_eq!(tiles(&one), [(ivec2(1, 0), 3), (ivec2(2, 0), 4)]);
        assert!(painter.copy(&one, layer));
        doc.undo();
        assert_eq!(tiles(&one), cells);

        // The other map gets the tileset, and other numbers for its tiles.
        assert!(painter.paste(&mut doc, &two));
        let map = maps::get(&two.file).unwrap();
        let sets = maps::sets(&map, &two.file);
        assert_eq!(sets.len(), 2);
        assert_eq!(painter.stamp.cells, [sets[1].first + 2, sets[1].first + 3]);
        drop(map);
        doc.undo();
        assert_eq!(maps::sets(&maps::get(&two.file).unwrap(), &two.file).len(), 1);
    }
    #[test]
    fn painted_ground_brings_its_borders_and_decorations_in_one_step() {
        use maps::terrain;
        use ponko::tilemap::{Decoration, Near, TerrainKind};
        let project = project("terrain");
        let target = map_of(&project, "maps/one.tmj", "art/ground_16x16.png");
        let sets = || maps::sets(&maps::get(&target.file).unwrap(), &target.file);
        // Tiles 0 to 3 say what is left and right; 5 is a flower.
        let marks = |id: u32| {
            let mut marks = ponko::tilemap::TerrainMarks {
                middle: 1,
                around: [0; 8],
            };
            (marks.around[2], marks.around[6]) = ((id & 1) as u8, (id >> 1) as u8);
            (id, marks)
        };
        let mut doc = Document::new();
        let made = sets()[0].change(|json| {
            let at = terrain::add(json, "Grass", TerrainKind::Edges);
            terrain::set_marks(json, at, &(0..4).map(marks).collect());
        });
        doc.edit("New Terrain", |tx| tx.map(made.unwrap()));
        assert_eq!(terrain::of(&sets()[0])[0].tiles, (0..4).map(marks).collect());
        let mut rule = Decoration {
            tiles: vec![(sets()[0].name(), 5)],
            chance: 1.0,
            ..Decoration::default()
        };
        rule.near[4] = Near::Is("Grass".into());
        doc.edit("New Decoration", |tx| {
            maps::decor::change(tx, &sets()[0], &target.file, &[rule])
        });

        let painter = Painter {
            terrain: Some(Ground {
                tileset: 0,
                set: 0,
                terrain: 1,
            }),
            ..Painter::default()
        };
        let map = maps::get(&target.file).unwrap();
        let layer = map.layers()[0].id;
        let cells: Vec<IVec2> = (0..3).map(|x| ivec2(x, 0)).collect();
        let list = painter.grounded(&map, &sets(), layer, &cells, false, false).unwrap();
        let list = list.into_iter().map(|(cell, gid, _)| (cell, gid));
        let (change, _) = painted(&map, &target.file, layer, list);
        drop(map);
        doc.edit("Paint Tiles", |tx| put(tx, change.unwrap()));
        assert_eq!(tiles(&target), [(cells[0], 2), (cells[1], 4), (cells[2], 3)]);
        let map = maps::get(&target.file).unwrap();
        let over = map.layers()[1].clone();
        assert_eq!(over.decorates, Some(layer));
        let mut flowers: Vec<_> = map.grids[&over.id].tiles().collect();
        flowers.sort_by_key(|(cell, _)| cell.x);
        assert_eq!(flowers, cells.iter().map(|cell| (*cell, 6)).collect::<Vec<_>>());
        drop(map);
        doc.undo();
        assert_eq!(tiles(&target), []);
        assert_eq!(maps::get(&target.file).unwrap().layers().len(), 1);
    }
}
