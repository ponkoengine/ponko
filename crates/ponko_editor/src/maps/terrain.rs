//! Terrain sets in the JSON of a tileset, as Tiled writes them: what is
//! marked on which tile.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use ponko::tilemap::{TerrainKind, TerrainMarks, TerrainSet};
use serde_json::{Value, json};

use super::set_property;
use super::sets::Set;

/// The colors of terrains that are called after what they look like.
const WORDS: &[(&str, &str)] = &[
    ("Green", "#3ddc5a"),
    ("Blue", "#3aa0ff"),
    ("Sand", "#ffb020"),
    ("Yellow", "#ffd52e"),
    ("Brown", "#ff8a3c"),
    ("Orange", "#ff7a1a"),
    ("Red", "#ff4d4d"),
    ("Purple", "#b06cff"),
    ("Grey", "#7fd6e8"),
    ("White", "#f05ad0"),
    ("Black", "#8f9bff"),
];

/// The colors of new terrains.
const COLORS: [&str; 8] = [
    "#57b84f", "#e2b144", "#3f8fe8", "#b765dd", "#e5644c", "#35bfae", "#9aa1ad", "#ea7cb4",
];

/// The kinds, with what they are called in a file and for people.
pub const KINDS: [(TerrainKind, &str, &str, &str); 3] = [
    (TerrainKind::Edges, "edge", "Sides", "Roads, fences and pipes: 16 tiles"),
    (
        TerrainKind::Corners,
        "corner",
        "Corners",
        "Grounds that blend: 16 tiles for two of them",
    ),
    (
        TerrainKind::Both,
        "mixed",
        "Sides and Corners",
        "Ground and walls with a border: 47 tiles",
    ),
];

type Read = (Arc<Value>, Rc<Vec<TerrainSet>>);

/// The terrain sets of `set`, read once for each state it has.
pub fn of(set: &Set) -> Rc<Vec<TerrainSet>> {
    thread_local! {
        static READ: RefCell<Vec<Read>> = const { RefCell::new(Vec::new()) };
    }
    READ.with_borrow_mut(|read| {
        if let Some(at) = read.iter().position(|(json, _)| Arc::ptr_eq(json, &set.json)) {
            return read[at].1.clone();
        }
        let sets = Rc::new(TerrainSet::from_tiled(&set.json));
        if read.len() >= 16 {
            read.remove(0);
        }
        read.push((set.json.clone(), sets.clone()));
        sets
    })
}

fn list<'v>(of: &'v mut Value, key: &str) -> &'v mut Vec<Value> {
    if !of[key].is_array() {
        of[key] = json!([]);
    }
    match &mut of[key] {
        Value::Array(list) => list,
        _ => unreachable!("invariant: it was made one above"),
    }
}

/// Adds a set with one terrain; its place in the list.
pub fn add(tileset: &mut Value, name: &str, kind: TerrainKind) -> usize {
    let sets = list(tileset, "wangsets");
    let kind = KINDS.iter().find(|k| k.0 == kind).map_or("mixed", |k| k.1);
    sets.push(json!({ "name": name, "type": kind, "tile": -1, "colors": [], "wangtiles": [] }));
    let at = sets.len() - 1;
    add_terrain(tileset, at, name);
    at
}

/// Adds a terrain to set `set`; its number, counted from 1.
pub fn add_terrain(tileset: &mut Value, set: usize, name: &str) -> u8 {
    let colors = list(&mut tileset["wangsets"][set], "colors");
    // One that goes with a name like "Sand", else the next that is free.
    let named = |word: &&(&str, &str)| name.starts_with(word.0);
    let free = |color: &&&str| colors.iter().all(|other| other["color"] != **color);
    let color = WORDS.iter().find(named).map(|word| word.1).filter(|color| free(&color));
    let color = color.or_else(|| COLORS.iter().find(free).copied()).unwrap_or(COLORS[0]);
    colors.push(json!({ "name": name, "color": color, "probability": 1, "tile": -1 }));
    colors.len().min(254) as u8
}

/// A free name like `name`.
pub fn free_name(sets: &[TerrainSet], name: &str) -> String {
    let taken = |name: &str| sets.iter().any(|set| set.terrain(name).is_some());
    if !taken(name) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name} {n}"))
        .find(|name| !taken(name))
        .unwrap_or_default()
}

