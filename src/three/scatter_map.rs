//! [`ScatterMap`]: what a scatter file says, as data. How dense its pieces
//! are where, and the rules by which they find their places. Which pieces
//! there are follows from that alone, so nothing is kept per tree.
//!
//! The land is divided into patches of 4 x 4 painted points. Every patch has
//! the same endless list of places in every game, and the density says how
//! many of the first ones have a piece: with more of them the others stay
//! where they are.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{IVec2, Quat, Vec2, Vec3, ivec2, vec2};
use ponko_base::same_maths::{atan2, sin_cos};
use serde::{Deserialize, Serialize};

use super::terrain_file::decode_grey16;
use super::terrain_map::{encode_grey8, encode_grey16_wide};
use crate::error::{Error, ErrorKind};

/// The format name a scatter file has.
pub(crate) const SCATTER_FORMAT: &str = "ponko-scatter";
/// Painted points along a side of a square.
pub(crate) const SQUARE: i32 = 32;
/// Painted points along a side of a patch.
pub(crate) const PATCH: i32 = 4;
/// The most pieces of one patch.
const MOST: i32 = 512;
/// The most pieces of one scatter: more would take all of the memory.
pub(crate) const MOST_OF_ALL: u64 = 4_000_000;
/// How wide a painted point can be.
const WIDE: std::ops::RangeInclusive<f32> = 0.1..=100.0;
/// How far from the entity a piece can be put.
const FAR: f32 = 1e6;
/// The largest density picture, in squares along a side.
const WIDEST: i32 = 512;

/// One kind of piece in a [`ScatterMap`]: what it looks like and how often
/// it comes.
///
/// ```
/// use ponko::terrain::ScatterItem;
/// let birch = ScatterItem::new("prefabs/birch.json").with_weight(0.3);
/// assert_eq!(birch.weight, 0.3);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ScatterItem {
    /// A prefab or a model, an asset name. Of a prefab its models are drawn
    /// and its colliders are solid; nothing else in it comes to life.
    pub piece: String,
    /// How often it comes beside the others. Default 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub weight: f32,
}

fn one() -> f32 {
    1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde asks for a reference
fn is_one(v: &f32) -> bool {
    *v == 1.0
}

impl ScatterItem {
    /// `piece`, a prefab or a model, with weight 1.
    #[must_use]
    pub fn new(piece: impl Into<String>) -> Self {
        Self {
            piece: piece.into(),
            weight: 1.0,
        }
    }

    with_fields! {
        /// Sets [`weight`](Self::weight).
        weight: f32 => with_weight;
    }
}

/// By which rules the pieces of a [`ScatterMap`] find their places. Fields a
/// file leaves out are as in [`Default`].
///
/// ```
/// use ponko::terrain::ScatterRules;
/// let mut forest = ScatterRules::default();
/// forest.per_100_m2 = 6.0;
/// forest.min_distance = 2.5;
/// forest.only_on = vec!["grass".into()];
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
#[non_exhaustive]
pub struct ScatterRules {
    /// How many pieces there are on 100 square metres where it is painted
    /// fully. Default 5.
    pub per_100_m2: f32,
    /// How far apart the pieces are at least. Default 2.
    pub min_distance: f32,
    /// The smallest and the largest size. Default 0.8 to 1.2.
    pub scale: [f32; 2],
    /// How far they are turned at random, in degrees. Default 360.
    pub turn: f32,
    /// How much they lean with the ground: 0 upright as trees (the default),
    /// 1 as steep as the ground, as stones.
    pub lean_with_ground: f32,
    /// How deep they are in the ground. Default 0.
    pub sink: f32,
    /// How steep the ground is there, from and to, in degrees. Default 0 to 45.
    pub slope: [f32; 2],
    /// Only from this height up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f32>,
    /// Only up to this height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_height: Option<f32>,
    /// Only on terrain of these surfaces, such as `"grass"`: what a
    /// [`TerrainLayer`](crate::terrain::TerrainLayer) is made of. Empty:
    /// on all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_on: Vec<String>,
    /// How far they stay from the middle of a [`Path`](crate::path::Path) on
    /// the ground and from the edge of a [road](crate::roads). Default 1.5;
    /// below 0 they don't care.
    pub beside_paths: f32,
    /// How far away they are still drawn; everywhere if left out. For grass
    /// and pebbles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<f32>,
    /// Whether they throw shadows. Default yes.
    pub shadows: bool,
}

impl Default for ScatterRules {
    fn default() -> Self {
        Self {
            per_100_m2: 5.0,
            min_distance: 2.0,
            scale: [0.8, 1.2],
            turn: 360.0,
            lean_with_ground: 0.0,
            sink: 0.0,
            slope: [0.0, 45.0],
            min_height: None,
            max_height: None,
            only_on: Vec::new(),
            beside_paths: 1.5,
            distance: None,
            shadows: true,
        }
    }
}

/// Which piece of a scatter it is. It stays the same whatever else changes,
/// so a save can name a felled tree by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScatterId(pub [i32; 3]);

impl ScatterId {
    /// The one put there by hand with number `n`, a [`ScatterPlaced::id`].
    pub(crate) fn by_hand(n: u32) -> Self {
        Self([n as i32, 0, -1])
    }

    /// The [`ScatterPlaced::id`] of a piece that was put by hand.
    #[must_use]
    pub fn placed(self) -> Option<u32> {
        (self.0[2] < 0).then_some(self.0[0] as u32)
    }
}

/// A piece of a [`ScatterMap`] that somebody put where it is: no rule moves
/// it or takes it away.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ScatterPlaced {
    /// Its number among those put by hand, which stays the same.
    pub id: u32,
    /// Which of the [`items`](ScatterMap::items).
    pub item: usize,
    /// Where it is, counted from the entity: x and z, and `y` as how high
    /// over the ground there.
    pub position: Vec3,
    /// How it is turned.
    #[serde(default)]
    pub rotation: Quat,
    /// How large it is.
    #[serde(default = "one")]
    pub scale: f32,
}

