//! [`TerrainMap`]: the ground of a terrain file as data. Its heights, holes
//! and painted layers can be read, changed and written back.

use std::ops::RangeInclusive;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::terrain::TERRAIN_LAYERS;
use super::terrain_file::{TERRAIN_FORMAT, TerrainJson, decode_grey16};
use crate::error::Error;

/// How many degrees a rule's slope takes to fade in and out.
const SLOPE_FADE: f32 = 6.0;
/// How many world units a rule's heights take to fade in and out.
const HEIGHT_FADE: f32 = 1.5;
/// How far noise moves the edge of a rule, in fades: a coast or a snow line
/// isn't drawn with a ruler.
const RAGGED: f32 = 1.0;

/// A ground layer of a [`TerrainMap`]: its pictures and where it shows by
/// itself.
///
/// ```
/// use ponko::terrain::{TerrainLayer, TerrainRule};
/// let rock = TerrainLayer::new("rock.png").with_size(6.0).with_rule(TerrainRule::steeper_than(40.0));
/// assert_eq!(rock.size, 6.0);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct TerrainLayer {
    /// Its color picture, named from the terrain file's folder.
    pub texture: String,
    /// Its normal map, likewise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<String>,
    /// How many world units the picture covers before it repeats. Default 4.
    #[serde(default = "layer_size")]
    pub size: f32,
    /// Whether the picture is a pattern whose pieces must line up, as paving
    /// is. The others are moved about from patch to patch, so that from afar
    /// nobody sees them repeat. Default no.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pattern: bool,
    /// Where it shows by itself, until something is painted there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<TerrainRule>,
    /// What it is made of for a shot or a step, as
    /// [`Ctx::surface`](crate::ctx::Ctx::surface) says it: `"rock"`. The name
    /// of its picture if left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
}

fn layer_size() -> f32 {
    4.0
}

impl TerrainLayer {
    /// A layer with picture `texture`, every 4 world units, only where it's painted.
    #[must_use]
    pub fn new(texture: impl Into<String>) -> Self {
        Self {
            texture: texture.into(),
            normal: None,
            size: layer_size(),
            pattern: false,
            rule: None,
            surface: None,
        }
    }

    /// The layer made of `surface`, for shots and steps.
    #[must_use]
    pub fn with_surface(mut self, surface: impl Into<String>) -> Self {
        self.surface = Some(surface.into());
        self
    }

    /// What the layer is made of: its [`surface`](Self::surface), or else
    /// the name of its texture.
    #[must_use]
    pub fn surface_name(&self) -> &str {
        let file = std::path::Path::new(&self.texture).file_stem();
        let file = file.and_then(|name| name.to_str()).unwrap_or_default();
        self.surface.as_deref().unwrap_or(file)
    }

    #[cfg(feature = "physics3d")]
    pub(crate) fn made_of(&self) -> crate::collision::SurfaceId {
        self.surface_name().into()
    }

    with_fields! {
        /// Sets [`size`](Self::size).
        size: f32 => with_size;
        /// Sets [`pattern`](Self::pattern).
        pattern: bool => with_pattern;
    }

    /// The layer with a normal map.
    #[must_use]
    pub fn with_normal(mut self, normal: impl Into<String>) -> Self {
        self.normal = Some(normal.into());
        self
    }

    /// The layer with a rule for where it shows by itself.
    #[must_use]
    pub fn with_rule(mut self, rule: TerrainRule) -> Self {
        self.rule = Some(rule);
        self
    }
}

/// Where a [`TerrainLayer`] shows by itself: on slopes and at heights
/// within these bounds, over the layers before it. A bound left out counts
/// as met everywhere. Slopes are in degrees: 0 is flat, 90 a wall.
///
/// ```
/// use ponko::terrain::TerrainRule;
/// // Snow: above 40 m, where it isn't too steep for it to lie.
/// let snow = TerrainRule::higher_than(40.0).with_max_slope(35.0);
/// assert_eq!(snow.min_height, Some(40.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct TerrainRule {
    /// Only where the ground is at least this steep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_slope: Option<f32>,
    /// Only where the ground is at most this steep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_slope: Option<f32>,
    /// Only from this height up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f32>,
    /// Only up to this height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<f32>,
}

impl TerrainRule {
    /// Where the ground is steeper than `degrees`.
    #[must_use]
    pub fn steeper_than(degrees: f32) -> Self {
        Self::default().with_min_slope(degrees)
    }

    /// Where the ground is higher than `height`.
    #[must_use]
    pub fn higher_than(height: f32) -> Self {
        Self::default().with_min_height(height)
    }

    /// Where the ground is lower than `height`.
    #[must_use]
    pub fn lower_than(height: f32) -> Self {
        Self::default().with_max_height(height)
    }

    with_fields! {
        /// Sets [`min_slope`](Self::min_slope), in degrees.
        min_slope: Option<f32> => with_min_slope;
        /// Sets [`max_slope`](Self::max_slope), in degrees.
        max_slope: Option<f32> => with_max_slope;
        /// Sets [`min_height`](Self::min_height).
        min_height: Option<f32> => with_min_height;
        /// Sets [`max_height`](Self::max_height).
        max_height: Option<f32> => with_max_height;
    }

    /// How much the layer shows on ground `slope` degrees steep at
    /// `height`, 0 to 1, its edges moved by `noise` (-1 to 1).
    pub(crate) fn share(&self, slope: f32, height: f32, noise: f32) -> f32 {
        let above = |v: f32, bound: Option<f32>, fade: f32| {
            bound.map_or(1.0, |at| smooth((v + noise * fade * RAGGED - at) / (2.0 * fade) + 0.5))
        };
        let below = |v: f32, bound: Option<f32>, fade: f32| bound.map_or(1.0, |_| 1.0 - above(v, bound, fade));
        above(slope, self.min_slope, SLOPE_FADE)
            * below(slope, self.max_slope, SLOPE_FADE)
            * above(height, self.min_height, HEIGHT_FADE)
            * below(height, self.max_height, HEIGHT_FADE)
    }

    pub(crate) fn by_slope(&self) -> bool {
        self.min_slope.is_some() || self.max_slope.is_some()
    }

    fn check(&self) -> Result<(), String> {
        let pairs = [
            ("slope", self.min_slope, self.max_slope),
            ("height", self.min_height, self.max_height),
        ];
        for (what, low, high) in pairs {
            if [low, high].into_iter().flatten().any(|v| !v.is_finite()) {
                return Err(format!("a rule's {what} must be a number"));
            }
            if let (Some(low), Some(high)) = (low, high)
                && low > high
            {
                return Err(format!(
                    "the rule's lowest {what} is above its highest ({low} and {high})"
                ));
            }
        }
        Ok(())
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A rectangle of a [`TerrainMap`]'s grid points: from the first column and
/// row up to, but without, the last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(clippy::exhaustive_structs)]
pub struct GridRect {
    /// The first column (along X).
    pub x0: usize,
    /// The first row (along Z).
    pub z0: usize,
    /// The column after the last.
    pub x1: usize,
    /// The row after the last.
    pub z1: usize,
}

impl GridRect {
    /// Columns `x0` to `x1` and rows `z0` to `z1`, each without its end.
    #[must_use]
    pub fn new(x0: usize, z0: usize, x1: usize, z1: usize) -> Self {
        Self { x0, z0, x1, z1 }
    }

    /// Whether no point is in it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.z0 >= self.z1
    }

    /// How many points are in it.
    #[must_use]
    pub fn len(&self) -> usize {
        self.x1.saturating_sub(self.x0) * self.z1.saturating_sub(self.z0)
    }

    /// The smallest rectangle over both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.min(other.x0),
            z0: self.z0.min(other.z0),
            x1: self.x1.max(other.x1),
            z1: self.z1.max(other.z1),
        }
    }

    /// The part of it inside a grid of `side` × `side` points.
    #[must_use]
    pub fn within(self, side: usize) -> Self {
        Self {
            x1: self.x1.min(side),
            z1: self.z1.min(side),
            ..self
        }
    }

    /// `by` more points on each side.
    #[must_use]
    pub fn grown(self, by: usize) -> Self {
        Self {
            x0: self.x0.saturating_sub(by),
            z0: self.z0.saturating_sub(by),
            x1: self.x1 + by,
            z1: self.z1 + by,
        }
    }

    /// Its points, row after row.
    pub fn points(self) -> impl Iterator<Item = (usize, usize)> {
        (self.z0..self.z1).flat_map(move |z| (self.x0..self.x1).map(move |x| (x, z)))
    }
}

