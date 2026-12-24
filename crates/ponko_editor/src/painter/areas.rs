//! What is done with selected cells: taken away, moved, copied and pasted,
//! also into other layers and maps.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use ponko::prelude::*;

use super::{Painter, Target, named, numbered, painted};
use crate::document::Document;
use crate::maps::cells::{self, Stamp};
use crate::maps::sets::Set;
use crate::maps::{self, Change, Map};

/// The cells from corner to corner.
pub fn between(a: IVec2, b: IVec2) -> impl Iterator<Item = IVec2> {
    let [lo, hi] = cells::corners(a, b);
    cells::area(lo, hi)
}

impl Painter {
    /// The tiles in the selected cells, and where the first of them is.
    pub fn chosen_tiles(&self, map: &Map, layer: u32) -> Option<(IVec2, Stamp)> {
        let grid = map.grids.get(&layer)?;
        let mut cells: Vec<_> = self.chosen.iter().map(|&cell| (cell, grid.get(cell))).collect();
        let first = cells.iter().map(|c| c.0).reduce(IVec2::min)?;
        let even = map.lay().even(first);
        if even != first {
            cells.push((even, 0));
        }
        Stamp::of(&cells).filter(|(_, stamp)| !stamp.is_empty())
    }

    pub fn copy(&mut self, target: &Target, layer: u32) -> bool {
        let Ok(map) = maps::get(&target.file) else { return false };
        let Some((_, stamp)) = self.chosen_tiles(&map, layer) else {
            return false;
        };
        self.clip = Some(named(&stamp, &maps::sets(&map, &target.file)));
        true
    }

    /// Empties the selected cells.
    pub fn clear_chosen(&self, doc: &mut Document, target: &Target, layer: u32) {
        let Ok(map) = maps::get(&target.file) else { return };
        let (change, _) = painted(&map, &target.file, layer, self.chosen.iter().map(|&cell| (cell, 0)));
        drop(map);
        if let Some(change) = change {
            doc.edit("Erase Tiles", |tx| super::put(tx, change));
        }
    }

    /// Takes in hand what was copied. The map gets the tilesets it lacks.
    pub fn paste(&mut self, doc: &mut Document, target: &Target) -> bool {
        let Some(clip) = self.clip.clone() else { return false };
        let sets = |map: &Map| maps::sets(map, &target.file);
        let Ok(map) = maps::get(&target.file) else { return false };
        let there: HashSet<Option<PathBuf>> = sets(&map).into_iter().map(|set| set.file).collect();
        let lacks: HashSet<&PathBuf> = clip.1.iter().filter_map(|tile| tile.1.as_ref()).collect();
        let lacks = lacks.into_iter().filter(|file| !there.contains(&Some((*file).clone())));
        let lacks: Vec<(PathBuf, u32)> = lacks.filter_map(|file| Some((file.clone(), count_of(file)?))).collect();
        if !lacks.is_empty() {
            let change = Change::map(&target.file, |map| {
                for (file, count) in &lacks {
                    map.add_set(&target.file, file, *count);
                }
            });
            drop(map);
            if let Some(change) = change {
                doc.edit("Add Tileset", |tx| tx.map(change));
            }
        }
        let Ok(map) = maps::get(&target.file) else { return false };
        let Some(stamp) = numbered(&clip, &sets(&map)) else {
            return false;
        };
        self.dice = false;
        self.take(stamp);
        true
    }

    /// Has the selected tiles, or a copy of them, lie as much further as it is
    /// from the first cell of `way` to the other.
    pub fn move_chosen(&mut self, doc: &mut Document, target: &Target, layer: u32, way: [IVec2; 2], copy: bool) {
        let Ok(map) = maps::get(&target.file) else { return };
        let Some(grid) = map.grids.get(&layer) else { return };
        let lay = map.lay();
        let mut new: HashMap<IVec2, u32> = HashMap::new();
        if !copy {
            new.extend(self.chosen.iter().map(|&cell| (cell, 0)));
        }
        let tiles = self.chosen.iter().map(|&cell| (lay.moved(cell, way), grid.get(cell)));
        new.extend(tiles.filter(|(_, gid)| *gid != 0));
        let (change, _) = painted(&map, &target.file, layer, new);
        drop(map);
        if let Some(change) = change {
            let label = if copy { "Copy Tiles" } else { "Move Tiles" };
            doc.edit(label, |tx| super::put(tx, change));
        }
        self.chosen = self.chosen.iter().map(|&cell| lay.moved(cell, way)).collect();
    }
}

/// How many tiles the tileset in `file` has.
fn count_of(file: &std::path::Path) -> Option<u32> {
    Some(Set::alone(file)?.count())
}