/// A piece: where it is, counted from the scatter's entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    pub id: ScatterId,
    pub item: usize,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
}

/// What a square was painted with.
#[derive(Clone, PartialEq)]
struct Square {
    density: [u8; (SQUARE * SQUARE) as usize],
    /// The heights of the models it was painted on, NaN where it is terrain.
    models: Option<Box<[f32; (SQUARE * SQUARE) as usize]>>,
}

impl Square {
    const EMPTY: Self = Self {
        density: [0; (SQUARE * SQUARE) as usize],
        models: None,
    };

    fn is_empty(&self) -> bool {
        self.density.iter().all(|d| *d == 0)
    }
}

impl std::fmt::Debug for Square {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Square")
    }
}

/// What a scatter file says: how dense its pieces are where, what they are,
/// and by which rules they find their places. A copy costs next to nothing:
/// copies share what they have in common.
///
/// Places count from the entity with the
/// [`ScatterFile`](crate::terrain::ScatterFile). A painted point is
/// [`every`](Self::every) wide, 1 metre if nothing says otherwise.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::terrain::{ScatterItem, ScatterMap};
/// let mut forest = ScatterMap::new([ScatterItem::new("models/pine.glb")]);
/// // Trees within 20 m, fewer towards the edge.
/// for (x, z) in (-20..20).flat_map(|z| (-20..20).map(move |x| (x, z))) {
///     let away = vec2(x as f32, z as f32).length() / 20.0;
///     forest.set_density(ivec2(x, z), (255.0 * (1.0 - away).clamp(0.0, 1.0)) as u8);
/// }
/// assert_eq!(forest.density(IVec2::ZERO), 255);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterMap {
    /// What there is.
    pub items: Vec<ScatterItem>,
    /// Where it can be.
    pub rules: ScatterRules,
    /// Which of all forests it is.
    pub seed: u32,
    /// Those that somebody put where they are.
    pub placed: Vec<ScatterPlaced>,
    /// The places that stay empty because somebody took the piece away.
    pub removed: BTreeSet<ScatterId>,
    every: f32,
    squares: BTreeMap<(i32, i32), Arc<Square>>,
}

#[derive(Deserialize)]
struct ScatterJson {
    format: String,
    #[serde(default = "version")]
    version: u32,
    items: Vec<ScatterItem>,
    #[serde(flatten)]
    rules: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize)]
