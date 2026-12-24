//! One stroke over the ground: how the heights and the layers change under
//! the brush, and what it takes to put that back.
//!
//! It works in numbers with a fraction of its own, as the terrain's steps are
//! coarser than what a slow hand adds in a frame, and everything that takes
//! time goes by seconds, not by frames.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec2, IVec2, dvec2, ivec2};
use ponko::terrain::{GridRect, TerrainMap, TerrainPatch};

use super::field::{Area, Field};
use super::form::{Heights, Press};
use super::store::{self, Change};
use super::{Brush, Mode};
use crate::document::{Document, Tx};
use crate::maps;

/// How many points a block of the ground has along a side: what a stroke
/// keeps is these.
const BLOCK: i32 = 64;
/// The layers a terrain can have.
const LAYERS: usize = TerrainMap::MAX_LAYERS;

/// Heights in the world of one block; not a number where there is no ground.
struct Block {
    before: Vec<f32>,
    now: Vec<f32>,
}

/// Weights of one block of one tile.
struct Shares {
    rect: GridRect,
    before: Vec<[u8; LAYERS]>,
    painted: Vec<u8>,
    /// What the rules said before the stroke, where some of it was painted.
    rules: Option<Vec<[f32; LAYERS]>>,
    /// How much of the stroke's paint is there.
    paint: Vec<f32>,
}

/// Heights of a part of the grid.
struct Sheet {
    area: Area,
    heights: Vec<f32>,
}

impl Sheet {
    fn at(&self, p: IVec2) -> f32 {
        let by = p - self.area.min;
        let size = self.area.size();
        if by.cmplt(IVec2::ZERO).any() || by.cmpge(size).any() {
            return f32::NAN;
        }
        self.heights[(by.y * size.x + by.x) as usize]
    }

    /// Each height as the mean of those up to `reach` points away on both
    /// axes, twice: soft, without squares showing.
    fn blurred(&self, reach: i32) -> Self {
        let size = self.area.size();
        let (w, h) = (size.x as usize, size.y as usize);
        let reach = reach as usize;
        let mut now = self.heights.clone();
        let mut next = vec![0.0; now.len()];
        let mean = |line: &dyn Fn(usize) -> f32, count: usize, out: &mut dyn FnMut(usize, f32)| {
            let (mut sum, mut many) = (0.0f64, 0u32);
            let mut add = |v: f32, by: f64| {
                if !v.is_nan() {
                    sum += f64::from(v) * by;
                    many = many.wrapping_add_signed(by as i32);
                }
                (sum, many)
            };
            for i in 0..reach.min(count) {
                add(line(i), 1.0);
            }
            for i in 0..count {
                if i + reach < count {
                    add(line(i + reach), 1.0);
                }
                let (sum, many) = if i > reach {
                    add(line(i - reach - 1), -1.0)
                } else {
                    add(f32::NAN, 0.0)
                };
                out(
                    i,
                    if line(i).is_nan() || many == 0 {
                        f32::NAN
                    } else {
                        (sum / f64::from(many)) as f32
                    },
                );
            }
        };
        for _ in 0..2 {
            for z in 0..h {
                mean(&|x| now[z * w + x], w, &mut |x, v| next[z * w + x] = v);
            }
            for x in 0..w {
                mean(&|z| next[z * w + x], h, &mut |z, v| now[z * w + x] = v);
            }
        }
        Self {
            area: self.area,
            heights: now,
        }
    }
}

fn points(area: Area) -> impl Iterator<Item = IVec2> {
    let (min, max) = (area.min, area.max);
    (min.y..max.y).flat_map(move |y| (min.x..max.x).map(move |x| ivec2(x, y)))
}

