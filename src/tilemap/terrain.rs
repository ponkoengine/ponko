//! Terrains: ground, walls, water and roads whose borders and corners are
//! chosen by themselves, from tiles that say what is on each of their sides.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use glam::{IVec2, ivec2};
use serde_json::Value;

use super::TileMap;
use super::level::{flag, num, num_or, parse_color, text};
use crate::color::Color;

/// What the tiles of a [`TerrainSet`] show at their border.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TerrainKind {
    /// Which terrain is in each corner: grounds that blend into each other,
    /// with 16 tiles for two of them. A painted cell has its four corners in
    /// that terrain, so the border runs through the cells around it.
    Corners,
    /// Whether it goes on at each side: roads, fences and pipes, with 16
    /// tiles.
    Edges,
    /// Sides and corners: ground and walls whose border is in their own
    /// cells, with 47 tiles.
    #[default]
    Both,
}

impl TerrainKind {
    /// What a tile with this border ([`TerrainMarks::around`]) is itself,
    /// unless the set says something else.
    #[must_use]
    pub fn middle(self, around: &[u8; 8]) -> u8 {
        let count = |mark: u8, step: usize| (step..8).step_by(2).filter(|&i| around[i] == mark).count();
        let most = |step: usize| {
            let marks = (step..8).step_by(2).map(|i| around[i]).filter(|&mark| mark != 0);
            marks.max_by_key(|&mark| (count(mark, step), std::cmp::Reverse(mark)))
        };
        match self {
            Self::Corners => most(1),
            Self::Edges => most(0),
            Self::Both => {
                // It is in a corner only where it is at both sides of it too.
                let can = |mark: u8| {
                    (1..8)
                        .step_by(2)
                        .filter(|&i| around[i] == mark)
                        .all(|i| around[i - 1] == mark && around[(i + 1) % 8] == mark)
                };
                let sides = || (0..8).step_by(2).map(|i| around[i]).filter(|&mark| mark != 0);
                sides()
                    .filter(|&mark| can(mark))
                    .min()
                    .or_else(|| most(0))
                    .or_else(|| most(1))
            }
        }
        .unwrap_or(0)
    }
}

/// One ground of a [`TerrainSet`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Terrain {
    /// What it is called: `"grass"`.
    pub name: String,
    /// The color it is marked with in an editor.
    pub color: Color,
    /// The tile that stands for it in lists.
    pub tile: Option<u32>,
}

/// What is where on a tile: 0 for nothing, else the number of a terrain in
/// [`TerrainSet::terrains`], counted from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainMarks {
    /// What the tile itself is.
    pub middle: u8,
    /// What its border touches, clockwise from the top: up, up right, right,
    /// down right, down, down left, left, up left.
    pub around: [u8; 8],
}

impl TerrainMarks {
    /// Where the cells of [`around`](Self::around) are.
    pub const PLACES: [IVec2; 8] = [
        ivec2(0, -1),
        ivec2(1, -1),
        ivec2(1, 0),
        ivec2(1, 1),
        ivec2(0, 1),
        ivec2(-1, 1),
        ivec2(-1, 0),
        ivec2(-1, -1),
    ];

    /// Those of the tile when it is flipped as [`TileMap::FLIP_X`] and the
    /// others say.
    #[must_use]
    pub fn flipped(self, flip: u8) -> Self {
        let mut around = self.around;
        let mut turn = |to: fn(usize) -> usize| {
            let was = around;
            for (i, mark) in was.into_iter().enumerate() {
                around[to(i)] = mark;
            }
        };
        if flip & TileMap::FLIP_DIAGONAL != 0 {
            turn(|i| (14 - i) % 8);
        }
        if flip & TileMap::FLIP_X != 0 {
            turn(|i| (8 - i) % 8);
        }
        if flip & TileMap::FLIP_Y != 0 {
            turn(|i| (12 - i) % 8);
        }
        Self { around, ..self }
    }
}