struct ScatterOut<'a> {
    format: &'a str,
    version: u32,
    seed: u32,
    items: &'a [ScatterItem],
    #[serde(flatten)]
    rules: &'a ScatterRules,
    #[serde(skip_serializing_if = "Option::is_none")]
    painted: Option<Painted>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    placed: &'a [ScatterPlaced],
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    removed: &'a BTreeSet<ScatterId>,
}

fn version() -> u32 {
    1
}

/// The part of the file that says where it is painted.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Painted {
    /// How dense it is, a grey picture.
    density: String,
    /// The first painted point of the picture.
    from: [i32; 2],
    #[serde(default = "one", skip_serializing_if = "is_one")]
    every: f32,
    /// The heights of the models it was painted on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    models: Option<OnModels>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnModels {
    /// Black where there is no model, and from there `low` to `high`.
    heights: String,
    low: f32,
    high: f32,
}

/// Mixes `v` well: the same everywhere.
fn hash(v: [u32; 4]) -> u32 {
    let mut h = 0x9E37_79B9u32;
    for v in v {
        h = (h ^ v).wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        h = h.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
    }
    h
}

/// 0 to 1, without 1.
fn part(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// What the ground is like at a place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub height: f32,
    pub normal: Vec3,
    /// Whether it is of a surface the rules ask for.
    pub allowed: bool,
}

struct Candidate {
    id: ScatterId,
    at: Vec2,
    /// The lower one stays where two are too close.
    rank: (i32, u32),
    spot: Spot,
}

impl ScatterMap {
    /// Nothing painted yet, for pieces like `items`.
    #[must_use]
    pub fn new(items: impl IntoIterator<Item = ScatterItem>) -> Self {
        Self {
            items: items.into_iter().collect(),
            rules: ScatterRules::default(),
            seed: 1,
            placed: Vec::new(),
            removed: BTreeSet::new(),
            every: 1.0,
            squares: BTreeMap::new(),
        }
    }

    /// The same, painted in points `every` world units wide.
    ///
    /// # Panics
    /// If `every` isn't from 0.1 to 100.
    #[must_use]
    pub fn with_every(mut self, every: f32) -> Self {
        assert!(
            WIDE.contains(&every),
            "a scatter's points are from 0.1 to 100 wide (got {every})"
        );
        self.every = every;
        self
    }

    /// How wide a painted point is, in world units.
    #[must_use]
    pub fn every(&self) -> f32 {
        self.every
    }

    /// How dense it is at painted point `at`, 0 to 255. The point's middle
    /// is half a point further.
    #[must_use]
    pub fn density(&self, at: IVec2) -> u8 {
        let (square, i) = place(at);
        self.squares.get(&square).map_or(0, |s| s.density[i])
    }

    /// Paints point `at` as dense as `density`.
    pub fn set_density(&mut self, at: IVec2, density: u8) {
        let (square, i) = place(at);
        if self.density(at) == density {
            return;
        }
        let there = self.squares.entry(square).or_insert_with(|| Arc::new(Square::EMPTY));
        Arc::make_mut(there).density[i] = density;
        if density == 0 && there.is_empty() {
            self.squares.remove(&square);
        }
    }

    /// The height of the model that point `at` was painted on, if it was one
    /// and not terrain.
    #[must_use]
    pub fn model_height(&self, at: IVec2) -> Option<f32> {
        let (square, i) = place(at);
        let models = self.squares.get(&square)?.models.as_ref()?;
        Some(models[i]).filter(|h| !h.is_nan())
    }

    /// Has the pieces at painted point `at` stand on a model at `height`
    /// (counted from the entity), or on the terrain with `None`. Does nothing
    /// where nothing is painted.
    pub fn set_model_height(&mut self, at: IVec2, height: Option<f32>) {
        let (square, i) = place(at);
        if self.model_height(at) == height {
            return;
        }
        let Some(there) = self.squares.get_mut(&square) else {
            return;
        };
        let there = Arc::make_mut(there);
        let all = there
            .models
            .get_or_insert_with(|| Box::new([f32::NAN; (SQUARE * SQUARE) as usize]));
        all[i] = height.unwrap_or(f32::NAN);
        if all.iter().all(|h| h.is_nan()) {
            there.models = None;
        }
    }

