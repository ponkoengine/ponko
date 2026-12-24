//! Decorations: tiles that come by themselves on a layer of their own, where
//! the terrains around a cell are as a rule says.

use glam::{IVec2, ivec2};
use serde_json::{Value, json};

use super::TerrainKind;
use super::terrain::{TerrainMarks, TerrainSet, chance};

/// What a [`Decoration`] asks of a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Near {
    /// It may be anything.
    #[default]
    Any,
    /// It is this terrain, all of it; `""` for no terrain at all.
    Is(String),
    /// It shows nothing of this terrain; `""` for some terrain, whichever.
    Not(String),
}

/// A rule of a tileset: one tile of a few comes on every so many cells,
/// where the cell and those around it are the right terrain. "A flower on
/// one in ten grass tiles, never beside water."
///
/// The editor makes them, on a page of its own below the terrains, and keeps
/// them in the tileset's file as the property
/// [`Decoration::PROPERTY`]. They are looked at from the first to the last,
/// and the first that says something about a cell has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decoration {
    /// What it is called.
    pub name: String,
    /// The tiles, of which one comes: the name of the tileset, and which.
    pub tiles: Vec<(String, u32)>,
    /// On how many of the cells that are right, from 0 to 1.
    pub chance: f32,
    /// What the cells have to be, row by row; the fifth is the one that gets
    /// the tile.
    pub near: [Near; 9],
}

/// The terrain set of the tile in a cell, and what is on the tile.
pub type Shown<'t> = Option<(&'t TerrainSet, TerrainMarks)>;

impl Decoration {
    /// The property of a tileset with its rules, as JSON in a text.
    pub const PROPERTY: &'static str = "decorations";

    /// The property of a tile layer that decorations are put on: the
    /// [`id`](super::Layer::id) of the layer whose terrains they are on.
    pub const ON: &'static str = "decorates";

    /// The rules of a tileset as Tiled's JSON has it.
    #[must_use]
    pub fn from_tiled(tileset: &Value) -> Vec<Self> {
        let list = tileset["properties"].as_array().into_iter().flatten();
        let own = list
            .filter(|p| p["name"] == Self::PROPERTY)
            .find_map(|p| p["value"].as_str());
        own.map(Self::from_text).unwrap_or_default()
    }

    /// Reads the value of [`PROPERTY`](Self::PROPERTY).
    #[must_use]
    pub fn from_text(text: &str) -> Vec<Self> {
        let list: Value = serde_json::from_str(text).unwrap_or_default();
        let read = |rule: &Value| {
            let tiles = rule["tiles"].as_array().into_iter().flatten().filter_map(|tile| {
                let id = u32::try_from(tile[1].as_u64()?).ok()?;
                Some((tile[0].as_str()?.to_string(), id))
            });
            Self {
                name: rule["name"].as_str().unwrap_or("").to_string(),
                tiles: tiles.collect(),
                chance: rule["chance"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32,
                near: std::array::from_fn(|i| {
                    let near = &rule["near"][i];
                    match (near["is"].as_str(), near["not"].as_str()) {
                        (Some(is), _) => Near::Is(is.to_string()),
                        (_, Some(not)) => Near::Not(not.to_string()),
                        _ => Near::Any,
                    }
                }),
            }
        };
        list.as_array().into_iter().flatten().map(read).collect()
    }

    /// The text for [`PROPERTY`](Self::PROPERTY).
    #[must_use]
    pub fn to_text(list: &[Self]) -> String {
        let near = |near: &Near| match near {
            Near::Any => json!({}),
            Near::Is(name) => json!({ "is": name }),
            Near::Not(name) => json!({ "not": name }),
        };
        let rules = list.iter().map(|rule| {
            json!({
                "name": rule.name,
                "tiles": rule.tiles.iter().map(|(set, id)| json!([set, id])).collect::<Vec<_>>(),
                "chance": (f64::from(rule.chance) * 1000.0).round() / 1000.0,
                "near": rule.near.iter().map(near).collect::<Vec<_>>(),
            })
        });
        Value::from_iter(rules).to_string()
    }

    /// The tile that `rules` put on `cell`; `at` says what a cell shows.
    /// The same cell always gets the same.
    pub fn pick<'r, 't>(
        rules: impl IntoIterator<Item = &'r Self>,
        cell: IVec2,
        at: impl Fn(IVec2) -> Shown<'t>,
    ) -> Option<&'r (String, u32)> {
        for (n, rule) in (1_i32..).zip(rules) {
            // Every rule throws dice of its own.
            let dice = |k: i32| chance(cell.wrapping_add(ivec2(n.wrapping_mul(7919), k.wrapping_mul(104_729))));
            if rule.tiles.is_empty() || dice(0) >= rule.chance {
                continue;
            }
            let right = rule.near.iter().enumerate().all(|(i, near)| {
                let by = ivec2(i as i32 % 3 - 1, i as i32 / 3 - 1);
                near.fits(|| at(cell + by))
            });
            if right {
                let which = (dice(1) * rule.tiles.len() as f32) as usize;
                return rule.tiles.get(which).or(rule.tiles.last());
            }
        }
        None
    }
}

impl Near {
    fn fits<'t>(&self, shown: impl FnOnce() -> Shown<'t>) -> bool {
        let (Self::Is(name) | Self::Not(name)) = self else {
            return true;
        };
        let is = matches!(self, Self::Is(_));
        let shown = shown();
        if name.is_empty() {
            return shown.is_none() == is;
        }
        let Some((set, marks)) = shown else { return !is };
        let Some(own) = set.terrain(name) else { return !is };
        let corners = || (1..8).step_by(2).map(|i| marks.around[i] == own);
        match (set.kind == TerrainKind::Corners, is) {
            (false, _) => (marks.middle == own) == is,
            (true, true) => corners().all(|own| own),
            (true, false) => !corners().any(|own| own),
        }
    }
}