/// What a cell holds, for [`TerrainSet::paint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainCell {
    /// It isn't on the map.
    Outside,
    /// No tile.
    Empty,
    /// A tile of another tileset, which stays unless it is painted over.
    Other,
    /// A tile of the set's tileset, and its flips.
    Tile(u32, u8),
}

/// A cell that [`TerrainSet::paint`] changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainChange {
    /// Which cell.
    pub cell: IVec2,
    /// Its tile and flips now; `None` empties it.
    pub tile: Option<(u32, u8)>,
    /// Whether the tile is right on all sides. If the set has none that is,
    /// the nearest one is taken.
    pub fits: bool,
}

/// A tile that can be chosen, one way round.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    id: u32,
    flip: u8,
    marks: TerrainMarks,
    weight: f32,
}

/// Terrains whose tiles join up: a "terrain set" (or Wang set) of Tiled, as
/// one of [`Tileset::terrains`](super::Tileset::terrains).
///
/// Which tile a cell gets depends only on the terrains around it, so the
/// same shape looks the same in whatever order it was painted. Where several
/// tiles fit, the place of the cell and their weights decide.
/// [`Ctx::paint_level_terrain`](crate::ctx::Ctx::paint_level_terrain) uses
/// it in a running game.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct TerrainSet {
    /// What it is called.
    pub name: String,
    /// What its tiles show at their border.
    pub kind: TerrainKind,
    /// The terrains, at most 254.
    pub terrains: Vec<Terrain>,
    /// What is on each tile of the set.
    pub tiles: BTreeMap<u32, TerrainMarks>,
    /// Whether a terrain goes on past the edge of the map: there is no border
    /// then. Tiled files can say no with the property `edge_is_empty`.
    pub goes_on: bool,
    choices: Vec<Choice>,
    /// Flipped tiles are only for where no other one fits.
    prefers_plain: bool,
    /// Which terrains have a tile that shows both; 0 is nothing.
    pairs: BTreeSet<(u8, u8)>,
}

/// Stands for a corner that may be anything.
const ANY: u8 = 255;

/// The corners in [`TerrainMarks::around`], and where they are from the top
/// left one.
const CORNERS: [(usize, IVec2); 4] = [(7, ivec2(0, 0)), (1, ivec2(1, 0)), (3, ivec2(1, 1)), (5, ivec2(0, 1))];

impl TerrainSet {
    /// The property of a set in a Tiled file that says what is in the middle
    /// of tiles where the border doesn't say it: `"46=1 47=2"`.
    pub const MIDDLES: &'static str = "middles";

    /// The terrain sets of a tileset as Tiled's JSON has it.
    #[must_use]
    pub fn from_tiled(tileset: &Value) -> Vec<Self> {
        let sets = tileset["wangsets"].as_array().into_iter().flatten();
        let weights: HashMap<u32, f32> = (tileset["tiles"].as_array().into_iter().flatten())
            .filter_map(|tile| Some((num(tile, "id")? as u32, num(tile, "probability")? as f32)))
            .collect();
        let ways = &tileset["transformations"];
        let (x, y, turn) = (
            flag(ways, "hflip", false),
            flag(ways, "vflip", false),
            flag(ways, "rotate", false),
        );
        let flips: Vec<u8> = (0..8)
            .filter(|flip| match (flip & TileMap::FLIP_DIAGONAL != 0, turn) {
                (true, false) => false,
                // Turned but not mirrored, or mirrored too.
                (diagonal, true) => {
                    let mirrored = (flip & 3).count_ones() % 2 == u32::from(!diagonal);
                    !mirrored || x || y
                }
                (false, false) => (flip & TileMap::FLIP_X == 0 || x) && (flip & TileMap::FLIP_Y == 0 || y),
            })
            .collect();
        let prefers_plain = flag(ways, "preferuntransformed", false);
        sets.map(|set| Self {
            prefers_plain,
            ..Self::read(set, &weights, &flips)
        })
        .collect()
    }