/// What changed in a [`TerrainMap`] since it was last asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Changes {
    /// Heights and holes.
    pub ground: GridRect,
    /// Weights, on their own grid.
    pub weights: GridRect,
    /// The layers or how rough they are.
    pub layers: bool,
}

/// Which neighbour's edge [`TerrainMap::beside`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    West,
    East,
    North,
    South,
}

impl Side {
    pub(crate) const ALL: [Side; 4] = [Side::West, Side::East, Side::North, Side::South];
}

/// The ground of a terrain file (`"format": "ponko-terrain"`): a square
/// grid of heights with holes in it, and how much of each ground layer
/// shows where.
///
/// [`Ctx::terrain`](crate::ctx::Ctx::terrain) reads the one an entity with
/// a [`TerrainFile`](crate::terrain::TerrainFile) stands for, and
/// [`Ctx::edit_terrain`](crate::ctx::Ctx::edit_terrain) changes it while
/// the game runs. A tool makes or reads one by itself and writes it with
/// [`files`](Self::files).
///
/// Grid point `(x, z)` lies [`spacing`](Self::spacing) times that from the
/// terrain's corner. The layers' weights have a grid of their own over the
/// same square, [`weight_side`](Self::weight_side) points along each side.
///
/// ```
/// use ponko::terrain::TerrainMap;
/// // 64 x 64 m, a height every metre, from 10 m deep to 30 m high.
/// let mut map = TerrainMap::flat(65, 64.0, -10.0..=30.0, 0.0);
/// map.set_height(32, 32, 8.0);
/// assert!((map.height_at(32.0, 32.0).unwrap() - 8.0).abs() < 0.001);
/// ```
#[derive(Clone, Debug)]
pub struct TerrainMap {
    json: TerrainJson,
    n: usize,
    /// 0 is `low`, 65535 `high`.
    heights: Vec<u16>,
    /// Empty without holes, else 255 where there is one.
    holes: Vec<u8>,
    side: usize,
    /// RGBA, four layers each.
    weights: Vec<Vec<u8>>,
    /// Empty if nothing is, else how much was painted by hand.
    painted: Vec<u8>,
    /// For each [`Side`]: the heights one step beyond that edge, or empty.
    beside: [Vec<f32>; 4],
    changes: Changes,
}

impl TerrainMap {
    /// Flat ground at `height`: `n` × `n` grid points over a square `size`
    /// wide, with heights that can go from the start to the end of `limits`.
    ///
    /// # Panics
    /// If `n` is under 2, `size` isn't above 0 or `limits` is empty.
    #[must_use]
    pub fn flat(n: usize, size: f32, limits: RangeInclusive<f32>, height: f32) -> Self {
        assert!(n >= 2, "ponko: TerrainMap::flat: at least 2 x 2 heights (got {n})");
        let json = TerrainJson::new(size, *limits.start(), *limits.end());
        if let Err(e) = json.check() {
            panic!("ponko: TerrainMap::flat: {e}");
        }
        let mut map = Self {
            json,
            n,
            heights: vec![0; n * n],
            holes: Vec::new(),
            side: 0,
            weights: Vec::new(),
            painted: Vec::new(),
            beside: Default::default(),
            changes: Changes::default(),
        };
        let level = map.coded(height);
        map.heights.fill(level);
        map
    }

    /// Reads the terrain file `path`, whose JSON is `text`, and the pictures
    /// it names, through `read` (asset name to bytes).
    ///
    /// # Errors
    /// Says which file doesn't read and why.
    pub fn read(path: &str, text: &str, read: &mut dyn FnMut(&str) -> Result<Vec<u8>, Error>) -> Result<Self, Error> {
        let json: TerrainJson = serde_json::from_str(text).map_err(|e| Error::decode(path, e.to_string()))?;
        json.check().map_err(|e| Error::decode(path, e))?;
        let beside = |name: &str| crate::tilemap::resolve_relative_asset(path, name);
        let heights_name = beside(&json.heights);
        let (w, h, heights) = decode_grey16(&read(&heights_name)?).map_err(|e| Error::decode(&heights_name, e))?;
        if w != h || w < 2 {
            return Err(Error::decode(
                &heights_name,
                format!("terrain heights must be a square of at least 2 x 2 pixels (got {w} x {h})"),
            ));
        }
        let mut grey = |name: &Option<String>, side: usize, what: &str| -> Result<Vec<u8>, Error> {
            let Some(name) = name else { return Ok(Vec::new()) };
            let name = beside(name);
            let (w, h, values) = decode_grey16(&read(&name)?).map_err(|e| Error::decode(&name, e))?;
            if (w as usize, h as usize) != (side, side) {
                return Err(Error::decode(
                    &name,
                    format!("{what} must be {side} x {side} pixels (got {w} x {h})"),
                ));
            }
            let values: Vec<u8> = values.iter().map(|v| (v >> 8) as u8).collect();
            Ok(if values.iter().all(|&v| v == 0) {
                Vec::new()
            } else {
                values
            })
        };
        let n = w as usize;
        let mut holes = grey(&json.holes, n, "terrain holes, like the heights,")?;
        for h in &mut holes {
            *h = if *h >= 128 { 255 } else { 0 };
        }
        let mut side = 0;
        let mut weights = Vec::new();
        for name in &json.weights {
            let name = beside(name);
            let bytes = read(&name)?;
            let image = crate::assets::decode_image(&bytes, &name, &name)?;
            if image.width != image.height || (side != 0 && image.width as usize != side) {
                return Err(Error::decode(
                    &name,
                    format!(
                        "terrain weights must be square and all the same size (got {} x {})",
                        image.width, image.height
                    ),
                ));
            }
            side = image.width as usize;
            weights.push(image.rgba);
        }
        let mut grey = |name: &Option<String>| -> Result<Vec<u8>, Error> {
            let Some(name) = name else { return Ok(Vec::new()) };
            let name = beside(name);
            let (w, h, values) = decode_grey16(&read(&name)?).map_err(|e| Error::decode(&name, e))?;
            if (w as usize, h as usize) != (side, side) {
                return Err(Error::decode(
                    &name,
                    format!("what is painted must be {side} x {side} pixels, like the weights (got {w} x {h})"),
                ));
            }
            Ok(values.iter().map(|v| (v >> 8) as u8).collect())
        };
        let painted = grey(&json.painted)?;
        Ok(Self {
            json,
            n,
            heights,
            holes,
            side,
            weights,
            painted,
            beside: Default::default(),
            changes: Changes::default(),
        })
    }