pub fn rename(tileset: &mut Value, set: usize, terrain: u8, name: &str) {
    let of = &mut tileset["wangsets"][set];
    let alone = of["colors"].as_array().is_some_and(|colors| colors.len() == 1);
    of["colors"][usize::from(terrain) - 1]["name"] = json!(name);
    if alone {
        of["name"] = json!(name);
    }
}

/// Takes a terrain out, with the set if it was the last one.
pub fn remove(tileset: &mut Value, set: usize, terrain: u8) {
    let sets = list(tileset, "wangsets");
    if set >= sets.len() {
        return;
    }
    let read = TerrainSet::from_tiled(&json!({ "wangsets": [sets[set]] })).remove(0);
    let colors = list(&mut sets[set], "colors");
    if usize::from(terrain) <= colors.len() {
        colors.remove(usize::from(terrain) - 1);
    }
    if !colors.is_empty() {
        let less = |mark: u8| match mark.cmp(&terrain) {
            std::cmp::Ordering::Less => mark,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => mark - 1,
        };
        let marks = read.tiles.into_iter().map(|(id, marks)| {
            let (middle, around) = (less(marks.middle), marks.around.map(less));
            (id, TerrainMarks { middle, around })
        });
        write(&mut sets[set], &marks.collect());
        return;
    }
    sets.remove(set);
    if sets.is_empty()
        && let Some(tileset) = tileset.as_object_mut()
    {
        tileset.remove("wangsets");
    }
}

pub fn set_kind(tileset: &mut Value, set: usize, kind: TerrainKind) {
    let marks = marks(tileset, set);
    let of = &mut tileset["wangsets"][set];
    of["type"] = json!(KINDS.iter().find(|k| k.0 == kind).map_or("mixed", |k| k.1));
    write(of, &marks);
}

pub fn set_edge(tileset: &mut Value, set: usize, goes_on: bool) {
    let value = (!goes_on).then_some(Value::Bool(true));
    set_property(&mut tileset["wangsets"][set], "edge_is_empty", value);
}

/// What is marked in set `set`.
pub fn marks(tileset: &Value, set: usize) -> BTreeMap<u32, TerrainMarks> {
    let mut sets = TerrainSet::from_tiled(&json!({ "wangsets": [tileset["wangsets"][set]] }));
    sets.remove(0).tiles
}

/// Has set `set` have just these marks, and its terrains a tile each that
/// stands for them.
pub fn set_marks(tileset: &mut Value, set: usize, marks: &BTreeMap<u32, TerrainMarks>) {
    write(&mut tileset["wangsets"][set], marks);
}

fn write(set: &mut Value, marks: &BTreeMap<u32, TerrainMarks>) {
    let kind = set["type"].as_str().unwrap_or("");
    let kind = KINDS.iter().find(|k| k.1 == kind).map_or(TerrainKind::Both, |k| k.0);
    let mut middles = String::new();
    let mut tiles = Vec::new();
    for (id, marks) in marks {
        if marks.around != [0; 8] {
            tiles.push(json!({ "tileid": id, "wangid": marks.around }));
        }
        // Tiled has no word for it, but keeps properties.
        if kind.middle(&marks.around) != marks.middle && kind != TerrainKind::Corners {
            let space = if middles.is_empty() { "" } else { " " };
            middles += &format!("{space}{id}={}", marks.middle);
        }
    }
    set["wangtiles"] = Value::Array(tiles);
    set_property(set, TerrainSet::MIDDLES, (!middles.is_empty()).then(|| json!(middles)));
    for (at, color) in list(set, "colors").iter_mut().enumerate() {
        let own = at as u8 + 1;
        let whole = |marks: &TerrainMarks| {
            let around = marks.around.iter().filter(|&&mark| mark == own).count();
            (around > 0 || marks.middle == own).then_some(around * 2 + usize::from(marks.middle == own))
        };
        // The first of those with the most of it.
        let best = marks
            .iter()
            .filter_map(|(id, marks)| Some((whole(marks)?, std::cmp::Reverse(*id))));
        color["tile"] = best.max().map_or(json!(-1), |(_, id)| json!(id.0));
    }
}