    fn read(set: &Value, weights: &HashMap<u32, f32>, flips: &[u8]) -> Self {
        let kind = match text(set, "type") {
            "corner" => TerrainKind::Corners,
            "edge" => TerrainKind::Edges,
            _ => TerrainKind::Both,
        };
        let colors = set["colors"].as_array().into_iter().flatten().take(254);
        let mut terrain_weights = vec![1.0];
        let terrains: Vec<Terrain> = colors
            .map(|color| {
                terrain_weights.push(num_or(color, "probability", 1.0) as f32);
                Terrain {
                    name: text(color, "name").to_string(),
                    color: parse_color(text(color, "color")).unwrap_or(Color::WHITE),
                    tile: num(color, "tile").filter(|tile| *tile >= 0.0).map(|tile| tile as u32),
                }
            })
            .collect();
        let known = |mark: u64| {
            u8::try_from(mark)
                .ok()
                .filter(|&mark| usize::from(mark) <= terrains.len())
        };
        let mut tiles = BTreeMap::new();
        for tile in set["wangtiles"].as_array().into_iter().flatten() {
            let Some(id) = num(tile, "tileid").filter(|id| *id >= 0.0) else {
                continue;
            };
            let mut around = [0; 8];
            for (to, mark) in around.iter_mut().zip(tile["wangid"].as_array().into_iter().flatten()) {
                *to = mark.as_u64().and_then(known).unwrap_or(0);
            }
            // What the kind doesn't look at.
            for (i, mark) in around.iter_mut().enumerate() {
                let corner = i % 2 == 1;
                if kind == TerrainKind::Corners && !corner || kind == TerrainKind::Edges && corner {
                    *mark = 0;
                }
            }
            let middle = kind.middle(&around);
            tiles.insert(id as u32, TerrainMarks { middle, around });
        }
        let property = |name: &str| {
            let list = set["properties"].as_array().into_iter().flatten();
            list.filter(|p| text(p, "name") == name).map(|p| &p["value"]).next()
        };
        for said in property(Self::MIDDLES).and_then(Value::as_str).unwrap_or("").split(' ') {
            let Some((id, middle)) = said.split_once('=') else {
                continue;
            };
            if let (Ok(id), Some(middle)) = (id.parse::<u32>(), middle.parse().ok().and_then(known)) {
                tiles.entry(id).or_insert_with(TerrainMarks::default).middle = middle;
            }
        }
        tiles.retain(|_, marks| *marks != TerrainMarks::default());
        let mut out = Self {
            name: text(set, "name").to_string(),
            kind,
            terrains,
            tiles,
            goes_on: property("edge_is_empty").and_then(Value::as_bool) != Some(true),
            ..Self::default()
        };
        let mut seen = HashSet::new();
        for (&id, marks) in &out.tiles {
            let weight = weights.get(&id).copied().unwrap_or(1.0).max(0.0);
            let weight = weight * terrain_weights[usize::from(marks.middle)].max(0.0);
            seen.clear();
            for &flip in flips {
                let marks = marks.flipped(flip);
                if seen.insert(marks) {
                    let choice = Choice {
                        id,
                        flip,
                        marks,
                        weight,
                    };
                    out.choices.push(choice);
                }
            }
            for (i, &a) in marks.around.iter().enumerate() {
                if kind == TerrainKind::Corners {
                    if i % 2 == 1 {
                        for (j, _) in CORNERS {
                            out.pairs.extend([(a, marks.around[j]), (marks.around[j], a)]);
                        }
                    }
                } else if i % 2 == 0 || kind == TerrainKind::Both {
                    out.pairs.extend([(a, marks.middle), (marks.middle, a)]);
                }
            }
        }
        out
    }

    /// The number of the terrain called `name`, for [`paint`](Self::paint).
    #[must_use]
    pub fn terrain(&self, name: &str) -> Option<u8> {
        let at = self.terrains.iter().position(|terrain| terrain.name == name)?;
        u8::try_from(at + 1).ok()
    }