    /// Whether nothing is painted and nothing put by hand.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.squares.is_empty() && self.placed.is_empty()
    }

    /// The painted points around everything painted, the last one not in it.
    #[must_use]
    pub fn painted(&self) -> Option<(IVec2, IVec2)> {
        let first = self.squares.keys().next()?;
        let (mut low, mut high) = (ivec2(first.0, first.1), ivec2(first.0, first.1));
        for &(x, z) in self.squares.keys() {
            low = low.min(ivec2(x, z));
            high = high.max(ivec2(x, z));
        }
        Some((low * SQUARE, (high + 1) * SQUARE))
    }

    /// Puts a piece like item `item` at `position` by hand (its `y` over the
    /// ground), and gives its number.
    pub fn place(&mut self, item: usize, position: Vec3, rotation: Quat, scale: f32) -> u32 {
        let id = self.placed.iter().map(|p| p.id + 1).max().unwrap_or(0);
        self.placed.push(ScatterPlaced {
            id,
            item,
            position,
            rotation,
            scale,
        });
        id
    }

    /// Takes piece `id` away: one that was put by hand, or one that the
    /// rules put there, whose place stays empty from now on.
    pub fn take_away(&mut self, id: ScatterId) {
        match id.placed() {
            Some(n) => self.placed.retain(|p| p.id != n),
            None => drop(self.removed.insert(id)),
        }
    }

    /// Has no more of the pieces like item `item`; those put by hand go too.
    ///
    /// # Panics
    /// If there is no such item.
    pub fn remove_item(&mut self, item: usize) -> ScatterItem {
        self.placed.retain(|p| p.item != item);
        for p in &mut self.placed {
            p.item -= usize::from(p.item > item);
        }
        self.items.remove(item)
    }

    /// Reads the scatter file `path` from its `text`; `read` gives the bytes
    /// of the pictures it names, which are beside it.
    ///
    /// # Errors
    /// [`Decode`](ErrorKind::Decode) says what is wrong with it, and what
    /// `read` says of a picture that doesn't come.
    pub fn read(path: &str, text: &str, read: &mut dyn FnMut(&str) -> Result<Vec<u8>, Error>) -> Result<Self, Error> {
        let bad = |what: String| Error::new(ErrorKind::Decode, format!("scatter file \"{path}\": {what}"));
        let json: ScatterJson = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        if json.format != SCATTER_FORMAT {
            return Err(bad(format!(
                "\"format\" must be \"{SCATTER_FORMAT}\" (got \"{}\")",
                json.format
            )));
        }
        if json.version != 1 {
            return Err(bad(format!(
                "its version {} is newer than this engine reads (1)",
                json.version
            )));
        }
        let mut rest = json.rules;
        let mut out = Self::new(json.items);
        let mut take = |name: &str| rest.remove(name);
        let as_bad = |name: &str, e: serde_json::Error| bad(format!("\"{name}\": {e}"));
        if let Some(seed) = take("seed") {
            out.seed = ponko_base::floats::read(&seed).map_err(|e| as_bad("seed", e))?;
        }
        if let Some(placed) = take("placed") {
            out.placed = ponko_base::floats::read(&placed).map_err(|e| as_bad("placed", e))?;
        }
        if let Some(removed) = take("removed") {
            out.removed = ponko_base::floats::read(&removed).map_err(|e| as_bad("removed", e))?;
        }
        let painted: Option<Painted> = take("painted")
            .map(|painted| ponko_base::floats::read(&painted))
            .transpose()
            .map_err(|e| as_bad("painted", e))?;
        out.rules = ponko_base::floats::read(&serde_json::Value::Object(rest)).map_err(|e| bad(e.to_string()))?;
        out.check().map_err(bad)?;
        let Some(painted) = painted else { return Ok(out) };
        if !WIDE.contains(&painted.every) {
            return Err(bad(format!("\"every\" goes from 0.1 to 100 (got {})", painted.every)));
        }
        out.every = painted.every;
        let from = IVec2::from(painted.from);
        if from.abs().max_element() > 1 << 24 {
            return Err(bad(format!("\"from\" is too far away (got {from})")));
        }
        let mut picture = |name: &str| -> Result<(IVec2, Vec<u16>), Error> {
            let bytes = read(&crate::tilemap::resolve_relative_asset(path, name))?;
            let (w, h, all) = decode_grey16(&bytes).map_err(|e| bad(format!("\"{name}\": {e}")))?;
            let most = (WIDEST * SQUARE) as u32;
            if w > most || h > most {
                return Err(bad(format!("\"{name}\" is too large ({w} x {h}, at most {most})")));
            }
            Ok((ivec2(w as i32, h as i32), all))
        };
        let (size, density) = picture(&painted.density)?;
        let points = |size: IVec2| (0..size.y).flat_map(move |z| (0..size.x).map(move |x| ivec2(x, z)));
        for (at, d) in points(size).zip(&density) {
            if *d >= 257 {
                out.set_density(from + at, (d / 257) as u8);
            }
        }
        if let Some(models) = painted.models {
            let (there, heights) = picture(&models.heights)?;
            if there != size || !(models.high >= models.low && (models.high - models.low).is_finite()) {
                return Err(bad(format!(
                    "\"{}\" must be as large as \"{}\", with \"high\" from \"low\" up",
                    models.heights, painted.density
                )));
            }
            for (at, h) in points(size).zip(&heights) {
                if *h > 0 {
                    let part = f32::from(*h - 1) / 65534.0;
                    out.set_model_height(from + at, Some(models.low + (models.high - models.low) * part));
                }
            }
        }
        Ok(out)
    }

    fn check(&self) -> Result<(), String> {
        let r = &self.rules;
        let good = |v: f32| v.is_finite() && v >= 0.0;
        if !good(r.per_100_m2) || !good(r.min_distance) {
            return Err("\"per_100_m2\" and \"min_distance\" can't be below 0".into());
        }
        if !(r.scale[0] > 0.0 && r.scale[1] >= r.scale[0] && r.scale[1].is_finite()) {
            return Err(format!(
                "\"scale\" goes from a size above 0 to one at least as large (got {:?})",
                r.scale
            ));
        }
        if let Some(bad) = self.items.iter().find(|i| !good(i.weight)) {
            return Err(format!(
                "\"{}\": \"weight\" can't be below 0 (got {})",
                bad.piece, bad.weight
            ));
        }
        let whole =
            |p: &ScatterPlaced| p.position.abs().max_element() < FAR && p.rotation.is_finite() && p.scale.is_finite();
        if !self.placed.iter().all(whole) {
            return Err("\"placed\" has a piece that is nowhere".into());
        }
        Ok(())
    }

    /// The scatter as files, the first one `name` itself and the others
    /// beside it, with their bytes.
    #[must_use]
    pub fn files(&self, name: &str) -> Vec<(String, Vec<u8>)> {
        let names = Self::file_names(name);
        let title = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
        let mut json = ScatterOut {
            format: SCATTER_FORMAT,
            version: 1,
            seed: self.seed,
            items: &self.items,
            rules: &self.rules,
            painted: None,
            placed: &self.placed,
            removed: &self.removed,
        };
        let mut pictures = Vec::new();
        if let Some((low, high)) = self.painted() {
            let size = [(high.x - low.x) as usize, (high.y - low.y) as usize];
            let points = move || (low.y..high.y).flat_map(move |z| (low.x..high.x).map(move |x| ivec2(x, z)));
            let density: Vec<u8> = points().map(|at| self.density(at)).collect();
            let mut painted = Painted {
                density: title(&names[1]),
                from: low.into(),
                every: self.every,
                models: None,
            };
            pictures.push((names[1].clone(), encode_grey8(size, &density)));
            let heights: Vec<Option<f32>> = points().map(|at| self.model_height(at)).collect();
            let there = || heights.iter().flatten().copied();
            if there().next().is_some() {
                let (bottom, top) = (there().fold(f32::MAX, f32::min), there().fold(f32::MIN, f32::max));
                let span = (top - bottom).max(1e-6);
                let grey = |h: &Option<f32>| h.map_or(0, |h| 1 + ((h - bottom) / span * 65534.0).round() as u16);
                let grey: Vec<u16> = heights.iter().map(grey).collect();
                painted.models = Some(OnModels {
                    heights: title(&names[2]),
                    low: bottom,
                    high: bottom + span,
                });
                pictures.push((names[2].clone(), encode_grey16_wide(size, &grey)));
            }
            json.painted = Some(painted);
        }
        // Serializing numbers, words and lists doesn't fail.
        let mut text = serde_json::to_vec_pretty(&json).unwrap_or_default();
        text.push(b'\n');
        let mut out = vec![(name.to_string(), text)];
        out.extend(pictures);
        out
    }

    /// The names of all files that a scatter called `name` can have.
    #[must_use]
    pub fn file_names(name: &str) -> [String; 3] {
        let stem = name.strip_suffix(".json").unwrap_or(name);
        [
            name.to_string(),
            format!("{stem}-density.png"),
            format!("{stem}-models.png"),
        ]
    }

    /// How wide a square is, in world units.
    pub(crate) fn square_width(&self) -> f32 {
        self.every * SQUARE as f32
    }

    /// The square with the place `at` (x and z).
    pub(crate) fn square_at(&self, at: Vec2) -> (i32, i32) {
        let at = (at / self.square_width()).floor().as_ivec2();
        (at.x, at.y)
    }

    /// All squares with pieces in them.
    pub(crate) fn all_squares(&self) -> BTreeSet<(i32, i32)> {
        let by_hand = self
            .placed
            .iter()
            .map(|p| self.square_at(vec2(p.position.x, p.position.z)));
        self.squares.keys().copied().chain(by_hand).collect()
    }

    /// The squares whose pieces can be others than in `before`.
    pub(crate) fn changed_since(&self, before: &Self) -> BTreeSet<(i32, i32)> {
        let mut out = BTreeSet::new();
        if (&self.items, &self.rules, self.seed, self.every)
            != (&before.items, &before.rules, before.seed, before.every)
        {
            out.extend(self.all_squares());
            out.extend(before.all_squares());
            return out;
        }
        let same = |a: Option<&Arc<Square>>, b: Option<&Arc<Square>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        for at in self.squares.keys().chain(before.squares.keys()) {
            if !same(self.squares.get(at), before.squares.get(at)) {
                // Pieces beside it were kept away by pieces in it.
                let reach = self.neighbours().max(1);
                let around = (-reach..=reach).flat_map(|z| (-reach..=reach).map(move |x| (x, z)));
                out.extend(around.map(|(x, z)| (at.0 + x, at.1 + z)));
            }
        }
        if self.placed != before.placed {
            for (these, others) in [(&self.placed, &before.placed), (&before.placed, &self.placed)] {
                let moved = these.iter().filter(|p| !others.contains(p));
                out.extend(moved.map(|p| self.square_at(vec2(p.position.x, p.position.z))));
            }
        }
        for id in self.removed.symmetric_difference(&before.removed) {
            out.insert(self.square_of(*id));
        }
        out
    }

    /// How many squares further a piece keeps others away.
    pub(crate) fn neighbours(&self) -> i32 {
        ((self.rules.min_distance / self.square_width()).ceil() as i32).clamp(0, 4)
    }

    /// The square that piece `id` is in, if it isn't put by hand.
    pub(crate) fn square_of(&self, id: ScatterId) -> (i32, i32) {
        let ScatterId([x, z, k]) = id;
        if k < 0 {
            let by_hand = self.placed.iter().find(|p| ScatterId::by_hand(p.id) == id);
            return by_hand.map_or((0, 0), |p| self.square_at(vec2(p.position.x, p.position.z)));
        }
        let per = SQUARE / PATCH;
        (x.div_euclid(per), z.div_euclid(per))
    }

    /// How dense it is at a place, 0 to 1, soft between the painted points.
    fn density_at(&self, at: Vec2) -> f32 {
        let p = at / self.every - 0.5;
        let low = p.floor();
        let (u, i) = (p - low, low.as_ivec2());
        let d = |x: i32, z: i32| f32::from(self.density(i + ivec2(x, z)));
        let near = d(0, 0) * (1.0 - u.x) + d(1, 0) * u.x;
        let far = d(0, 1) * (1.0 - u.x) + d(1, 1) * u.x;
        (near * (1.0 - u.y) + far * u.y) / 255.0
    }

    /// The height of the model painted on at a place, counted from the
    /// entity: between the painted points it goes on as they do.
    #[must_use]
    pub fn model_height_at(&self, at: Vec2) -> Option<f32> {
        self.model_at(at).map(|(height, _)| height)
    }

    /// The height of the model painted on at a place, and which way it faces.
    fn model_at(&self, at: Vec2) -> Option<(f32, Vec3)> {
        let i = (at / self.every).floor().as_ivec2();
        let here = self.model_height(i)?;
        let next = |by: IVec2| {
            let near = |h: &f32| (h - here).abs() < self.every * 2.0;
            self.model_height(i + by).filter(near)
        };
        let slope = |by: IVec2| match (next(-by), next(by)) {
            (Some(a), Some(b)) => (b - a) / (2.0 * self.every),
            (Some(a), None) => (here - a) / self.every,
            (None, Some(b)) => (b - here) / self.every,
            _ => 0.0,
        };
        let slope = vec2(slope(IVec2::X), slope(IVec2::Y));
        let away = at - (i.as_vec2() + 0.5) * self.every;
        Some((here + slope.dot(away), Vec3::new(-slope.x, 1.0, -slope.y).normalize()))
    }

    /// How many pieces a patch looks for places for where it is painted fully.
    fn full(&self) -> f32 {
        let r = &self.rules;
        let width = self.every * PATCH as f32;
        // More than so many never find room.
        let room = 4.0 * width * width / (r.min_distance * r.min_distance).max(1e-6);
        (r.per_100_m2 * width * width / 100.0).min(room + 1.0)
    }

    /// About how many pieces it asks for, if that is more than
    /// [`MOST_OF_ALL`].
    pub(crate) fn too_many(&self) -> Option<u64> {
        let full = f64::from(self.full().min(MOST as f32));
        let points = f64::from(PATCH * PATCH);
        let all = self.squares.len() as f64 * f64::from(SQUARE * SQUARE) / points * full;
        if all <= MOST_OF_ALL as f64 {
            return None;
        }
        let painted = |s: &Arc<Square>| s.density.iter().map(|d| u64::from(*d)).sum::<u64>();
        let painted: u64 = self.squares.values().map(painted).sum();
        let all = (painted as f64 / 255.0 / points * full) as u64;
        (all > MOST_OF_ALL).then_some(all)
    }

    /// The pieces that patch `(x, z)` has where the ground is as `ground` says.
    fn candidates(&self, x: i32, z: i32, ground: &dyn Fn(Vec2) -> Option<Spot>, out: &mut Vec<Candidate>) {
        let points = |i: i32| ivec2(x, z) * PATCH + ivec2(i % (PATCH + 2) - 1, i / (PATCH + 2) - 1);
        if (0..(PATCH + 2) * (PATCH + 2)).all(|i| self.density(points(i)) == 0) {
            return;
        }
        let r = &self.rules;
        let width = self.every * PATCH as f32;
        let full = self.full();
        let of = |k: i32, what: u32| part(hash([x as u32, z as u32, (k as u32) << 3 | what, self.seed]));
        // Patches with a piece more or less take turns, evenly.
        let turn = (f64::from(x) * 0.754_877_666 + f64::from(z) * 0.569_840_291).rem_euclid(1.0) as f32;
        let begin = vec2(of(0, 0), of(0, 1));
        for k in 0..(full.ceil() as i32 + 1).min(MOST) {
            let along = k as f32;
            let loose = vec2(of(k, 2), of(k, 3)) - 0.5;
            let even = begin + along * vec2(0.754_877_7, 0.569_840_3);
            let at = (even + loose * (0.8 / (along + 1.0).sqrt())).rem_euclid(Vec2::ONE);
            let at = (vec2(x as f32, z as f32) + at) * width;
            if along + turn >= full * self.density_at(at) {
                continue;
            }
            let id = ScatterId([x, z, k]);
            let Some(spot) = ground(at) else { continue };
            let flat = spot.normal.y.clamp(-1.0, 1.0);
            let steep = atan2((1.0 - flat * flat).sqrt(), flat).to_degrees();
            let high = |v: f32| r.min_height.is_none_or(|low| v >= low) && r.max_height.is_none_or(|top| v <= top);
            if spot.allowed && (r.slope[0]..=r.slope[1]).contains(&steep) && high(spot.height) {
                let rank = (k, hash([x as u32, z as u32, k as u32, !self.seed]));
                out.push(Candidate { id, at, rank, spot });
            }
        }
    }

    /// The pieces in square `at`, in a fixed order. `ground` says what the
    /// terrain is like at a place, and `free` whether nothing may stand
    /// there; `gone` were taken by the game.
    pub(crate) fn pieces(
        &self,
        at: (i32, i32),
        ground: &dyn Fn(Vec2) -> Option<Spot>,
        free: &dyn Fn(Vec2, f32) -> bool,
        gone: &dyn Fn(ScatterId) -> bool,
        out: &mut Vec<Piece>,
    ) {
        out.clear();
        let on = |place: Vec2| match self.model_at(place) {
            Some((height, normal)) => Some(Spot {
                height,
                normal,
                allowed: true,
            }),
            None => ground(place),
        };
        let gone = |id: ScatterId| self.removed.contains(&id) || gone(id);
        let per = SQUARE / PATCH;
        let width = self.every * PATCH as f32;
        let apart = self.rules.min_distance;
        let reach = ((apart / width).ceil() as i32).clamp(0, 4 * per);
        let side = per + 2 * reach;
        let total: f32 = self.items.iter().map(|i| i.weight).sum();
        if total > 0.0 && !self.squares.is_empty() {
            // Those of the patches around count too: they may be in the way.
            let mut all = Vec::new();
            let mut starts = Vec::with_capacity((side * side + 1) as usize);
            for z in 0..side {
                for x in 0..side {
                    starts.push(all.len());
                    let patch = ivec2(at.0 * per + x - reach, at.1 * per + z - reach);
                    self.candidates(patch.x, patch.y, &on, &mut all);
                }
            }
            starts.push(all.len());
            let blocked = |x: i32, z: i32, c: &Candidate| {
                let near = (-reach..=reach).flat_map(|j| (-reach..=reach).map(move |i| (x + i, z + j)));
                near.filter(|(x, z)| (0..side).contains(x) && (0..side).contains(z))
                    .any(|(x, z)| {
                        let i = (z * side + x) as usize;
                        let mut others = all[starts[i]..starts[i + 1]].iter();
                        others.any(|o| o.rank < c.rank && o.at.distance_squared(c.at) < apart * apart)
                    })
            };
            for z in reach..reach + per {
                for x in reach..reach + per {
                    let i = (z * side + x) as usize;
                    for c in &all[starts[i]..starts[i + 1]] {
                        if gone(c.id) || (apart > 0.0 && blocked(x, z, c)) || !free(c.at, c.spot.height) {
                            continue;
                        }
                        out.push(self.piece(c, total));
                    }
                }
            }
        }
        for p in &self.placed {
            let place = vec2(p.position.x, p.position.z);
            let id = ScatterId::by_hand(p.id);
            if self.square_at(place) == at && p.item < self.items.len() && !gone(id) {
                let height = on(place).map_or(0.0, |spot| spot.height);
                out.push(Piece {
                    id,
                    item: p.item,
                    position: p.position.with_y(p.position.y + height),
                    rotation: p.rotation.normalize(),
                    scale: p.scale,
                });
            }
        }
    }

    fn piece(&self, c: &Candidate, total: f32) -> Piece {
        let r = &self.rules;
        let ScatterId([x, z, k]) = c.id;
        let of = |what: u32| part(hash([x as u32, z as u32, (k as u32) << 3 | what, self.seed]));
        let mut left = of(4) * total;
        let item = self.items.iter().position(|item| {
            left -= item.weight;
            left < 0.0
        });
        let scale = r.scale[0] + (r.scale[1] - r.scale[0]) * of(5);
        let up = Vec3::Y.lerp(c.spot.normal, r.lean_with_ground.clamp(0.0, 1.0));
        let (sin, cos) = sin_cos((of(6) * r.turn).to_radians() * 0.5);
        let turn = Quat::from_xyzw(0.0, sin, 0.0, cos);
        Piece {
            id: c.id,
            item: item.unwrap_or(self.items.len() - 1),
            position: Vec3::new(c.at.x, c.spot.height - r.sink * scale, c.at.y),
            rotation: Quat::from_rotation_arc(Vec3::Y, up.normalize_or(Vec3::Y)) * turn,
            scale,
        }
    }
}

/// The square that painted point `at` is in, and its place in there.
fn place(at: IVec2) -> ((i32, i32), usize) {
    let square = (at.x.div_euclid(SQUARE), at.y.div_euclid(SQUARE));
    let i = at.y.rem_euclid(SQUARE) * SQUARE + at.x.rem_euclid(SQUARE);
    (square, i as usize)
}