/// What a tile with `marks` is, in words: for one that is missing.
pub fn named(set: &TerrainSet, marks: &TerrainMarks) -> String {
    const PLACES: [&str; 8] = [
        "up",
        "up right",
        "right",
        "down right",
        "down",
        "down left",
        "left",
        "up left",
    ];
    let name = |mark: u8| match usize::from(mark).checked_sub(1).and_then(|at| set.terrains.get(at)) {
        Some(terrain) => terrain.name.clone(),
        None => "nothing".into(),
    };
    let places = |own: &dyn Fn(usize) -> bool| {
        let list: Vec<&str> = (0..8).filter(|&i| own(i)).map(|i| PLACES[i]).collect();
        match list.split_last() {
            Some((last, [])) => (*last).to_string(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        }
    };
    if set.kind == TerrainKind::Corners {
        let first = marks.around[7];
        let corner = |i: usize| i % 2 == 1;
        let Some(other) = [1, 3, 5]
            .map(|i| marks.around[i])
            .into_iter()
            .find(|&mark| mark != first)
        else {
            return format!("{} in all corners", name(first));
        };
        // The one that is in fewer corners is said.
        let count = (1..8).step_by(2).filter(|&i| marks.around[i] == first).count();
        let (few, many) = if count <= 2 { (first, other) } else { (other, first) };
        let at = places(&|i| corner(i) && marks.around[i] == few);
        return format!("{} {at}, else {}", name(few), name(many));
    }
    let own = marks.middle;
    let ends = |i: usize| i.is_multiple_of(2) && marks.around[i] != own;
    let corner = |i: usize| i % 2 == 1 && marks.around[i] != own && marks.around[i] != u8::MAX;
    let borders = (0..8).filter(|&i| ends(i)).count();
    let mut text = match borders {
        0 => format!("{} without a border", name(own)),
        4 => format!("{} alone", name(own)),
        _ => format!("{} with a border {}", name(own), places(&ends)),
    };
    if (0..8).any(corner) {
        text = format!("{text}, and an inner corner {}", places(&corner)).replace(" without a border, and", " with");
    }
    let other = (0..8)
        .filter(|&i| ends(i) || corner(i))
        .map(|i| marks.around[i])
        .find(|&mark| mark != 0);
    if let Some(other) = other {
        text += &format!(", to {}", name(other));
    }
    text
}

/// Orders of tiles that many pictures have, for as many tiles.
pub fn usual(count: usize) -> Vec<(&'static str, TerrainKind, Vec<TerrainMarks>)> {
    let sides = |mask: u8| std::array::from_fn(|i| if i % 2 == 0 { mask >> (i / 2) & 1 } else { 0 });
    let both = |mask: u8| std::array::from_fn(|i| mask >> i & 1);
    let marks = |around: [u8; 8]| TerrainMarks { middle: 1, around };
    match count {
        16 => {
            // A box of nine, then a pillar beside it, a wall under it and a
            // single one.
            let end = [4, 5, 1, 0];
            let side = [2, 10, 8, 0];
            let boxed = (0..16).map(|i| marks(sides(end[i / 4] | side[i % 4])));
            let corners = |mask: u8| {
                let around = std::array::from_fn(|i| if i % 2 == 1 { mask >> (i / 2) & 1 } else { 0 });
                TerrainMarks {
                    middle: u8::from(mask != 0),
                    around,
                }
            };
            vec![
                ("A Box, a Pillar and a Wall", TerrainKind::Edges, boxed.collect()),
                (
                    "By Number, Up 1, Right 2, Down 4, Left 8",
                    TerrainKind::Edges,
                    (0..16).map(|mask| marks(sides(mask))).collect(),
                ),
                (
                    "By Number, Corners from Up Right On",
                    TerrainKind::Corners,
                    (0..16).map(corners).collect(),
                ),
            ]
        }
        47 | 48 => vec![(
            "By Number, from Up On to the Right",
            TerrainKind::Both,
            ponko::tilemap::AutoTile::BLOB_MASKS
                .iter()
                .map(|mask| marks(both(*mask)))
                .collect(),
        )],
        _ => Vec::new(),
    }
}