    /// What has to change for `cells` to be `terrain` (its number, counted
    /// from 1; 0 takes away what is there): they themselves and the borders
    /// around them. With `alone` only they change. `at` says what a cell
    /// holds now.
    ///
    /// Two terrains that no tile shows together get a third one in between,
    /// if there is one that goes with both.
    #[must_use]
    pub fn paint(
        &self,
        cells: &[IVec2],
        terrain: u8,
        alone: bool,
        at: impl Fn(IVec2) -> TerrainCell,
    ) -> Vec<TerrainChange> {
        if usize::from(terrain) > self.terrains.len() {
            return Vec::new();
        }
        // Without a border to nothing, a hole is just a hole.
        let alone = alone || terrain == 0 && !self.pairs.iter().any(|&(a, b)| a != 0 && b == 0);
        let mut painting = Painting {
            set: self,
            at,
            new: HashMap::new(),
            painted: cells.iter().copied().collect(),
            picks: HashMap::new(),
        };
        painting.start(terrain, alone);
        let mut cells: Vec<IVec2> = if alone {
            painting.painted.iter().copied().collect()
        } else {
            painting.around()
        };
        cells.sort_unstable_by_key(|cell| (cell.y, cell.x));
        cells.into_iter().filter_map(|cell| painting.change(cell)).collect()
    }

    /// The marks of tiles that would be needed and that the set doesn't
    /// have, for all terrains that its tiles are of.
    #[must_use]
    pub fn missing(&self) -> Vec<TerrainMarks> {
        let has: HashSet<TerrainMarks> = self.choices.iter().map(|choice| self.plain(choice.marks)).collect();
        let mut out = Vec::new();
        if self.kind == TerrainKind::Corners {
            for &(a, b) in self.pairs.iter().filter(|(a, b)| a < b) {
                for mask in 0..16 {
                    let mut around = [0; 8];
                    for (n, (i, _)) in CORNERS.into_iter().enumerate() {
                        around[i] = if mask >> n & 1 == 1 { b } else { a };
                    }
                    let marks = self.plain(TerrainMarks { middle: 0, around });
                    if around != [0; 8] && !has.contains(&marks) && !out.contains(&marks) {
                        out.push(marks);
                    }
                }
            }
            return out;
        }
        for own in 1..=self.terrains.len() as u8 {
            let of = || self.choices.iter().filter(|choice| choice.marks.middle == own);
            let others: BTreeSet<u8> = of()
                .flat_map(|c| self.plain(c.marks).around)
                .filter(|&m| m != own && m != ANY)
                .collect();
            for other in others {
                for mask in 0..=255_u8 {
                    let around = std::array::from_fn(|i| if mask >> i & 1 == 1 { own } else { other });
                    let marks = self.plain(TerrainMarks { middle: own, around });
                    // The corners that nothing asks for are said once.
                    let again = (0..8).any(|i| marks.around[i] == ANY && around[i] == own);
                    if !again && !has.contains(&marks) {
                        out.push(marks);
                    }
                }
            }
        }
        out
    }

    /// `marks` without what the choice doesn't look at.
    fn plain(&self, mut marks: TerrainMarks) -> TerrainMarks {
        if self.kind == TerrainKind::Corners {
            marks.middle = 0;
            return marks;
        }
        let around = marks.around;
        for i in (1..8).step_by(2) {
            let within = around[i - 1] == marks.middle && around[(i + 1) % 8] == marks.middle;
            if self.kind == TerrainKind::Edges || !within {
                marks.around[i] = ANY;
            }
        }
        marks
    }

    /// How far a tile is from what is wanted; `None` if it is something else.
    fn cost(&self, marks: &TerrainMarks, wanted: &TerrainMarks) -> Option<u32> {
        let pairs = || marks.around.iter().zip(&wanted.around);
        if self.kind == TerrainKind::Corners {
            return Some(pairs().filter(|(a, b)| a != b).count() as u32 * 4);
        }
        let own = wanted.middle;
        (marks.middle == own).then(|| {
            let one = |(i, (&a, &b)): (usize, (&u8, &u8))| match (a == own, b == own) {
                _ if b == ANY || a == b => 0,
                (true, false) | (false, true) if i % 2 == 0 => 16,
                (true, false) | (false, true) => 4,
                _ => 1,
            };
            pairs().enumerate().map(one).sum()
        })
    }

