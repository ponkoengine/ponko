//! Decorations: the rules of tilesets that put flowers on grass, and the
//! layer they go on.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use glam::IVec2;
use ponko::tilemap::{Decoration, TerrainMarks, TerrainSet};
use serde_json::{Value, json};

use super::sets::Set;
use super::{Change, Kind, Map, cells, property, set_property, terrain};
use crate::document::Tx;
use crate::painter::stage_flips;

/// The rules in a tileset.
pub fn rules(set: &Set) -> Vec<Decoration> {
    Decoration::from_tiled(&set.json)
}

pub fn set_rules(tileset: &mut Value, rules: &[Decoration]) {
    let text = (!rules.is_empty()).then(|| Value::String(Decoration::to_text(rules)));
    set_property(tileset, Decoration::PROPERTY, text);
}

/// The layers that decorations are put on, each with the one they are on.
fn layers_for(list: &Value, out: &mut Vec<(u32, u32)>) {
    for layer in list.as_array().into_iter().flatten() {
        let on = property(layer, Decoration::ON).and_then(Value::as_u64);
        if let (Some(on), Some(id)) = (on, layer["id"].as_u64()) {
            out.push((id as u32, on as u32));
        }
        layers_for(&layer["layers"], out);
    }
}

/// Puts what belongs there on the decorations of layer `layer` around
/// `cells`, as a part of the step `tx`. The layer for them
/// comes with the first one.
pub fn refresh(tx: &mut Tx, file: &Path, layer: u32, cells: &[IVec2]) {
    refresh_all(tx, file, layer, Some(cells), &[]);
}

fn refresh_all(tx: &mut Tx, file: &Path, layer: u32, cells: Option<&[IVec2]>, old: &[(String, u32)]) {
    for _ in 0..2 {
        let Ok(map) = super::get(file) else { return };
        let mut there = Vec::new();
        layers_for(&map.head["layers"], &mut there);
        if there.iter().any(|(id, _)| *id == layer) {
            return;
        }
        let to = there.iter().find(|(_, on)| *on == layer).map(|(id, _)| *id);
        let sets = super::sets(&map, file);
        let list = wanted(&map, &sets, layer, to, cells, old);
        if list.is_empty() {
            return;
        }
        if let Some(to) = to {
            tx.map(Change::Cells {
                map: file.to_path_buf(),
                layer: to,
                cells: list,
            });
            return;
        }
        drop(map);
        let made = Change::map(file, |map| {
            let id = map.add_layer("Decoration", Some(layer));
            if let Some(new) = map.layer_mut(id) {
                set_property(new, Decoration::ON, Some(json!(layer)));
            }
        });
        let Some(made) = made else { return };
        tx.map(made);
    }
}

/// The cells of layer `to` that change, and what they were and are. Without
/// such a layer, those it would begin with.
fn wanted(
    map: &Map,
    sets: &[Set],
    layer: u32,
    to: Option<u32>,
    around: Option<&[IVec2]>,
    old: &[(String, u32)],
) -> Vec<(IVec2, u32, u32)> {
    let rules: Vec<Decoration> = sets.iter().flat_map(rules).collect();
    let (Some(grid), here) = (map.grids.get(&layer), to.and_then(|to| map.grids.get(&to))) else {
        return Vec::new();
    };
    if rules.is_empty() && here.is_none() {
        return Vec::new();
    }
    let names: HashMap<String, u32> = sets.iter().map(|set| (set.name(), set.first)).collect();
    let numbered = |tile: &(String, u32)| Some(names.get(&tile.0)? + tile.1);
    let known: HashSet<u32> = rules
        .iter()
        .flat_map(|rule| &rule.tiles)
        .chain(old)
        .filter_map(numbered)
        .collect();
    let terrains: Vec<_> = sets.iter().map(terrain::of).collect();
    let mut shows: HashMap<u32, Option<(&TerrainSet, TerrainMarks)>> = HashMap::new();
    let near = TerrainMarks::PLACES.into_iter().chain([IVec2::ZERO]);
    let cells: HashSet<IVec2> = match around {
        Some(cells) => cells
            .iter()
            .flat_map(|cell| near.clone().map(move |by| *cell + by))
            .collect(),
        None => cells::area(grid.origin - 1, grid.origin + grid.size).collect(),
    };
    // What each tile is, once.
    for y in grid.origin.y..grid.origin.y + grid.size.y {
        if around.is_some() {
            break;
        }
        for x in grid.origin.x..grid.origin.x + grid.size.x {
            shows.entry(grid.get(IVec2::new(x, y))).or_default();
        }
    }
    for cell in around.iter().flat_map(|_| &cells) {
        for by in near.clone() {
            shows.entry(grid.get(*cell + by)).or_default();
        }
    }
    for (gid, shown) in &mut shows {
        let Some(at) = sets.iter().position(|set| set.has(*gid)) else {
            continue;
        };
        let id = cells::tile(*gid) - sets[at].first;
        let mut own = terrains[at].iter();
        *shown = own.find_map(|set| Some((set, set.tiles.get(&id)?.flipped(stage_flips(*gid)))));
    }
    let ends = !map.is_infinite();
    let mut out = Vec::new();
    for cell in cells {
        if ends && !grid.contains(cell) {
            continue;
        }
        let was = here.map_or(0, |here| here.get(cell));
        // What was put there by hand stays.
        if was != 0 && !known.contains(&was) {
            continue;
        }
        let shown = |at: IVec2| shows.get(&grid.get(at)).copied().flatten();
        let now = Decoration::pick(&rules, cell, shown).and_then(numbered).unwrap_or(0);
        if was != now {
            out.push((cell, was, now));
        }
    }
    out.sort_unstable_by_key(|(cell, ..)| (cell.y, cell.x));
    out
}

/// Changes the rules of `set`, and what they put on the map in `file`.
pub fn change(tx: &mut Tx, set: &Set, file: &Path, new: &[Decoration]) {
    let Some(change) = set.change(|json| set_rules(json, new)) else {
        return;
    };
    // What a rule put there that is no more goes too.
    let old: Vec<(String, u32)> = rules(set).into_iter().flat_map(|rule| rule.tiles).collect();
    tx.map(change);
    let Ok(map) = super::get(file) else { return };
    let layers = map.layers();
    drop(map);
    for layer in layers.into_iter().filter(|layer| layer.kind == Kind::Tiles) {
        refresh_all(tx, file, layer.id, None, &old);
    }
}