    /// The files it is kept in, each with its bytes: the terrain file
    /// `name` and its pictures beside it, under the names they were read
    /// with or, for new ones, called after it.
    ///
    /// ```
    /// use ponko::terrain::TerrainMap;
    /// let files = TerrainMap::flat(3, 8.0, 0.0..=4.0, 1.0).files("ground/hill.json");
    /// let names: Vec<_> = files.iter().map(|(name, _)| name.as_str()).collect();
    /// assert_eq!(names, ["ground/hill-heights.png", "ground/hill.json"]);
    /// ```
    #[must_use]
    pub fn files(&self, name: &str) -> Vec<(String, Vec<u8>)> {
        self.files_of(name, Parts::ALL)
    }

    /// [`files`](Self::files), but of the pictures only those of `parts`.
    #[must_use]
    pub fn files_of(&self, name: &str, parts: Parts) -> Vec<(String, Vec<u8>)> {
        let title = name.rsplit('/').next().unwrap_or(name);
        let stem = title.strip_suffix(".json").unwrap_or(title);
        let beside = |file: &str| crate::tilemap::resolve_relative_asset(name, file);
        let json = self.named(stem);
        let mut out = Vec::new();
        if parts.ground {
            out.push((beside(&json.heights), encode_grey16(self.n, &self.heights)));
        }
        let mut grey = |file: &Option<String>, side: usize, values: &[u8], wanted: bool| {
            if let Some(file) = file.as_ref().filter(|_| wanted) {
                out.push((
                    beside(file),
                    encode([side; 2], png::ColorType::Grayscale, png::BitDepth::Eight, values),
                ));
            }
        };
        grey(&json.holes, self.n, &self.holes, parts.ground);
        grey(&json.painted, self.side, &self.painted, parts.weights);
        for (file, image) in json.weights.iter().zip(&self.weights).filter(|_| parts.weights) {
            let bytes = encode([self.side; 2], png::ColorType::Rgba, png::BitDepth::Eight, image);
            out.push((beside(file), bytes));
        }
        // Serializing numbers, words and lists doesn't fail.
        let mut text = serde_json::to_vec_pretty(&json).unwrap_or_default();
        text.push(b'\n');
        out.push((name.to_string(), text));
        out
    }

    /// How many grid points it has along each side.
    #[must_use]
    pub fn points(&self) -> usize {
        self.n
    }

    /// How wide it is, in world units.
    #[must_use]
    pub fn size(&self) -> f32 {
        self.json.size
    }

    /// How far apart its grid points are.
    #[must_use]
    pub fn spacing(&self) -> f32 {
        self.json.size / (self.n - 1) as f32
    }

    /// All its grid points.
    #[must_use]
    pub fn all(&self) -> GridRect {
        GridRect::new(0, 0, self.n, self.n)
    }

    /// The lowest and the highest height it can hold.
    #[must_use]
    pub fn limits(&self) -> RangeInclusive<f32> {
        self.json.low..=self.json.high
    }

    /// Lets heights go from the start to the end of `limits`. The ground
    /// keeps its shape, as far as it lies between them; heights are kept
    /// in 65,536 steps from one limit to the other.
    ///
    /// ```
    /// # use ponko::terrain::TerrainMap;
    /// let mut map = TerrainMap::flat(3, 2.0, 0.0..=10.0, 5.0);
    /// map.set_limits(-100.0..=100.0);
    /// assert!((map.height(1, 1) - 5.0).abs() < 0.01);
    /// ```
    ///
    /// # Panics
    /// If the end isn't above the start.
    pub fn set_limits(&mut self, limits: RangeInclusive<f32>) {
        let (low, high) = (*limits.start(), *limits.end());
        assert!(
            low.is_finite() && high.is_finite() && high > low,
            "ponko: TerrainMap::set_limits: the highest must be above the lowest (got {low} to {high})"
        );
        if (low, high) == (self.json.low, self.json.high) {
            return;
        }
        let was = (self.json.low, self.json.high - self.json.low);
        (self.json.low, self.json.high) = (low, high);
        for h in &mut self.heights {
            *h = code(was.0 + f32::from(*h) / 65535.0 * was.1, low, high);
        }
        self.changes.ground = self.all();
    }

    fn coded(&self, height: f32) -> u16 {
        code(height, self.json.low, self.json.high)
    }

    /// The height at grid point `(x, z)`, also where there is a hole.
    ///
    /// # Panics
    /// If it isn't on the grid.
    #[must_use]
    #[track_caller]
    pub fn height(&self, x: usize, z: usize) -> f32 {
        debug_assert!(x < self.n, "ponko: TerrainMap: column {x} of {}", self.n);
        self.json.low + f32::from(self.heights[z * self.n + x]) / 65535.0 * (self.json.high - self.json.low)
    }

    /// Puts grid point `(x, z)` at `height`, or as near as the
    /// [`limits`](Self::limits) let it.
    ///
    /// # Panics
    /// If it isn't on the grid.
    #[track_caller]
    pub fn set_height(&mut self, x: usize, z: usize, height: f32) {
        debug_assert!(x < self.n, "ponko: TerrainMap: column {x} of {}", self.n);
        let level = self.coded(height);
        let at = &mut self.heights[z * self.n + x];
        if *at != level {
            *at = level;
            self.changes.ground = self.changes.ground.union(GridRect::new(x, z, x + 1, z + 1));
        }
    }

    /// Whether there is a hole at grid point `(x, z)`: the four squares
    /// that meet there are neither drawn nor solid.
    #[must_use]
    pub fn is_hole(&self, x: usize, z: usize) -> bool {
        self.holes.get(z * self.n + x).is_some_and(|&h| h != 0)
    }

    /// Whether it has any hole.
    #[must_use]
    pub fn has_holes(&self) -> bool {
        !self.holes.is_empty()
    }

    /// Makes a hole at grid point `(x, z)`, or fills it: the height it had
    /// is there again.
    pub fn set_hole(&mut self, x: usize, z: usize, hole: bool) {
        if self.is_hole(x, z) == hole {
            return;
        }
        if self.holes.is_empty() {
            self.holes = vec![0; self.n * self.n];
        }
        self.holes[z * self.n + x] = if hole { 255 } else { 0 };
        self.changes.ground = self.changes.ground.union(GridRect::new(x, z, x + 1, z + 1));
    }