    /// The way from terrain `from` to each other one over tiles that show
    /// both, as the one before it; never through nothing.
    fn ways(&self, from: u8) -> Vec<Option<u8>> {
        let mut before = vec![None; self.terrains.len() + 1];
        let mut next = VecDeque::from([from]);
        while let Some(at) = next.pop_front() {
            if at == 0 && from != 0 {
                continue;
            }
            for &(_, to) in self.pairs.range((at, 0)..=(at, u8::MAX)) {
                if to != from && before[usize::from(to)].is_none() {
                    before[usize::from(to)] = Some(at);
                    next.push_back(to);
                }
            }
        }
        before
    }
}

/// A number from 0 up to 1 that depends on the cell alone.
pub(super) fn chance(cell: IVec2) -> f32 {
    let mut n = (cell.x as u32).wrapping_mul(0x9E37_79B1) ^ (cell.y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / (1 << 24) as f32
}

/// The tiles for one border, with the sum of the weights up to each, and
/// whether they fit.
type Pick = (Vec<(u32, u8, f32)>, bool);

struct Painting<'s, F> {
    set: &'s TerrainSet,
    at: F,
    /// What changes: the terrain of cells, or, for a set of corners, that of
    /// the corners between them, by the cell they are the top left one of.
    new: HashMap<IVec2, u8>,
    painted: HashSet<IVec2>,
    picks: HashMap<TerrainMarks, Pick>,
}