/// 0 to 1, without a corner at either end.
pub fn soft(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// A number from -1 to 1 for each corner of a grid.
pub fn chance(p: IVec2, seed: u32) -> f32 {
    let mut h = (p.x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((p.y as u32).wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Smooth noise from -1 to 1 with one bump for every unit of `at`.
pub fn noise(at: DVec2, seed: u32) -> f32 {
    let cell = at.floor();
    let part = (at - cell).as_vec2();
    let (cell, u, v) = (cell.as_ivec2(), soft(part.x), soft(part.y));
    let c = |x, y| chance(cell + ivec2(x, y), seed);
    let low = c(0, 0) * (1.0 - u) + c(1, 0) * u;
    let high = c(0, 1) * (1.0 - u) + c(1, 1) * u;
    low * (1.0 - v) + high * v
}

/// Several sizes of [`noise`] over each other.
pub fn fractal(at: DVec2, seed: u32, times: u32) -> f32 {
    let (mut sum, mut part, mut whole) = (0.0, 1.0, 0.0);
    let mut at = at;
    for i in 0..times {
        sum += noise(at, seed + i) * part;
        whole += part;
        part *= 0.5;
        // Turned, so that the grids don't line up.
        at = dvec2(at.x * 1.6 - at.y * 1.2, at.x * 1.2 + at.y * 1.6) + 17.3;
    }
    sum / whole
}

/// How strong the brush is `far` metres from its middle.
pub fn fall(brush: &Brush, far: f32) -> f32 {
    let inner = brush.radius * (1.0 - brush.edge);
    if far <= inner {
        1.0
    } else {
        soft((brush.radius - far) / (brush.radius - inner))
    }
}

/// Where a stamp is pressed in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp<'h> {
    pub press: Press,
    pub picture: Option<&'h Heights>,
    pub at: glam::Vec3,
    /// In degrees, and how high the highest of it is in metres.
    pub turn: f32,
    pub height: f32,
}

/// Where a ramp goes: from the ground at one point to that at another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    pub from: glam::Vec3,
    pub to: glam::Vec3,
    pub width: f32,
}

/// A stroke in the middle of being drawn.
pub struct Stroke {
    pub field: Field,
    pub mode: Mode,
    /// The other way round: lowers, or gives back to the rules.
    pub back: bool,
    /// Where flat ground goes to, in the world.
    pub level: f32,
    /// Where the brush was last.
    last: Option<DVec2>,
    blocks: HashMap<IVec2, Block>,
    shares: HashMap<(usize, IVec2), Shares>,
    /// Of each tile, as it was.
    before: Vec<(usize, TerrainPatch)>,
    clean: Vec<bool>,
    /// Where the last ramp was drawn.
    drawn: Option<Area>,
    /// The terrain ends there, and how much it wanted over that.
    pub limit: Option<bool>,
}

impl Stroke {
    pub fn new(field: Field, mode: Mode, back: bool, level: f32) -> Self {
        let clean = field.tiles.iter().map(|tile| !store::is_dirty(&tile.file)).collect();
        Self {
            field,
            mode,
            back,
            level,
            last: None,
            blocks: HashMap::new(),
            shares: HashMap::new(),
            before: Vec::new(),
            clean,
            drawn: None,
            limit: None,
        }
    }

    /// Goes on to `at` in `seconds`.
    pub fn go(&mut self, brush: &Brush, at: glam::Vec3, seconds: f32) {
        let to = self.field.grid(at);
        let from = self.last.replace(to).unwrap_or(to);
        let step = f64::from((brush.radius * 0.2 / self.field.spacing).max(0.5));
        // So many that they run into each other, however fast the hand is.
        let count = ((to.distance(from) / step).ceil() as usize).clamp(1, 200);
        let mut touched = Area {
            min: IVec2::ZERO,
            max: IVec2::ZERO,
        };
        for i in 1..=count {
            let at = from.lerp(to, i as f64 / count as f64);
            touched = touched.union(self.dab(brush, at, seconds / count as f32));
        }
        self.write(touched);
    }

    /// Has the brush at one place for `seconds`; which points it changed.
    fn dab(&mut self, brush: &Brush, at: DVec2, seconds: f32) -> Area {
        // Rough edges reach a little further.
        let reach = if self.mode == Mode::Raise {
            1.0 + 0.2 * brush.natural
        } else {
            1.0
        };
        let area = self.field.round(at, brush.radius * reach);
        let nothing = Area { max: area.min, ..area };
        if self.mode == Mode::Paint {
            self.paint(brush, at, seconds);
            return nothing;
        }
        if self.mode == Mode::Holes {
            self.holes(brush, at);
            return nothing;
        }
        let spacing = self.field.spacing;
        let force = brush.strength;
        let far = |p: IVec2| (p.as_dvec2().distance(at)) as f32 * spacing;
        let world = |p: IVec2| p.as_dvec2() * f64::from(spacing);
        // How much of the way to where it goes is done in this time.
        let part = |speed: f32| 1.0 - (-(0.4 + speed * force * force) * seconds).exp();
        match self.mode {
            Mode::Raise => {
                let speed = brush.radius * force * force * 1.6 * if self.back { -1.0 } else { 1.0 };
                let size = f64::from(brush.radius);
                let natural = brush.natural;
                self.change(area, |p, height| {
                    let here = world(p);
                    let away = far(p) + brush.radius * 0.2 * natural * noise(here / (size * 0.45), 5);
                    let uneven = 1.0 + 0.55 * natural * fractal(here / (size * 0.32), 9, 3);
                    height + speed * seconds * fall(brush, away) * uneven
                });
            }
            Mode::Flatten => {
                let (level, part) = (self.level, part(16.0));
                self.change(area, |p, height| height + (level - height) * part * fall(brush, far(p)));
            }
            Mode::Smooth => {
                let reach = ((brush.radius / spacing * 0.1).round() as i32).clamp(1, 24);
                let part = part(24.0);
                let soft = self.sheet(area.grown(reach * 2)).blurred(reach);
                self.change(area, |p, height| {
                    let to = soft.at(p);
                    height
                        + if to.is_nan() {
                            0.0
                        } else {
                            (to - height) * part * fall(brush, far(p))
                        }
                });
            }
            Mode::Rough => {
                let speed = brush.radius.min(40.0) * force * force * 0.9;
                let size = f64::from(brush.radius).min(60.0);
                self.change(area, |p, height| {
                    let here = world(p);
                    let bumps = fractal(here / (size * 0.42), 31, 5);
                    let ridges = 0.4 - fractal(here / (size * 0.6), 37, 3).abs() * 1.6;
                    height + speed * seconds * fall(brush, far(p)) * (bumps + 0.5 * ridges)
                });
            }
            Mode::Ramp | Mode::Stamp | Mode::Paint | Mode::Holes => {}
        }
        area
    }

    /// Lays a ramp in place of the one laid last.
    pub fn ramp(&mut self, brush: &Brush, ramp: &Ramp) {
        let (a, b) = (self.field.grid(ramp.from), self.field.grid(ramp.to));
        let half = ramp.width / 2.0;
        let sides = half * brush.edge * 1.6 + self.field.spacing;
        let reach = half + sides;
        let area = self.field.round(a, reach).union(self.field.round(b, reach));
        let all = self.drawn.replace(area).map_or(area, |last| last.union(area));
        let spacing = f64::from(self.field.spacing);
        let along = b - a;
        let long = along.length_squared().max(1e-6);
        self.over_start(all, |p, height| {
            let by = p.as_dvec2() - a;
            let t = (by.dot(along) / long).clamp(0.0, 1.0);
            let away = (by - along * t).length() * spacing;
            let on = ramp.from.y + (ramp.to.y - ramp.from.y) * t as f32;
            height + (on - height) * soft((reach - away as f32) / sides)
        });
        self.write(all);
    }

    /// Presses a stamp in, in place of the one pressed last.
    pub fn stamp(&mut self, brush: &Brush, stamp: &Stamp) {
        let middle = self.field.grid(stamp.at);
        let area = self.field.round(middle, brush.radius);
        let all = self.drawn.replace(area).map_or(area, |last| last.union(area));
        let scale = self.field.spacing / brush.radius;
        let turn = glam::Vec2::from_angle(-stamp.turn.to_radians());
        let high = stamp.height * if self.back { -1.0 } else { 1.0 };
        self.over_start(all, |p, height| {
            let by = (p.as_dvec2() - middle).as_vec2() * scale;
            let far = by.length();
            if far >= 1.0 {
                return height;
            }
            let by = turn.rotate(by);
            let part = match stamp.picture.filter(|_| stamp.press == Press::Picture) {
                // The whole picture is in the ring, its corners cut off.
                Some(picture) => {
                    let value = picture.at((by.as_dvec2() + 1.0) / 2.0);
                    value * soft((1.0 - far) / brush.edge.max(0.05))
                }
                None => stamp.press.height(by),
            };
            height + high * part
        });
        self.write(all);
    }

    /// Cuts the ground away under the brush, or closes it again.
    fn holes(&mut self, brush: &Brush, at: DVec2) {
        let area = self.field.round(at, brush.radius);
        for i in 0..self.field.tiles.len() {
            let tile = self.field.tiles[i].clone();
            let ground = tile.own(area);
            if ground.is_empty() {
                continue;
            }
            self.keep(i, ground, GridRect::default());
            let (open, reach) = (!self.back, f64::from(brush.radius / self.field.spacing));
            store::edit(&tile.file, |map| {
                for (x, z) in ground.points() {
                    let p = tile.first + ivec2(x as i32, z as i32);
                    if p.as_dvec2().distance(at) <= reach {
                        map.set_hole(x, z, open);
                    }
                }
                (ground, GridRect::default(), ())
            });
        }
    }

    /// What it is called as a step to undo.
    pub fn label(&self) -> &'static str {
        match (self.mode, self.back) {
            (Mode::Raise, false) => "Raise the Ground",
            (Mode::Raise, true) => "Lower the Ground",
            (Mode::Flatten, _) => "Flatten the Ground",
            (Mode::Smooth, _) => "Smooth the Ground",
            (Mode::Rough, _) => "Roughen the Ground",
            (Mode::Stamp, _) => "Stamp the Ground",
            (Mode::Ramp, _) => "Lay a Ramp",
            (Mode::Paint, false) => "Paint the Ground",
            (Mode::Paint, true) => "Take Paint Away",
            (Mode::Holes, false) => "Cut a Hole",
            (Mode::Holes, true) => "Close a Hole",
        }
    }

    /// How high the ground was at a place before the stroke, in the world.
    pub fn height_before(&mut self, at: glam::Vec3) -> Option<f32> {
        let at = self.field.grid(at);
        let first = at.floor().as_ivec2();
        let part = (at - at.floor()).as_vec2();
        self.reach(Area {
            min: first,
            max: first + 2,
        });
        let height = |x, y| {
            let p = first + ivec2(x, y);
            let height = self.blocks.get(&block_of(p))?.before[inside(p)];
            (!height.is_nan()).then_some(height)
        };
        let one = height(0, 0)?;
        let or = |x, y| height(x, y).unwrap_or(one);
        let low = one * (1.0 - part.x) + or(1, 0) * part.x;
        let high = or(0, 1) * (1.0 - part.x) + or(1, 1) * part.x;
        Some(low * (1.0 - part.y) + high * part.y)
    }

    /// The heights as they are now over `area`.
    fn sheet(&mut self, area: Area) -> Sheet {
        self.reach(area);
        let size = area.size();
        let mut heights = vec![f32::NAN; (size.x * size.y) as usize];
        for (rect, block) in overlaps(area) {
            let Some(block) = self.blocks.get(&block) else { continue };
            for y in rect.min.y..rect.max.y {
                let from = inside(ivec2(rect.min.x, y));
                let to = ((y - area.min.y) * size.x + rect.min.x - area.min.x) as usize;
                let wide = (rect.max.x - rect.min.x) as usize;
                heights[to..to + wide].copy_from_slice(&block.now[from..from + wide]);
            }
        }
        Sheet { area, heights }
    }

    fn change(&mut self, area: Area, to: impl Fn(IVec2, f32) -> f32) {
        self.each(area, |p, _, now| to(p, now));
    }

    fn over_start(&mut self, area: Area, to: impl Fn(IVec2, f32) -> f32) {
        self.each(area, |p, before, _| to(p, before));
    }

    fn each(&mut self, area: Area, to: impl Fn(IVec2, f32, f32) -> f32) {
        self.reach(area);
        let limits = self.limits();
        let mut limit = None;
        for (rect, block) in overlaps(area) {
            let Some(block) = self.blocks.get_mut(&block) else {
                continue;
            };
            for p in points(rect) {
                let i = inside(p);
                let was = block.now[i];
                if was.is_nan() {
                    continue;
                }
                let new = to(p, block.before[i], was);
                let on = new.clamp(limits[0], limits[1]);
                if (new - on).abs() > 1e-3 && (on - was).abs() < 1e-3 {
                    limit = Some(new > on);
                }
                block.now[i] = on;
            }
        }
        if limit.is_some() {
            self.limit = limit;
        }
    }

    /// How low and how high the ground can go everywhere.
    fn limits(&self) -> [f32; 2] {
        let mut out = [f32::MIN, f32::MAX];
        for tile in &self.field.tiles {
            if let Ok(limits) = store::with(&tile.file, TerrainMap::limits) {
                out[0] = out[0].max(limits.start() + tile.corner.y);
                out[1] = out[1].min(limits.end() + tile.corner.y);
            }
        }
        [out[0], out[1].max(out[0])]
    }

    /// Takes in the heights of the blocks at `area`.
    fn reach(&mut self, area: Area) {
        for (_, at) in overlaps(area) {
            if self.blocks.contains_key(&at) {
                continue;
            }
            let whole = Area {
                min: at * BLOCK,
                max: (at + 1) * BLOCK,
            };
            let mut heights = vec![f32::NAN; (BLOCK * BLOCK) as usize];
            for tile in &self.field.tiles {
                let own = tile.own(whole);
                if own.is_empty() {
                    continue;
                }
                let _ = store::with(&tile.file, |map| {
                    for (x, z) in own.points() {
                        let p = tile.first + ivec2(x as i32, z as i32);
                        heights[inside(p)] = map.height(x, z) + tile.corner.y;
                    }
                });
            }
            let before = heights.clone();
            self.blocks.insert(at, Block { before, now: heights });
        }
    }

    /// Puts what changed in `area` into the terrains.
    fn write(&mut self, area: Area) {
        if area.is_empty() {
            return;
        }
        for i in 0..self.field.tiles.len() {
            let tile = self.field.tiles[i].clone();
            let ground = tile.own(area);
            if ground.is_empty() {
                continue;
            }
            // Slopes are seen a point further, and by their neighbours.
            let weights = store::with(&tile.file, |map| {
                let rules = map.layers().iter().any(|layer| layer.rule.is_some());
                let around = ground.grown(2).within(map.points());
                if rules {
                    map.weights_over(around)
                } else {
                    GridRect::default()
                }
            });
            let weights = weights.unwrap_or_default();
            self.keep(i, ground, GridRect::default());
            self.take_shares(i, weights);
            let blocks = &self.blocks;
            let shares = &self.shares;
            store::edit(&tile.file, |map| {
                for (x, z) in ground.points() {
                    let p = tile.first + ivec2(x as i32, z as i32);
                    let Some(block) = blocks.get(&block_of(p)) else {
                        continue;
                    };
                    let height = block.now[inside(p)];
                    if !height.is_nan() {
                        map.set_height(x, z, height - tile.corner.y);
                    }
                }
                lay(map, i, weights, shares);
                (ground, weights, ())
            });
        }
    }

    /// Keeps how tile `i` was where it is about to change.
    fn keep(&mut self, i: usize, ground: GridRect, weights: GridRect) {
        let file = self.field.tiles[i].file.clone();
        for (rect, of_ground) in cut(ground).map(|r| (r, true)).chain(cut(weights).map(|r| (r, false))) {
            let known = |(of, patch): &(usize, TerrainPatch)| {
                let has = if of_ground { patch.ground() } else { patch.weights() };
                *of == i && !has.is_empty() && (has.x0, has.z0) == (rect.x0, rect.z0)
            };
            if self.before.iter().any(known) {
                continue;
            }
            let none = GridRect::default();
            let patch = store::with(&file, |map| {
                if of_ground {
                    map.patch(rect.within(map.points()), none)
                } else {
                    map.patch(none, rect.within(map.weight_side()))
                }
            });
            if let Ok(patch) = patch {
                self.before.push((i, patch));
            }
        }
    }

    /// Takes in the weights of tile `i` over `weights`.
    fn take_shares(&mut self, i: usize, weights: GridRect) {
        self.keep(i, GridRect::default(), weights);
        let file = self.field.tiles[i].file.clone();
        for rect in cut(weights) {
            let key = (i, ivec2(rect.x0 as i32, rect.z0 as i32) / BLOCK);
            if self.shares.contains_key(&key) {
                continue;
            }
            let shares = store::with(&file, |map| {
                let rect = rect.within(map.weight_side());
                let painted: Vec<u8> = rect.points().map(|(x, z)| map.painted_at(x, z)).collect();
                let partly = painted.iter().any(|p| (1..255).contains(p));
                Shares {
                    rect,
                    before: rect.points().map(|(x, z)| map.weights_at(x, z)).collect(),
                    rules: partly.then(|| map.rules_over(rect)),
                    paint: vec![0.0; painted.len()],
                    painted,
                }
            });
            if let Ok(shares) = shares {
                self.shares.insert(key, shares);
            }
        }
    }

    /// Paints the layer in hand, or takes paint away.
    fn paint(&mut self, brush: &Brush, at: DVec2, seconds: f32) {
        let part = 1.0 - (-(0.5 + 40.0 * brush.strength * brush.strength) * seconds).exp();
        let middle = self.field.world(at);
        for i in 0..self.field.tiles.len() {
            let tile = self.field.tiles[i].clone();
            if tile.side < 2 {
                continue;
            }
            let step = tile.size / (tile.side - 1) as f32;
            let by = ((middle - tile.corner) / step).with_y(0.0);
            let reach = brush.radius / step;
            let low = |v: f32| (v - reach).floor().max(0.0) as usize;
            let high = |v: f32| ((v + reach).ceil() + 1.0).max(0.0) as usize;
            let weights = GridRect::new(low(by.x), low(by.z), high(by.x), high(by.z)).within(tile.side);
            if weights.is_empty() {
                continue;
            }
            self.take_shares(i, weights);
            for rect in cut(weights) {
                let key = (i, ivec2(rect.x0 as i32, rect.z0 as i32) / BLOCK);
                let Some(shares) = self.shares.get_mut(&key) else {
                    continue;
                };
                for (k, (x, z)) in shares.rect.points().enumerate() {
                    let away = glam::vec2(x as f32 - by.x, z as f32 - by.z).length() * step;
                    // The edge of what is painted is a little ragged.
                    let here = (tile.corner.as_dvec3().xz_f64() + dvec2(x as f64, z as f64) * f64::from(step)) / 2.3;
                    let away = away + brush.radius.min(12.0) * 0.12 * brush.natural * fractal(here, 21, 2);
                    let paint = &mut shares.paint[k];
                    *paint += (1.0 - *paint) * part * fall(brush, away);
                }
            }
            let (shares, layer, back) = (&self.shares, brush.layer, self.back);
            store::edit(&tile.file, |map| {
                paint_over(map, i, weights, shares, layer, back);
                (GridRect::default(), weights, ())
            });
        }
    }

    /// Ends it: everything it changed is one step to undo.
    /// Steps with the key `joins` go into the same one.
    pub fn end(self, doc: &mut Document, joins: Option<u64>) {
        let label = self.label();
        let mut changes: Vec<(usize, Vec<(TerrainPatch, TerrainPatch)>)> = Vec::new();
        for (i, before) in self.before {
            let file = &self.field.tiles[i].file;
            let now = store::with(file, |map| map.patch(before.ground(), before.weights()));
            let Ok(after) = now else { continue };
            if before == after {
                continue;
            }
            match changes.iter_mut().find(|(of, _)| *of == i) {
                Some((_, list)) => list.push((before, after)),
                None => changes.push((i, vec![(before, after)])),
            }
        }
        for (i, tile) in self.field.tiles.iter().enumerate() {
            if self.clean[i] && !changes.iter().any(|(of, _)| *of == i) {
                store::clean(&tile.file);
            }
        }
        if changes.is_empty() {
            return;
        }
        let edit = |tx: &mut Tx| {
            for (i, pieces) in changes {
                let change = Change::Pieces(Arc::new(pieces));
                let file = self.field.tiles[i].file.clone();
                tx.map(maps::Change::Ground { file, change });
            }
        };
        match joins {
            Some(key) => doc.edit_merged(label, key, edit),
            None => doc.edit(label, edit),
        }
    }

    /// Puts everything back.
    pub fn cancel(self) {
        for (i, mut patch) in self.before {
            store::edit(&self.field.tiles[i].file, |map| {
                let rects = (patch.ground(), patch.weights());
                if map.fits(&patch) {
                    map.swap(&mut patch);
                }
                (rects.0, rects.1, ())
            });
        }
        for (tile, clean) in self.field.tiles.iter().zip(self.clean) {
            if clean {
                store::clean(&tile.file);
            }
        }
    }
}

trait Flat {
    fn xz_f64(self) -> DVec2;
}

impl Flat for glam::DVec3 {
    fn xz_f64(self) -> DVec2 {
        dvec2(self.x, self.z)
    }
}

fn block_of(p: IVec2) -> IVec2 {
    p.div_euclid(IVec2::splat(BLOCK))
}

/// The place of a point in its block.
fn inside(p: IVec2) -> usize {
    let p = p.rem_euclid(IVec2::splat(BLOCK));
    (p.y * BLOCK + p.x) as usize
}

/// The blocks that `area` has a part of, and which part.
fn overlaps(area: Area) -> impl Iterator<Item = (Area, IVec2)> {
    let blocks = Area {
        min: block_of(area.min),
        max: if area.is_empty() {
            block_of(area.min)
        } else {
            block_of(area.max - 1) + 1
        },
    };
    points(blocks).map(move |at| {
        let whole = Area {
            min: at * BLOCK,
            max: (at + 1) * BLOCK,
        };
        (whole.within(area), at)
    })
}

/// The whole blocks of a tile's own grid at `rect`.
fn cut(rect: GridRect) -> impl Iterator<Item = GridRect> {
    let size = BLOCK as usize;
    let (x, z) = if rect.is_empty() {
        (0..0, 0..0)
    } else {
        (
            rect.x0 / size..rect.x1.div_ceil(size),
            rect.z0 / size..rect.z1.div_ceil(size),
        )
    };
    z.flat_map(move |z| x.clone().map(move |x| (x * size, z * size)))
        .map(move |(x, z)| GridRect::new(x, z, x + size, z + size))
}

/// Lays the layers of tile `i` out over `weights` as their rules say of the
/// ground there now, but for what is painted.
fn lay(map: &mut TerrainMap, i: usize, weights: GridRect, shares: &HashMap<(usize, IVec2), Shares>) {
    if weights.is_empty() {
        return;
    }
    let now = map.rules_over(weights);
    for ((x, z), now) in weights.points().zip(now) {
        let Some((share, k)) = share_at(shares, i, x, z) else {
            continue;
        };
        let free = 1.0 - f32::from(share.painted[k]) / 255.0;
        let mut out = now;
        if free < 1.0 {
            let was = share.rules.as_ref().map_or(now, |rules| rules[k]);
            for (l, out) in out.iter_mut().enumerate() {
                *out = f32::from(share.before[k][l]) / 255.0 + free * (now[l] - was[l]);
            }
        }
        map.set_weights_at(x, z, coded(out));
    }
}

fn paint_over(
    map: &mut TerrainMap,
    i: usize,
    weights: GridRect,
    shares: &HashMap<(usize, IVec2), Shares>,
    layer: usize,
    back: bool,
) {
    let ruled = map.layers().iter().any(|layer| layer.rule.is_some());
    let rules = back.then(|| map.rules_over(weights));
    let mut only = [0.0; LAYERS];
    only[layer.min(LAYERS - 1)] = 1.0;
    for (n, (x, z)) in weights.points().enumerate() {
        let Some((share, k)) = share_at(shares, i, x, z) else {
            continue;
        };
        let paint = share.paint[k];
        if paint < 1.0 / 512.0 {
            continue;
        }
        let to = rules.as_ref().map_or(only, |rules| rules[n]);
        // Its parts needn't come to a whole: they are made to first.
        let was = share.before[k].map(f32::from);
        let sum: f32 = was.iter().sum();
        let was = if sum > 0.0 {
            was.map(|w| w / sum)
        } else {
            std::array::from_fn(|l| f32::from(u8::from(l == 0)))
        };
        map.set_weights_at(x, z, coded(std::array::from_fn(|l| was[l] + (to[l] - was[l]) * paint)));
        if ruled {
            let painted = f32::from(share.painted[k]) / 255.0;
            let painted = if back {
                painted * (1.0 - paint)
            } else {
                1.0 - (1.0 - painted) * (1.0 - paint)
            };
            map.set_painted_at(x, z, (painted * 255.0).round() as u8);
        }
    }
}

fn share_at(shares: &HashMap<(usize, IVec2), Shares>, i: usize, x: usize, z: usize) -> Option<(&Shares, usize)> {
    let share = shares.get(&(i, ivec2(x as i32, z as i32) / BLOCK))?;
    let wide = share.rect.x1 - share.rect.x0;
    let k = (z - share.rect.z0) * wide + (x - share.rect.x0);
    (k < share.before.len()).then_some((share, k))
}

fn coded(shares: [f32; LAYERS]) -> [u8; LAYERS] {
    shares.map(|w| (w * 255.0).round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use glam::{Vec3, vec3};

    use super::super::field::Tile;
    use super::*;

    /// Flat terrains of 64 m side by side along X, in a folder of their own.
    fn lands(of: &str, count: usize) -> (Field, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("ponko_land_{of}_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let tile = |i: usize| {
            let name = format!("land{i}.json");
            let map = TerrainMap::flat(65, 64.0, -20.0..=80.0, 0.0);
            for (name, bytes) in map.files(&name) {
                std::fs::write(folder.join(name), bytes).unwrap();
            }
            Tile {
                id: i as u64,
                file: folder.join(&name),
                name,
                corner: vec3(64.0 * i as f32, 0.0, 0.0),
                size: 64.0,
                points: 65,
                side: map.weight_side(),
                spacing: 1.0,
                first: IVec2::ZERO,
            }
        };
        let tiles: Vec<Tile> = (0..count).map(tile).collect();
        (Field::around(&tiles, 0).unwrap(), folder)
    }

    fn brush() -> Brush {
        Brush {
            radius: 10.0,
            strength: 0.5,
            edge: 0.7,
            natural: 0.5,
            layer: 0,
        }
    }

    fn height(field: &Field, i: usize, x: usize, z: usize) -> f32 {
        store::with(&field.tiles[i].file, |map| map.height(x, z)).unwrap()
    }

    #[test]
    fn the_ground_rises_as_much_on_a_slow_computer_as_on_a_fast_one() {
        let hill = |frames: u32| {
            let (field, folder) = lands(&format!("speed{frames}"), 1);
            let mut stroke = Stroke::new(field.clone(), Mode::Raise, false, 0.0);
            for i in 0..=frames {
                let part = i as f32 / frames as f32;
                stroke.go(&brush(), vec3(20.0 + 20.0 * part, 0.0, 32.0), 2.0 / frames as f32);
            }
            stroke.end(&mut Document::new_3d(), None);
            let heights: Vec<f32> = (0..65).map(|x| height(&field, 0, x, 32)).collect();
            std::fs::remove_dir_all(folder).unwrap();
            heights
        };
        let (slow, fast) = (hill(20), hill(240));
        let top = fast.iter().copied().fold(0.0, f32::max);
        assert!(top > 2.0, "{top}");
        for (x, (slow, fast)) in slow.iter().zip(&fast).enumerate() {
            assert!((slow - fast).abs() < top * 0.06, "at {x}: {slow} and {fast}");
        }
    }

    #[test]
    fn a_stroke_over_the_edge_leaves_the_ground_without_a_seam_and_is_one_step() {
        let (field, folder) = lands("seam", 2);
        let mut doc = Document::new_3d();
        let mut stroke = Stroke::new(field.clone(), Mode::Raise, false, 0.0);
        for x in 55..75 {
            stroke.go(&brush(), Vec3::new(x as f32, 0.0, 30.0), 0.05);
        }
        stroke.end(&mut doc, None);
        assert!(height(&field, 0, 64, 30) > 0.5);
        for z in 0..65 {
            assert_eq!(height(&field, 0, 64, z), height(&field, 1, 0, z), "at {z}");
        }
        assert_eq!(doc.undo_label(), Some("Raise the Ground"));
        doc.undo().unwrap();
        for (i, x) in [(0, 60), (0, 64), (1, 0), (1, 8)] {
            assert_eq!(height(&field, i, x, 30), height(&field, i, 40, 5), "{i} at {x}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