    /// The height at `(x, z)` from its corner, on the triangles it is drawn
    /// with. `None` beside it and over a hole.
    #[must_use]
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let (i, j, ..) = self.square_at(x, z)?;
        if self.open_square(i, j) {
            return None;
        }
        self.closed_height_at(x, z)
    }

    /// As [`height_at`](Self::height_at), but over a hole the height that
    /// is there again when it is filled: for tools.
    #[must_use]
    pub fn closed_height_at(&self, x: f32, z: f32) -> Option<f32> {
        let (i, j, u, v) = self.square_at(x, z)?;
        let [h00, h10, h01, h11] = [
            self.height(i, j),
            self.height(i + 1, j),
            self.height(i, j + 1),
            self.height(i + 1, j + 1),
        ];
        Some(if u + v <= 1.0 {
            h00 + (h10 - h00) * u + (h01 - h00) * v
        } else {
            h11 + (h01 - h11) * (1.0 - u) + (h10 - h11) * (1.0 - v)
        })
    }

    /// Which way the ground faces at `(x, z)` from its corner. `None`
    /// beside it and over a hole.
    #[must_use]
    pub fn normal_at(&self, x: f32, z: f32) -> Option<Vec3> {
        let (i, j, u, v) = self.square_at(x, z)?;
        if self.open_square(i, j) {
            return None;
        }
        let s = self.spacing();
        let (dx, dz) = if u + v <= 1.0 {
            let h = self.height(i, j);
            (self.height(i + 1, j) - h, self.height(i, j + 1) - h)
        } else {
            let h = self.height(i + 1, j + 1);
            (h - self.height(i, j + 1), h - self.height(i + 1, j))
        };
        Some(Vec3::new(-dx / s, 1.0, -dz / s).normalize())
    }

    /// The square of the grid under `(x, z)` and where in it that is.
    fn square_at(&self, x: f32, z: f32) -> Option<(usize, usize, f32, f32)> {
        let size = self.json.size;
        // Also `None` for what isn't a number.
        if !((0.0..=size).contains(&x) && (0.0..=size).contains(&z)) {
            return None;
        }
        let s = self.spacing();
        let (gx, gz) = (x / s, z / s);
        let i = (gx as usize).min(self.n - 2);
        let j = (gz as usize).min(self.n - 2);
        Some((i, j, gx - i as f32, gz - j as f32))
    }

    fn open_square(&self, i: usize, j: usize) -> bool {
        !self.holes.is_empty()
            && [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)]
                .iter()
                .any(|&(x, z)| self.is_hole(x, z))
    }

    /// How far along `direction` (any length: the answer counts in it) a
    /// ray from `origin`, both from its corner, first meets the ground,
    /// from above or below, at most `max` along.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let map = ponko::terrain::TerrainMap::flat(9, 8.0, 0.0..=10.0, 5.0);
    /// let along = map.cast_ray(vec3(2.0, 9.0, 2.0), Vec3::NEG_Y, 100.0).unwrap();
    /// assert!((along - 4.0).abs() < 0.001);
    /// ```
    #[must_use]
    pub fn cast_ray(&self, origin: Vec3, direction: Vec3, max: f32) -> Option<f32> {
        self.cast(origin, direction, max, false)
    }

    /// As [`cast_ray`](Self::cast_ray), as if its holes were filled: for a
    /// tool that fills them.
    #[must_use]
    pub fn cast_ray_over_holes(&self, origin: Vec3, direction: Vec3, max: f32) -> Option<f32> {
        self.cast(origin, direction, max, true)
    }

    fn cast(&self, origin: Vec3, direction: Vec3, max: f32, closed: bool) -> Option<f32> {
        let (o, d) = (origin.as_dvec3(), direction.as_dvec3());
        let size = f64::from(self.json.size);
        let (mut from, mut to) = (0.0f64, f64::from(max));
        // To the box it lies in: rays start far above it.
        let lows = [0.0, f64::from(self.json.low) - 1e-3, 0.0];
        let highs = [size, f64::from(self.json.high) + 1e-3, size];
        for k in 0..3 {
            if d[k] == 0.0 {
                if o[k] < lows[k] || o[k] > highs[k] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lows[k] - o[k]) / d[k], (highs[k] - o[k]) / d[k]);
            from = from.max(a.min(b));
            to = to.min(a.max(b));
        }
        // Also for a ray that isn't made of numbers.
        if from.is_nan() || to.is_nan() || from > to {
            return None;
        }
        let s = size / (self.n - 1) as f64;
        let start = o + d * from;
        let last = (self.n - 2) as i64;
        let mut i = ((start.x / s).floor() as i64).clamp(0, last);
        let mut j = ((start.z / s).floor() as i64).clamp(0, last);
        let step = |d: f64| if d > 0.0 { 1 } else { -1 };
        let edge = |at: i64, o: f64, d: f64| {
            if d == 0.0 {
                f64::INFINITY
            } else {
                ((at + i64::from(d > 0.0)) as f64 * s - o) / d
            }
        };
        let mut enter = from;
        loop {
            let (next_x, next_z) = (edge(i, o.x, d.x), edge(j, o.z, d.z));
            let leave = next_x.min(next_z).min(to);
            let (a, b) = (i as usize, j as usize);
            if (closed || !self.open_square(a, b))
                && let Some(t) = self.meets(a, b, o, d, enter, leave, s)
            {
                return Some(t as f32);
            }
            if leave >= to {
                return None;
            }
            if next_x < next_z {
                i += step(d.x);
            } else {
                j += step(d.z);
            }
            if !(0..=last).contains(&i) || !(0..=last).contains(&j) {
                return None;
            }
            enter = leave;
        }
    }

    /// Where a ray meets the two triangles of square `(i, j)`, over which it is from
    /// `enter` to `leave`.
    #[allow(clippy::too_many_arguments)]
    fn meets(&self, i: usize, j: usize, o: glam::DVec3, d: glam::DVec3, enter: f64, leave: f64, s: f64) -> Option<f64> {
        let h = [
            self.height(i, j),
            self.height(i + 1, j),
            self.height(i, j + 1),
            self.height(i + 1, j + 1),
        ]
        .map(f64::from);
        let (y0, y1) = (o.y + d.y * enter, o.y + d.y * leave);
        let (low, high) = (
            h.iter().copied().fold(f64::MAX, f64::min),
            h.iter().copied().fold(f64::MIN, f64::max),
        );
        // Rays come in f32: one that ends on the ground, or meets it on the
        // map's edge, may be off by that much.
        let near = 1e-6 * (1.0 + o.y.abs());
        if y0.min(y1) > high + near || y0.max(y1) < low - near {
            return None;
        }
        // Above the plane of a triangle, along the ray: a line in `t`.
        let (u0, v0) = (o.x / s - i as f64, o.z / s - j as f64);
        let (du, dv) = (d.x / s, d.z / s);
        let mut found = None::<f64>;
        for upper in [false, true] {
            let (base, a, b) = if upper {
                // h11 + (h01 - h11)(1 - u) + (h10 - h11)(1 - v)
                (h[1] + h[2] - h[3], h[3] - h[2], h[3] - h[1])
            } else {
                (h[0], h[1] - h[0], h[2] - h[0])
            };
            let above = o.y - (base + a * u0 + b * v0);
            let slope = d.y - (a * du + b * dv);
            if slope == 0.0 {
                continue;
            }
            let t = -above / slope;
            let slack = 1e-6 * (1.0 + t.abs());
            let over = u0 + du * t + v0 + dv * t;
            let here = if upper { over >= 1.0 - 1e-7 } else { over <= 1.0 + 1e-7 };
            if here && t >= enter - slack && t <= leave + slack && found.is_none_or(|f| t < f) {
                found = Some(t);
            }
        }
        found
    }

    /// Its ground layers, the first one below the others.
    #[must_use]
    pub fn layers(&self) -> &[TerrainLayer] {
        &self.json.layers
    }

    /// The most layers a terrain can have.
    pub const MAX_LAYERS: usize = TERRAIN_LAYERS;

    /// Gives it other layers, or the same with other pictures, sizes or
    /// rules. What is painted stays with its number; to move or drop a
    /// layer in between, see [`arrange_layers`](Self::arrange_layers).
    /// The first layers a terrain gets are laid out by their rules.
    ///
    /// # Errors
    /// [`Invalid`](crate::error::ErrorKind::Invalid) for more than
    /// [`MAX_LAYERS`](Self::MAX_LAYERS), or one that says something impossible.
    pub fn set_layers(&mut self, layers: Vec<TerrainLayer>) -> Result<(), Error> {
        let kept: Vec<Option<usize>> = (0..layers.len())
            .map(|i| (i < self.json.layers.len()).then_some(i))
            .collect();
        self.arrange_layers(layers, &kept)
    }

    /// The names of the files that [`files`](Self::files) writes, the terrain
    /// file last.
    #[must_use]
    pub fn file_names(&self, name: &str) -> Vec<String> {
        let title = name.rsplit('/').next().unwrap_or(name);
        let stem = title.strip_suffix(".json").unwrap_or(title);
        let json = self.named(stem);
        let pictures = [Some(json.heights), json.holes, json.painted];
        let pictures = pictures.into_iter().flatten().chain(json.weights);
        pictures
            .map(|file| crate::tilemap::resolve_relative_asset(name, &file))
            .chain([name.to_string()])
            .collect()
    }

    /// What its file says, with names for all its pictures.
    fn named(&self, stem: &str) -> TerrainJson {
        let mut json = self.json.clone();
        if json.heights.is_empty() {
            json.heights = format!("{stem}-heights.png");
        }
        let grey = |name: &mut Option<String>, what: &str, values: &[u8]| {
            if values.is_empty() {
                *name = None;
            } else if name.is_none() {
                *name = Some(format!("{stem}-{what}.png"));
            }
        };
        grey(&mut json.holes, "holes", &self.holes);
        grey(&mut json.painted, "painted", &self.painted);
        json.weights.truncate(self.weights.len());
        for i in json.weights.len()..self.weights.len() {
            json.weights.push(if i == 0 {
                format!("{stem}-weights.png")
            } else {
                format!("{stem}-weights-{}.png", i + 1)
            });
        }
        json
    }

    /// Gives it `layers`, each with what was painted of the layer whose
    /// number `from` says; `None` for a new one.
    ///
    /// # Errors
    /// As [`set_layers`](Self::set_layers) does.
    pub fn arrange_layers(&mut self, layers: Vec<TerrainLayer>, from: &[Option<usize>]) -> Result<(), Error> {
        let mut json = self.json.clone();
        json.layers = layers;
        json.weights.resize(json.layers.len().div_ceil(4), String::new());
        json.check()
            .map_err(|e| Error::new(crate::error::ErrorKind::Invalid, e))?;
        let ruled = |layers: &[TerrainLayer]| layers.iter().any(|l| l.rule.is_some());
        let had_rules = ruled(&self.json.layers);
        let has_rules = ruled(&json.layers);
        let first = self.weights.is_empty();
        let rules_before = self.rules_over(self.all_weights());
        let was = std::mem::take(&mut self.weights);
        let count = json.layers.len();
        if self.side == 0 {
            self.side = self.n.clamp(2, 2049);
        }
        let points = self.side * self.side;
        if has_rules && !had_rules && !first && self.painted.is_empty() {
            // Made without rules: it all counts as painted, but the ground below it all.
            self.painted = (0..points)
                .map(|p| if was[0][p * 4] >= 250 { 0 } else { 255 })
                .collect();
        }
        self.weights = vec![vec![0; points * 4]; count.div_ceil(4)];
        for (i, from) in from.iter().enumerate().take(count) {
            let Some(from) = from.filter(|f| f / 4 < was.len()) else {
                continue;
            };
            let (old, new) = (&was[from / 4], &mut self.weights[i / 4]);
            for p in 0..points {
                new[p * 4 + i % 4] = old[p * 4 + from % 4];
            }
        }
        if count == 0 {
            self.side = 0;
            self.painted.clear();
        }
        json.weights.retain(|name| !name.is_empty());
        let moved = from.iter().enumerate().any(|(i, f)| *f != Some(i)) || self.json.layers.len() != count;
        let rules_changed = json
            .layers
            .iter()
            .map(|l| l.rule)
            .ne(self.json.layers.iter().map(|l| l.rule));
        self.json = json;
        self.changes.layers = true;
        if count == 0 {
            return Ok(());
        }
        let all = self.all_weights();
        if first {
            self.rules_from_nothing();
        } else if moved || rules_changed {
            let mut before = vec![[0.0; TERRAIN_LAYERS]; rules_before.len()];
            for (to, was) in before.iter_mut().zip(&rules_before) {
                for (i, from) in from.iter().enumerate().take(count) {
                    to[i] = from.map_or(0.0, |f| was[f]);
                }
            }
            self.follow_from(all, &before);
        }
        self.changes.weights = all;
        Ok(())
    }

    /// Lays every layer out by its rules alone.
    fn rules_from_nothing(&mut self) {
        let all = self.all_weights();
        for ((x, z), now) in all.points().zip(self.rules_over(all)) {
            self.put_weights(x, z, now);
        }
    }

    /// How rough the ground is: 0 is a mirror, 1 fully rough.
    #[must_use]
    pub fn roughness(&self) -> f32 {
        self.json.roughness
    }

    /// Makes the ground as rough as `roughness` (0 to 1) says.
    pub fn set_roughness(&mut self, roughness: f32) {
        self.json.roughness = roughness.clamp(0.0, 1.0);
        self.changes.layers = true;
    }

    /// How many points the layers' weights have along each side; 0 without
    /// layers. The first lies on one edge and the last on the other.
    #[must_use]
    pub fn weight_side(&self) -> usize {
        self.side
    }

    /// All the points of the layers' weights.
    #[must_use]
    pub fn all_weights(&self) -> GridRect {
        GridRect::new(0, 0, self.side, self.side)
    }

    /// The weight points over grid points `ground`, and those just beside them.
    #[must_use]
    pub fn weights_over(&self, ground: GridRect) -> GridRect {
        if self.side < 2 || ground.is_empty() {
            return GridRect::default();
        }
        let per = (self.side - 1) as f64 / (self.n - 1) as f64;
        let low = |v: usize| (v as f64 * per).floor() as usize;
        let high = |v: usize| ((v - 1) as f64 * per).ceil() as usize + 1;
        GridRect::new(low(ground.x0), low(ground.z0), high(ground.x1), high(ground.z1)).within(self.side)
    }

    /// How much of each layer shows at weight point `(x, z)`, 0 to 255. They
    /// needn't add up to 255: what counts is one beside the other, and where
    /// all are 0 the first layer shows.
    #[must_use]
    pub fn weights_at(&self, x: usize, z: usize) -> [u8; TERRAIN_LAYERS] {
        let p = (z * self.side + x) * 4;
        let mut out = [0; TERRAIN_LAYERS];
        for (to, image) in out.as_chunks_mut::<4>().0.iter_mut().zip(&self.weights) {
            to.copy_from_slice(&image[p..p + 4]);
        }
        out
    }

    /// Says how much of each layer shows at weight point `(x, z)`.
    pub fn set_weights_at(&mut self, x: usize, z: usize, weights: [u8; TERRAIN_LAYERS]) {
        let p = (z * self.side + x) * 4;
        for (from, image) in weights.as_chunks::<4>().0.iter().zip(&mut self.weights) {
            image[p..p + 4].copy_from_slice(from);
        }
        self.changes.weights = self.changes.weights.union(GridRect::new(x, z, x + 1, z + 1));
    }

    fn put_weights(&mut self, x: usize, z: usize, shares: [f32; TERRAIN_LAYERS]) {
        self.set_weights_at(x, z, shares.map(|w| (w * 255.0 + 0.5).clamp(0.0, 255.0) as u8));
    }

    /// How much of weight point `(x, z)` was painted by hand, 0 to 255: the
    /// layers' rules leave that alone.
    #[must_use]
    pub fn painted_at(&self, x: usize, z: usize) -> u8 {
        self.painted.get(z * self.side + x).copied().unwrap_or(0)
    }

    /// Says how much of weight point `(x, z)` counts as painted by hand.
    pub fn set_painted_at(&mut self, x: usize, z: usize, painted: u8) {
        if self.painted_at(x, z) == painted {
            return;
        }
        if self.painted.is_empty() {
            self.painted = vec![0; self.side * self.side];
        }
        self.painted[z * self.side + x] = painted;
        self.changes.weights = self.changes.weights.union(GridRect::new(x, z, x + 1, z + 1));
    }

    /// How steep the ground is at grid point `(x, z)` or between points, in degrees.
    fn slope(&self, x: f64, z: f64) -> f32 {
        let at = |dx: f64, dz: f64| self.between(x + dx, z + dz);
        let (dx, dz) = (at(1.0, 0.0) - at(-1.0, 0.0), at(0.0, 1.0) - at(0.0, -1.0));
        (dx.hypot(dz) / (2.0 * self.spacing())).atan().to_degrees()
    }

    /// The height between grid points, also a step beyond the edge.
    fn between(&self, x: f64, z: f64) -> f32 {
        let (i, j) = (x.floor(), z.floor());
        let (u, v) = ((x - i) as f32, (z - j) as f32);
        let (i, j) = (i as i64, j as i64);
        let h = |a: i64, b: i64| self.reach(a, b);
        if u == 0.0 && v == 0.0 {
            return h(i, j);
        }
        let low = h(i, j) * (1.0 - u) + h(i + 1, j) * u;
        let high = h(i, j + 1) * (1.0 - u) + h(i + 1, j + 1) * u;
        low * (1.0 - v) + high * v
    }

    /// The height at a grid point that may lie beyond the edge: the
    /// neighbour's, one step beyond, or as the ground goes on.
    pub(crate) fn reach(&self, x: i64, z: i64) -> f32 {
        let last = self.n as i64 - 1;
        let (cx, cz) = (x.clamp(0, last), z.clamp(0, last));
        let edge = self.height(cx as usize, cz as usize);
        let (dx, dz) = (x - cx, z - cz);
        if dx == 0 && dz == 0 {
            return edge;
        }
        let beyond = |side: Side, along: i64, inner: (i64, i64)| {
            let next = match self.beside[side as usize].get(along as usize) {
                Some(&h) => h,
                None => 2.0 * edge - self.height(inner.0 as usize, inner.1 as usize),
            };
            next - edge
        };
        let mut h = edge;
        if dx != 0 {
            let side = if dx < 0 { Side::West } else { Side::East };
            let inner = if dx < 0 { 1 } else { last - 1 };
            h += beyond(side, cz, (inner, cz)) * dx.unsigned_abs() as f32;
        }
        if dz != 0 {
            let side = if dz < 0 { Side::North } else { Side::South };
            let inner = if dz < 0 { 1 } else { last - 1 };
            h += beyond(side, cx, (cx, inner)) * dz.unsigned_abs() as f32;
        }
        h
    }

    /// Takes the heights of the ground one step beyond `side` (none: empty),
    /// so slopes run on across the edge. Whether they are others than before.
    pub(crate) fn set_beside(&mut self, side: Side, heights: Vec<f32>) -> bool {
        let known = &mut self.beside[side as usize];
        let differs = known.len() != heights.len() || known.iter().zip(&heights).any(|(a, b)| (a - b).abs() > 1e-4);
        if differs {
            *known = heights;
        }
        differs
    }

    /// The row or column of heights one step inside `side`.
    pub(crate) fn inside(&self, side: Side) -> impl Iterator<Item = f32> + '_ {
        let last = self.n - 1;
        (0..self.n).map(move |k| match side {
            Side::West => self.height(1, k),
            Side::East => self.height(last - 1, k),
            Side::North => self.height(k, 1),
            Side::South => self.height(k, last - 1),
        })
    }

    /// What the layers' rules alone say of weight points `over`, 0 to 1 for
    /// each layer: for [`follow_rules`](Self::follow_rules), read before
    /// the ground changes.
    #[must_use]
    pub fn rules_over(&self, over: GridRect) -> Vec<[f32; TERRAIN_LAYERS]> {
        let layers = &self.json.layers;
        let mut first = [0.0; TERRAIN_LAYERS];
        first[0] = 1.0;
        if self.side < 2 {
            return Vec::new();
        }
        if layers.iter().all(|l| l.rule.is_none()) {
            return vec![first; over.len()];
        }
        let steep = layers.iter().any(|l| l.rule.is_some_and(|r| r.by_slope()));
        let per = (self.n - 1) as f64 / (self.side - 1) as f64;
        let shares_at = |(x, z): (usize, usize)| {
            let (gx, gz) = (x as f64 * per, z as f64 * per);
            let slope = if steep { self.slope(gx, gz) } else { 0.0 };
            let height = self.between(gx, gz);
            let noise = self.noise(gx, gz);
            let mut shares = first;
            for (i, layer) in layers.iter().enumerate() {
                if let Some(rule) = &layer.rule {
                    let share = rule.share(slope, height, noise);
                    for s in &mut shares {
                        *s *= 1.0 - share;
                    }
                    shares[i] += share;
                }
            }
            shares
        };
        if over.len() < 8192 {
            return over.points().map(shares_at).collect();
        }
        let width = over.x1 - over.x0;
        let mut out = vec![first; over.len()];
        crate::frame_pool::run(|| {
            use rayon::prelude::*;
            out.par_chunks_mut(width).enumerate().for_each(|(row, out)| {
                for (x, to) in (over.x0..over.x1).zip(out) {
                    *to = shares_at((x, over.z0 + row));
                }
            });
        });
        out
    }

    /// Smooth noise from -1 to 1 at a grid point, the same on both edges,
    /// so tiles side by side go on in each other.
    fn noise(&self, x: f64, z: f64) -> f32 {
        let size = f64::from(self.json.size);
        let (u, v) = (x / (self.n - 1) as f64, z / (self.n - 1) as f64);
        let wave = |length: f64, seed: u32| {
            let count = (size / length).round().max(1.0);
            let (a, b) = (u * count, v * count);
            let (i, j) = (a.floor(), b.floor());
            let (s, t) = (smooth((a - i) as f32), smooth((b - j) as f32));
            let at = |di: f64, dj: f64| {
                let (i, j) = ((i + di) % count, (j + dj) % count);
                scramble(i as u32, j as u32, seed)
            };
            let low = at(0.0, 0.0) * (1.0 - s) + at(1.0, 0.0) * s;
            let high = at(0.0, 1.0) * (1.0 - s) + at(1.0, 1.0) * s;
            low * (1.0 - t) + high * t
        };
        0.6 * wave(11.0, 1) + 0.4 * wave(3.5, 2)
    }

    /// Lays the layers with rules out again over weight points `over`,
    /// after the ground changed there; `before` is what
    /// [`rules_over`](Self::rules_over) said until then. What is painted by
    /// hand stays.
    ///
    /// ```
    /// use ponko::terrain::{TerrainLayer, TerrainMap, TerrainRule};
    /// let mut map = TerrainMap::flat(17, 16.0, 0.0..=20.0, 0.0);
    /// let rock = TerrainLayer::new("rock.png").with_rule(TerrainRule::steeper_than(40.0));
    /// map.set_layers(vec![TerrainLayer::new("grass.png"), rock])?;
    /// let over = map.all_weights();
    /// let before = map.rules_over(over);
    /// for z in 0..17 {
    ///     (8..17).for_each(|x| map.set_height(x, z, (x - 8) as f32 * 2.0));
    /// }
    /// map.follow_rules(over, &before);
    /// assert_eq!(map.weights_at(13, 8)[1], 255, "the cliff is rock now");
    /// assert_eq!(map.weights_at(2, 8)[1], 0);
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    pub fn follow_rules(&mut self, over: GridRect, before: &[[f32; TERRAIN_LAYERS]]) {
        if self.json.layers.iter().any(|l| l.rule.is_some()) {
            self.follow_from(over, before);
        }
    }

    fn follow_from(&mut self, over: GridRect, before: &[[f32; TERRAIN_LAYERS]]) {
        let now = self.rules_over(over);
        for (((x, z), now), before) in over.points().zip(now).zip(before) {
            let free = 1.0 - f32::from(self.painted_at(x, z)) / 255.0;
            if free >= 1.0 {
                self.put_weights(x, z, now);
            } else if free > 0.0 && now != *before {
                let is = self.weights_at(x, z);
                self.put_weights(
                    x,
                    z,
                    std::array::from_fn(|i| f32::from(is[i]) / 255.0 + free * (now[i] - before[i])),
                );
            }
        }
    }

    /// A copy of what is at grid points `ground` and weight points
    /// `weights`: to put back later with [`swap`](Self::swap).
    #[must_use]
    pub fn patch(&self, ground: GridRect, weights: GridRect) -> TerrainPatch {
        let ground = ground.within(self.n);
        let weights = weights.within(self.side);
        let rows =
            |rect: GridRect, side: usize| (rect.z0..rect.z1).map(move |z| z * side + rect.x0..z * side + rect.x1);
        let mut patch = TerrainPatch {
            ground,
            heights: Vec::with_capacity(ground.len()),
            holes: Vec::new(),
            weights,
            shares: Vec::new(),
            painted: Vec::new(),
        };
        if !ground.is_empty() {
            for row in rows(ground, self.n) {
                patch.heights.extend_from_slice(&self.heights[row.clone()]);
                if !self.holes.is_empty() {
                    patch.holes.extend_from_slice(&self.holes[row]);
                }
            }
        }
        if !weights.is_empty() {
            for image in &self.weights {
                for row in rows(weights, self.side) {
                    patch.shares.extend_from_slice(&image[row.start * 4..row.end * 4]);
                }
            }
            if !self.painted.is_empty() {
                for row in rows(weights, self.side) {
                    patch.painted.extend_from_slice(&self.painted[row]);
                }
            }
        }
        patch
    }

    /// Puts `patch` where it was taken from and leaves in it what was
    /// there: swapping it again takes that back.
    ///
    /// ```
    /// use ponko::terrain::{GridRect, TerrainMap};
    /// let mut map = TerrainMap::flat(9, 8.0, 0.0..=10.0, 1.0);
    /// let mut before = map.patch(GridRect::new(2, 2, 5, 5), GridRect::default());
    /// map.set_height(3, 3, 9.0);
    /// map.swap(&mut before);
    /// assert!((map.height(3, 3) - 1.0).abs() < 0.001, "as it was");
    /// map.swap(&mut before);
    /// assert!((map.height(3, 3) - 9.0).abs() < 0.001, "and changed again");
    /// ```
    ///
    /// # Panics
    /// If the patch is of a terrain with other numbers of points or layers.
    pub fn swap(&mut self, patch: &mut TerrainPatch) {
        assert!(
            self.fits(patch),
            "ponko: TerrainMap::swap: the patch is of a terrain with other points or layers"
        );
        let now = self.patch(patch.ground, patch.weights);
        self.put(patch);
        *patch = now;
    }

    /// Whether `patch` is of a terrain like this one, with as many points
    /// and layers: what [`swap`](Self::swap) takes.
    #[must_use]
    pub fn fits(&self, patch: &TerrainPatch) -> bool {
        patch.ground.within(self.n) == patch.ground
            && patch.weights.within(self.side) == patch.weights
            && patch.heights.len() == patch.ground.len()
            && patch.shares.len() == patch.weights.len() * 4 * self.weights.len()
    }

    fn put(&mut self, patch: &TerrainPatch) {
        let (ground, weights) = (patch.ground, patch.weights);
        let width = ground.x1.saturating_sub(ground.x0);
        if !ground.is_empty() {
            if !patch.holes.is_empty() && self.holes.is_empty() {
                self.holes = vec![0; self.n * self.n];
            }
            for (k, z) in (ground.z0..ground.z1).enumerate() {
                let to = z * self.n + ground.x0..z * self.n + ground.x1;
                self.heights[to.clone()].copy_from_slice(&patch.heights[k * width..(k + 1) * width]);
                if !patch.holes.is_empty() {
                    self.holes[to].copy_from_slice(&patch.holes[k * width..(k + 1) * width]);
                } else if !self.holes.is_empty() {
                    self.holes[to].fill(0);
                }
            }
            self.changes.ground = self.changes.ground.union(ground);
        }
        let width = weights.x1.saturating_sub(weights.x0);
        if !weights.is_empty() && self.side > 0 {
            if !patch.painted.is_empty() && self.painted.is_empty() {
                self.painted = vec![0; self.side * self.side];
            }
            for (image, from) in self.weights.iter_mut().zip(patch.shares.chunks(weights.len() * 4)) {
                for (k, z) in (weights.z0..weights.z1).enumerate() {
                    let to = (z * self.side + weights.x0) * 4..(z * self.side + weights.x1) * 4;
                    image[to].copy_from_slice(&from[k * width * 4..(k + 1) * width * 4]);
                }
            }
            for (k, z) in (weights.z0..weights.z1).enumerate() {
                let to = z * self.side + weights.x0..z * self.side + weights.x1;
                if !patch.painted.is_empty() {
                    self.painted[to].copy_from_slice(&patch.painted[k * width..(k + 1) * width]);
                } else if !self.painted.is_empty() {
                    self.painted[to].fill(0);
                }
            }
            self.changes.weights = self.changes.weights.union(weights);
        }
    }

    /// Takes over from `other` what lies at grid points `ground` and weight
    /// points `weights`; all of it where the two have other sizes, limits
    /// or layers.
    pub fn take_from(&mut self, other: &TerrainMap, ground: GridRect, weights: GridRect) {
        if self.n == other.n && self.side == other.side && self.weights.len() == other.weights.len() {
            if self.json != other.json {
                let (a, b) = (&self.json, &other.json);
                if (a.low, a.high, a.size) != (b.low, b.high, b.size) {
                    self.heights.copy_from_slice(&other.heights);
                    self.changes.ground = self.all();
                }
                self.changes.layers |= a.layers != b.layers || a.roughness != b.roughness;
                self.json = other.json.clone();
            }
            self.put(&other.patch(ground, weights));
            return;
        }
        let beside = std::mem::take(&mut self.beside);
        *self = other.clone();
        self.beside = if self.n == other.n { beside } else { Default::default() };
        self.changes = Changes {
            ground: self.all(),
            weights: self.all_weights(),
            layers: true,
        };
    }

    /// Weight image `image` (layers 4 × that and the next three), RGBA, over `rect`.
    pub(crate) fn weight_pixels(&self, image: usize, rect: GridRect) -> Vec<u8> {
        let mut out = Vec::with_capacity(rect.len() * 4);
        for z in rect.z0..rect.z1 {
            let row = z * self.side;
            out.extend_from_slice(&self.weights[image][(row + rect.x0) * 4..(row + rect.x1) * 4]);
        }
        out
    }

    /// Adds, for each weight point of `rows`, the layer that shows most: the
    /// first of two that are as strong.
    #[cfg(feature = "physics3d")]
    pub(crate) fn strongest_layers(&self, rows: std::ops::Range<usize>, to: &mut Vec<u8>) {
        let count = self.layers().len();
        for z in rows {
            for x in 0..self.side {
                let weights = self.weights_at(x, z);
                let most = (0..count).rev().max_by_key(|&layer| weights[layer]);
                to.push(most.unwrap_or(0) as u8);
            }
        }
    }

    pub(crate) fn weight_images(&self) -> &[Vec<u8>] {
        &self.weights
    }

    /// The heights in world units, not a number where there is a hole, of rows `rows`.
    #[cfg(any(test, feature = "physics3d"))]
    pub(crate) fn world_heights(&self, rows: std::ops::Range<usize>) -> impl Iterator<Item = f32> + '_ {
        let (low, span) = (self.json.low, (self.json.high - self.json.low) / 65535.0);
        let range = rows.start * self.n..rows.end * self.n;
        let holes = self.holes.get(range.clone()).unwrap_or(&[]);
        self.heights[range].iter().enumerate().map(move |(k, &h)| {
            if holes.get(k).is_some_and(|&h| h != 0) {
                f32::NAN
            } else {
                low + f32::from(h) * span
            }
        })
    }

    pub(crate) fn take_changes(&mut self) -> Changes {
        std::mem::take(&mut self.changes)
    }
}