impl<F: Fn(IVec2) -> TerrainCell> Painting<'_, F> {
    fn corners(&self) -> bool {
        self.set.kind == TerrainKind::Corners
    }

    fn marks(&self, cell: IVec2) -> Option<TerrainMarks> {
        match (self.at)(cell) {
            TerrainCell::Tile(id, flip) => Some(self.set.tiles.get(&id)?.flipped(flip)),
            _ => None,
        }
    }

    /// The terrain there was at a cell, or at a corner.
    fn was(&self, place: IVec2) -> u8 {
        if !self.corners() {
            return self.marks(place).map_or(0, |marks| marks.middle);
        }
        // What most of the tiles around it say.
        let mut said = [0_u8; 4];
        let mut n = 0;
        for (i, by) in CORNERS {
            if let Some(marks) = self.marks(place - by) {
                said[n] = marks.around[i];
                n += 1;
            }
        }
        let said = &said[..n];
        let count = |mark: u8| said.iter().filter(|&&other| other == mark).count();
        let most = said
            .iter()
            .copied()
            .max_by_key(|&mark| (count(mark), std::cmp::Reverse(mark)));
        most.unwrap_or(0)
    }

    fn is(&self, place: IVec2) -> u8 {
        self.new.get(&place).copied().unwrap_or_else(|| self.was(place))
    }

    /// Changes the painted places, and what is in the way around them.
    fn start(&mut self, terrain: u8, alone: bool) {
        for &cell in &self.painted {
            if self.set.kind == TerrainKind::Corners {
                for (_, by) in CORNERS {
                    self.new.insert(cell + by, terrain);
                }
            } else {
                self.new.insert(cell, terrain);
            }
        }
        if alone {
            return;
        }
        let before = self.set.ways(terrain);
        // From here to there, both included.
        let way = |to: u8| {
            let mut way = vec![to];
            while let Some(at) = way.last().and_then(|&at| before[usize::from(at)]) {
                way.push(at);
            }
            way.reverse();
            way
        };
        let ways: Vec<Vec<u8>> = (0..before.len()).map(|to| way(to as u8)).collect();
        if ways.iter().all(|way| way.len() < 3) {
            return;
        }
        let mut ring: Vec<IVec2> = self.new.keys().copied().collect();
        let mut seen: HashSet<IVec2> = ring.iter().copied().collect();
        for far in 1..before.len() {
            let mut next = Vec::new();
            for place in ring {
                for by in TerrainMarks::PLACES {
                    let place = place + by;
                    if !seen.insert(place) {
                        continue;
                    }
                    let way = &ways[usize::from(self.was(place))];
                    let free = self.corners() || !matches!((self.at)(place), TerrainCell::Other | TerrainCell::Outside);
                    if way.len() > far + 1 && free {
                        self.new.insert(place, way[far]);
                        next.push(place);
                    }
                }
            }
            ring = next;
        }
    }

    /// The cells whose border may change.
    fn around(&self) -> Vec<IVec2> {
        let mut out = HashSet::new();
        for &place in self.new.keys() {
            if self.corners() {
                out.extend(CORNERS.map(|(_, by)| place - by));
            } else {
                out.insert(place);
                out.extend(TerrainMarks::PLACES.map(|by| place + by));
            }
        }
        out.into_iter().collect()
    }

    /// What a cell should show, if places are what `of` says.
    fn wanted(&self, cell: IVec2, of: impl Fn(IVec2) -> u8) -> TerrainMarks {
        let mut around = [0; 8];
        if self.corners() {
            for (i, by) in CORNERS {
                around[i] = of(cell + by);
            }
            return TerrainMarks { middle: 0, around };
        }
        let middle = of(cell);
        for (mark, by) in around.iter_mut().zip(TerrainMarks::PLACES) {
            let goes_on = self.set.goes_on && (self.at)(cell + by) == TerrainCell::Outside;
            *mark = if goes_on { middle } else { of(cell + by) };
        }
        self.set.plain(TerrainMarks { middle, around })
    }

    fn change(&mut self, cell: IVec2) -> Option<TerrainChange> {
        let holds = (self.at)(cell);
        let painted = self.painted.contains(&cell);
        if holds == TerrainCell::Outside {
            return None;
        }
        let wanted = self.wanted(cell, |place| self.is(place));
        let empty = wanted.middle == 0
            && wanted
                .around
                .iter()
                .all(|&mark| mark == 0 || mark == ANY || !self.corners());
        let own = self.marks(cell).is_some();
        // A cell of its own that nobody painted: the way to a third terrain.
        let filled = self.new.contains_key(&cell) && !self.corners();
        if !painted && !filled {
            // The border of a set with corners may reach into empty cells.
            let shown = |mark: &u8| *mark != 0 && self.set.pairs.contains(&(*mark, 0));
            let fades = || holds == TerrainCell::Empty && self.corners() && wanted.around.iter().any(shown);
            if !own && !fades() {
                return None;
            }
            // What was put here by hand stays while nothing around changes.
            if own && self.wanted(cell, |place| self.was(place)) == wanted {
                return None;
            }
        }
        if empty {
            let gone = painted || own;
            return gone.then_some(TerrainChange {
                cell,
                tile: None,
                fits: true,
            });
        }
        let (tiles, fits) = self.picks.entry(wanted).or_insert_with(|| pick(self.set, &wanted));
        if !own && !painted && !*fits {
            return None;
        }
        let sum = tiles.last()?.2;
        let at = chance(cell) * sum;
        let tile = tiles.iter().find(|tile| at < tile.2).or(tiles.last())?;
        Some(TerrainChange {
            cell,
            tile: Some((tile.0, tile.1)),
            fits: *fits,
        })
    }
}

/// The tiles that are nearest to what is wanted.
fn pick(set: &TerrainSet, wanted: &TerrainMarks) -> Pick {
    let costs = || {
        set.choices
            .iter()
            .filter_map(|choice| Some((set.cost(&choice.marks, wanted)?, choice)))
    };
    let Some(least) = costs().map(|(cost, _)| cost).min() else {
        return (Vec::new(), false);
    };
    let mut sum = 0.0;
    let mut tiles: Vec<(u32, u8, f32)> = Vec::new();
    let plain = set.prefers_plain && costs().any(|(cost, choice)| cost == least && choice.flip == 0);
    for (_, choice) in costs().filter(|(cost, choice)| *cost == least && !(plain && choice.flip != 0)) {
        sum += choice.weight;
        tiles.push((choice.id, choice.flip, sum));
    }
    (tiles, least < 4)
}