/// Which pictures [`TerrainMap::files_of`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::exhaustive_structs)]
pub struct Parts {
    /// The heights and the holes.
    pub ground: bool,
    /// The layers' weights and what is painted by hand.
    pub weights: bool,
}

impl Parts {
    /// All of them.
    pub const ALL: Self = Self {
        ground: true,
        weights: true,
    };
}

/// A piece of a [`TerrainMap`], from [`TerrainMap::patch`]: enough to put a
/// change back.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainPatch {
    ground: GridRect,
    heights: Vec<u16>,
    holes: Vec<u8>,
    weights: GridRect,
    shares: Vec<u8>,
    painted: Vec<u8>,
}

impl TerrainPatch {
    /// The grid points it is of.
    #[must_use]
    pub fn ground(&self) -> GridRect {
        self.ground
    }

    /// The weight points it is of.
    #[must_use]
    pub fn weights(&self) -> GridRect {
        self.weights
    }

    /// How many bytes it takes.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.heights.len() * 2 + self.holes.len() + self.shares.len() + self.painted.len()
    }
}

fn code(height: f32, low: f32, high: f32) -> u16 {
    ((height - low) / (high - low) * 65535.0 + 0.5).clamp(0.0, 65535.0) as u16
}

/// -1 to 1 from three numbers.
fn scramble(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(y.wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// A 16-bit greyscale PNG of `n` × `n` heights.
pub(crate) fn encode_grey16(n: usize, heights: &[u16]) -> Vec<u8> {
    encode_grey16_wide([n; 2], heights)
}

/// A 16-bit greyscale PNG of so many pixels across and down.
pub(super) fn encode_grey16_wide(size: [usize; 2], values: &[u16]) -> Vec<u8> {
    let bytes: Vec<u8> = values.iter().flat_map(|h| h.to_be_bytes()).collect();
    encode(size, png::ColorType::Grayscale, png::BitDepth::Sixteen, &bytes)
}

/// An 8-bit greyscale PNG of so many pixels across and down.
pub(super) fn encode_grey8(size: [usize; 2], values: &[u8]) -> Vec<u8> {
    encode(size, png::ColorType::Grayscale, png::BitDepth::Eight, values)
}

fn encode(size: [usize; 2], color: png::ColorType, depth: png::BitDepth, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size[0] as u32, size[1] as u32);
    encoder.set_color(color);
    encoder.set_depth(depth);
    encoder.set_compression(png::Compression::Fast);
    let written = encoder.write_header().and_then(|mut w| w.write_image_data(bytes));
    // Into memory, and as many bytes as the size says.
    debug_assert!(written.is_ok(), "ponko: a terrain picture didn't encode: {written:?}");
    out
}

impl TerrainJson {
    pub(crate) fn new(size: f32, low: f32, high: f32) -> Self {
        Self {
            format: TERRAIN_FORMAT.into(),
            version: 1,
            size,
            heights: String::new(),
            low,
            high,
            holes: None,
            layers: Vec::new(),
            weights: Vec::new(),
            painted: None,
            roughness: 0.9,
        }
    }

    pub(crate) fn check_rules(&self) -> Result<(), String> {
        for layer in &self.layers {
            if let Some(rule) = &layer.rule {
                rule.check().map_err(|e| format!("layer \"{}\": {e}", layer.texture))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bumpy() -> TerrainMap {
        let mut map = TerrainMap::flat(33, 64.0, -5.0..=20.0, 0.0);
        for (x, z) in map.all().points() {
            map.set_height(x, z, (x as f32 * 0.5).sin() * 4.0 + (z as f32 * 0.3).cos() * 3.0);
        }
        map
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let mut map = bumpy();
        map.set_hole(5, 6, true);
        map.set_layers(vec![
            TerrainLayer::new("grass.png"),
            TerrainLayer::new("rock.png").with_rule(TerrainRule::steeper_than(30.0)),
        ])
        .unwrap();
        map.set_painted_at(3, 3, 255);
        let files = map.files("t/hill.json");
        let text = String::from_utf8(files.last().unwrap().1.clone()).unwrap();
        let mut read = |name: &str| Ok(files.iter().find(|(n, _)| n == name).unwrap().1.clone());
        let back = TerrainMap::read("t/hill.json", &text, &mut read).unwrap();
        assert_eq!(back.heights, map.heights);
        assert_eq!(back.holes, map.holes);
        assert_eq!(back.weights, map.weights);
        assert_eq!(back.painted, map.painted);
        assert_eq!(back.json.layers, map.json.layers);
    }

    #[test]
    fn rays_meet_the_ground_where_its_heights_are() {
        let map = bumpy();
        for (k, &(x, z)) in [(3.3f32, 7.1f32), (31.0, 31.0), (60.2, 2.9), (0.0, 64.0)]
            .iter()
            .enumerate()
        {
            let to = Vec3::new(x, map.height_at(x, z).unwrap(), z);
            // Steep enough that nothing stands in between.
            let from = to + Vec3::new(k as f32 - 1.0, 30.0, 2.0);
            let along = map.cast_ray(from, to - from, 2.0).unwrap();
            assert!((along - 1.0).abs() < 1e-3, "{along} at {to}");
        }
        assert_eq!(map.cast_ray(Vec3::new(-1.0, 30.0, 5.0), Vec3::NEG_Y, 100.0), None);
        let mut holed = map.clone();
        holed.set_hole(16, 16, true);
        assert_eq!(holed.cast_ray(Vec3::new(32.0, 30.0, 32.0), Vec3::NEG_Y, 100.0), None);
        assert_eq!(holed.height_at(32.0, 32.0), None);
    }

    #[test]
    fn a_rule_leaves_alone_what_is_painted() {
        let mut map = TerrainMap::flat(17, 16.0, 0.0..=40.0, 0.0);
        let rock = TerrainLayer::new("rock.png").with_rule(TerrainRule::steeper_than(40.0));
        map.set_layers(vec![
            TerrainLayer::new("grass.png"),
            rock,
            TerrainLayer::new("sand.png"),
        ])
        .unwrap();
        map.set_weights_at(8, 8, [0, 0, 255, 0, 0, 0, 0, 0]);
        map.set_painted_at(8, 8, 255);
        let over = map.all_weights();
        let before = map.rules_over(over);
        for (x, z) in map.all().points() {
            map.set_height(x, z, x as f32 * 2.0);
        }
        map.follow_rules(over, &before);
        assert_eq!(map.weights_at(8, 8)[..3], [0, 0, 255], "painted by hand");
        assert_eq!(map.weights_at(4, 8)[..3], [0, 255, 0], "as the rule says");
    }

    #[test]
    fn slopes_run_on_into_the_neighbour() {
        let mut map = TerrainMap::flat(5, 4.0, 0.0..=10.0, 1.0);
        // Heights are kept in 16 bits: 10 m in steps of 0.15 mm.
        assert!((map.reach(-1, 2) - 1.0).abs() < 1e-3);
        map.set_beside(Side::West, vec![3.0; 5]);
        assert!((map.reach(-1, 2) - 3.0).abs() < 1e-3);
        assert!((map.slope(0.0, 2.0) - 45.0).abs() < 0.1, "from 3 down to 1 over 2");
    }
}
