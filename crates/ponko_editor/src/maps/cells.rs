//! The cells of a tile layer as Tiled numbers them, how they are written in
//! a map file, and pieces of a layer that can be flipped, turned and put
//! down elsewhere.

use std::io::{Read as _, Write as _};

use glam::{IVec2, Vec2Swizzles as _, ivec2};
use ponko::tilemap::TileShape;
use serde_json::Value;

/// The number of a tile, with these bits for how it lies.
pub const FLIP_X: u32 = 0x8000_0000;
pub const FLIP_Y: u32 = 0x4000_0000;
/// Over its diagonal, before the other two.
pub const FLIP_D: u32 = 0x2000_0000;
/// Hexagons turn by 60° with [`FLIP_D`] and by 120° with this one, after they
/// are flipped.
pub const TURN_120: u32 = 0x1000_0000;
const FLIPS: u32 = FLIP_X | FLIP_Y | FLIP_D | TURN_120;

/// The tile of cell `gid` without how it lies.
pub const fn tile(gid: u32) -> u32 {
    gid & 0x0fff_ffff
}

/// How it lies.
pub const fn flips(gid: u32) -> u32 {
    gid & FLIPS
}

/// The most cells a layer may have, as in the engine.
const MOST: i64 = 1 << 26;
/// Layers grow by whole blocks of this many cells.
const BLOCK: i32 = 16;

/// The cells of a layer; 0 is an empty one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Grid {
    pub origin: IVec2,
    pub size: IVec2,
    cells: Vec<u32>,
}

impl Grid {
    pub fn new(origin: IVec2, size: IVec2) -> Self {
        let size = size.max(IVec2::ZERO);
        Self {
            origin,
            size,
            cells: vec![0; size.x as usize * size.y as usize],
        }
    }

    fn at(&self, cell: IVec2) -> Option<usize> {
        let at = cell - self.origin;
        let inside = at.cmpge(IVec2::ZERO).all() && at.cmplt(self.size).all();
        inside.then(|| at.y as usize * self.size.x as usize + at.x as usize)
    }

    pub fn contains(&self, cell: IVec2) -> bool {
        self.at(cell).is_some()
    }

    pub fn get(&self, cell: IVec2) -> u32 {
        self.at(cell).map_or(0, |i| self.cells[i])
    }

    /// Puts `gid` into `cell`; nothing outside.
    pub fn set(&mut self, cell: IVec2, gid: u32) {
        if let Some(i) = self.at(cell) {
            self.cells[i] = gid;
        }
    }

    /// Makes it large enough for the cells from `lo` to `hi`.
    pub fn reach(&mut self, lo: IVec2, hi: IVec2) {
        let (mut min, mut max) = (lo, hi + 1);
        if self.size.min_element() > 0 {
            (min, max) = (min.min(self.origin), max.max(self.origin + self.size));
            if min == self.origin && max == self.origin + self.size {
                return;
            }
        }
        let min = min.div_euclid(IVec2::splat(BLOCK)) * BLOCK;
        let max = (max + BLOCK - 1).div_euclid(IVec2::splat(BLOCK)) * BLOCK;
        if i64::from(max.x - min.x) * i64::from(max.y - min.y) > MOST {
            return;
        }
        let mut now = Self::new(min, max - min);
        for y in 0..self.size.y {
            let from = (y * self.size.x) as usize;
            let row = &self.cells[from..from + self.size.x as usize];
            if let Some(to) = now.at(self.origin + ivec2(0, y)) {
                now.cells[to..to + row.len()].copy_from_slice(row);
            }
        }
        *self = now;
    }

    /// Every cell with a tile.
    pub fn tiles(&self) -> impl Iterator<Item = (IVec2, u32)> + '_ {
        let filled = self.cells.iter().enumerate().filter(|(_, gid)| **gid != 0);
        filled.map(|(i, gid)| {
            let i = i as i32;
            (self.origin + ivec2(i % self.size.x, i / self.size.x), *gid)
        })
    }

    /// The first and the last cell of the box around all tiles.
    pub fn used(&self) -> Option<[IVec2; 2]> {
        let row = |y: i32| {
            let from = (y * self.size.x) as usize;
            &self.cells[from..from + self.size.x as usize]
        };
        let full = |y: &i32| row(*y).iter().any(|gid| *gid != 0);
        let (top, bottom) = ((0..self.size.y).find(full)?, (0..self.size.y).rfind(full)?);
        let rows = || (top..=bottom).map(row);
        let left = rows().filter_map(|r| r.iter().position(|gid| *gid != 0)).min()?;
        let right = rows().filter_map(|r| r.iter().rposition(|gid| *gid != 0)).max()?;
        Some([
            self.origin + ivec2(left as i32, top),
            self.origin + ivec2(right as i32, bottom),
        ])
    }

    /// The part from `lo` to `hi`.
    pub fn part(&self, lo: IVec2, hi: IVec2) -> Stamp {
        let size = (hi - lo + 1).max(IVec2::ZERO);
        let cells = (0..size.x * size.y).map(|i| self.get(lo + ivec2(i % size.x, i / size.x)));
        Stamp {
            cells: cells.collect(),
            size,
        }
    }

    /// Changes every number.
    pub fn renumber(&mut self, number: impl Fn(u32) -> u32) {
        for gid in &mut self.cells {
            *gid = number(*gid);
        }
    }

    /// Reads the cells of `layer`, as Tiled writes them.
    ///
    /// # Errors
    /// Says what can't be read.
    pub fn read(layer: &Value) -> Result<Self, String> {
        let number = |of: &Value, key: &str| of.get(key).and_then(Value::as_i64).unwrap_or(0);
        let place = |of: &Value| {
            let [x, y, w, h] = ["x", "y", "width", "height"].map(|key| number(of, key));
            let fits = [x, y].iter().all(|v| v.abs() < 1 << 28) && w >= 0 && h >= 0 && w.saturating_mul(h) <= MOST;
            let whole = || (ivec2(x as i32, y as i32), ivec2(w as i32, h as i32));
            fits.then(whole).ok_or("a layer is too large")
        };
        let Some(Value::Array(chunks)) = layer.get("chunks") else {
            let (origin, size) = place(layer)?;
            let mut grid = Self::new(origin, size);
            let cells = numbers(layer, layer.get("data").unwrap_or(&Value::Null))?;
            if !cells.is_empty() && cells.len() != grid.cells.len() {
                return Err("a layer has fewer tiles than its size says".into());
            }
            grid.cells[..cells.len()].copy_from_slice(&cells);
            return Ok(grid);
        };
        let mut parts = Vec::new();
        for chunk in chunks {
            let (origin, size) = place(chunk)?;
            let cells = numbers(layer, chunk.get("data").unwrap_or(&Value::Null))?;
            if size.min_element() > 0 && cells.len() == size.x as usize * size.y as usize {
                parts.push(Self { origin, size, cells });
            }
        }
        let lo = parts.iter().map(|p| p.origin).reduce(IVec2::min);
        let hi = parts.iter().map(|p| p.origin + p.size - 1).reduce(IVec2::max);
        let mut grid = Self::default();
        if let (Some(lo), Some(hi)) = (lo, hi) {
            let size = hi.as_i64vec2() - lo.as_i64vec2() + 1;
            if size.x * size.y > MOST {
                return Err("a layer is too large".into());
            }
            grid.reach(lo, hi);
        }
        for part in &parts {
            for y in 0..part.size.y {
                let from = (y * part.size.x) as usize;
                if let Some(to) = grid.at(part.origin + ivec2(0, y)) {
                    let row = &part.cells[from..from + part.size.x as usize];
                    grid.cells[to..to + row.len()].copy_from_slice(row);
                }
            }
        }
        Ok(grid)
    }
}

/// How the cells of a layer are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coding {
    /// Numbers in rows, which a diff can show.
    Csv,
    Plain,
    Zlib,
    Gzip,
}

impl Coding {
    /// That of `layer`; one with very many cells isn't written as numbers.
    pub fn of(layer: &Value, cells: usize) -> Self {
        let text = |key: &str| layer.get(key).and_then(Value::as_str).unwrap_or("");
        match (text("encoding"), text("compression")) {
            ("base64", "gzip") => Self::Gzip,
            ("base64", "") => Self::Plain,
            ("base64", _) => Self::Zlib,
            _ if cells > 1 << 16 => Self::Zlib,
            _ => Self::Csv,
        }
    }

    /// The values of `encoding` and `compression`.
    pub const fn names(self) -> [&'static str; 2] {
        match self {
            Self::Csv => ["csv", ""],
            Self::Plain => ["base64", ""],
            Self::Zlib => ["base64", "zlib"],
            Self::Gzip => ["base64", "gzip"],
        }
    }

    /// Writes `stamp` as the JSON of a layer's `data`, on lines that start
    /// with `pad`.
    pub fn write(self, stamp: &Stamp, pad: &str) -> String {
        if self == Self::Csv {
            let mut out = String::with_capacity(stamp.cells.len() * 3 + 16);
            out.push('[');
            let wide = stamp.size.x.max(1) as usize;
            for (i, row) in stamp.cells.chunks(wide).enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(pad);
                for (i, gid) in row.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&gid.to_string());
                }
            }
            out.push(']');
            return out;
        }
        let bytes: Vec<u8> = stamp.cells.iter().flat_map(|gid| gid.to_le_bytes()).collect();
        let level = flate2::Compression::default();
        let packed = match self {
            Self::Zlib => {
                let mut to = flate2::write::ZlibEncoder::new(Vec::new(), level);
                to.write_all(&bytes).and_then(|()| to.finish())
            }
            Self::Gzip => {
                let mut to = flate2::write::GzEncoder::new(Vec::new(), level);
                to.write_all(&bytes).and_then(|()| to.finish())
            }
            _ => Ok(bytes),
        };
        // Into memory it can't fail.
        format!("\"{}\"", base64(&packed.unwrap_or_default()))
    }
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let byte = |i: usize| u32::from(three.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= three.len() { char::from(letter) } else { '=' });
        }
    }
    out
}

fn from_base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut count) = (0u32, 0);
    for letter in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if letter == b'=' {
            break;
        }
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return Err("a layer's tiles aren't base64".into()),
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Ok(out)
}

/// The numbers in `data`, written as `layer` says.
fn numbers(layer: &Value, data: &Value) -> Result<Vec<u32>, String> {
    let packed = match data {
        Value::Array(list) => return Ok(list.iter().map(|v| v.as_u64().unwrap_or(0) as u32).collect()),
        Value::String(text) => from_base64(text)?,
        _ => return Ok(Vec::new()),
    };
    let most = MOST as u64 * 4 + 1;
    let mut bytes = Vec::new();
    let done = match layer.get("compression").and_then(Value::as_str).unwrap_or("") {
        "" => {
            bytes = packed;
            Ok(0)
        }
        "zlib" => flate2::read::ZlibDecoder::new(&packed[..])
            .take(most)
            .read_to_end(&mut bytes),
        "gzip" => flate2::read::GzDecoder::new(&packed[..])
            .take(most)
            .read_to_end(&mut bytes),
        other => {
            return Err(format!(
                "its layers are packed with {other}; save it in Tiled with zlib"
            ));
        }
    };
    done.map_err(|e| format!("a layer is damaged: {e}"))?;
    if bytes.len() as u64 >= most {
        return Err("a layer is too large".into());
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect())
}

/// A piece of a layer, to put down: 0 leaves a cell as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stamp {
    pub size: IVec2,
    pub cells: Vec<u32>,
}

impl Stamp {
    pub fn one(gid: u32) -> Self {
        Self {
            size: IVec2::ONE,
            cells: vec![gid],
        }
    }

    /// One of `cells`, wherever they are; `None` without any.
    pub fn of(cells: &[(IVec2, u32)]) -> Option<(IVec2, Self)> {
        let lo = cells.iter().map(|c| c.0).reduce(IVec2::min)?;
        let hi = cells.iter().map(|c| c.0).reduce(IVec2::max)?;
        let size = hi - lo + 1;
        let mut stamp = Self {
            size,
            cells: vec![0; size.x as usize * size.y as usize],
        };
        for (cell, gid) in cells {
            let at = *cell - lo;
            stamp.cells[(at.y * size.x + at.x) as usize] = *gid;
        }
        Some((lo, stamp))
    }

    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(|gid| *gid == 0)
    }

    pub fn get(&self, at: IVec2) -> u32 {
        let inside = at.cmpge(IVec2::ZERO).all() && at.cmplt(self.size).all();
        if inside {
            self.cells[(at.y * self.size.x + at.x) as usize]
        } else {
            0
        }
    }

    /// The tile that is `at` cells from its corner where it repeats.
    pub fn repeated(&self, at: IVec2) -> u32 {
        if self.size.min_element() <= 0 {
            return 0;
        }
        self.get(at.rem_euclid(self.size))
    }

    /// Its cells with a tile, from its corner.
    pub fn tiles(&self) -> impl Iterator<Item = (IVec2, u32)> + '_ {
        let filled = self.cells.iter().enumerate().filter(|(_, gid)| **gid != 0);
        filled.map(|(i, gid)| (ivec2(i as i32 % self.size.x, i as i32 / self.size.x), *gid))
    }

    fn placed(&self, size: IVec2, from: impl Fn(IVec2) -> IVec2, lies: impl Fn(u32) -> u32) -> Self {
        let cells = (0..size.x * size.y).map(|i| {
            let gid = self.get(from(ivec2(i % size.x, i / size.x)));
            if gid == 0 { 0 } else { lies(gid) }
        });
        Self {
            cells: cells.collect(),
            size,
        }
    }

    /// Its hexagons flipped, `flip` being the axis.
    pub fn hexagons_flipped(&self, flip: u32) -> Self {
        let last = self.size - 1;
        let from = |at: IVec2| {
            if flip == FLIP_X {
                ivec2(last.x - at.x, at.y)
            } else {
                ivec2(at.x, last.y - at.y)
            }
        };
        // Turned the other way after it.
        self.placed(self.size, from, |gid| hexagon(gid ^ flip, -2 * sixths(gid)))
    }

    /// Each of its hexagons turned by 60°.
    pub fn hexagons_turned(&self, right: bool) -> Self {
        self.placed(self.size, |at| at, |gid| hexagon(gid, if right { 1 } else { -1 }))
    }

    pub fn flipped_x(&self) -> Self {
        let last = self.size.x - 1;
        self.placed(self.size, |at| ivec2(last - at.x, at.y), |gid| gid ^ FLIP_X)
    }

    pub fn flipped_y(&self) -> Self {
        let last = self.size.y - 1;
        self.placed(self.size, |at| ivec2(at.x, last - at.y), |gid| gid ^ FLIP_Y)
    }

    /// A quarter turn to the right, or to the left.
    pub fn turned(&self, right: bool) -> Self {
        let (size, last) = (self.size.yx(), self.size - 1);
        let from = |at: IVec2| {
            if right {
                ivec2(at.y, last.y - at.x)
            } else {
                ivec2(last.x - at.y, at.x)
            }
        };
        self.placed(size, from, |gid| turned(gid, right))
    }
}

/// How many times 60° a hexagonal tile is turned.
fn sixths(gid: u32) -> i32 {
    i32::from(gid & FLIP_D != 0) + 2 * i32::from(gid & TURN_120 != 0)
}

/// Hexagonal tile `gid` turned `by` times 60° further.
fn hexagon(gid: u32, by: i32) -> u32 {
    let sixth = (sixths(gid) + by).rem_euclid(6);
    let mut out = gid & !(FLIP_D | TURN_120);
    if (sixth % 3) & 1 != 0 {
        out |= FLIP_D;
    }
    if (sixth % 3) & 2 != 0 {
        out |= TURN_120;
    }
    // Half a turn is both flips.
    if sixth >= 3 { out ^ FLIP_X ^ FLIP_Y } else { out }
}

/// Tile `gid` a quarter turn further.
fn turned(gid: u32, right: bool) -> u32 {
    let (x, y) = (gid & FLIP_X != 0, gid & FLIP_Y != 0);
    let (x, y) = if right { (!y, x) } else { (y, !x) };
    let mut out = (gid & !(FLIP_X | FLIP_Y)) ^ FLIP_D;
    if x {
        out |= FLIP_X;
    }
    if y {
        out |= FLIP_Y;
    }
    out
}

/// The cells of a straight line from `a` to `b`, both included, without gaps.
pub fn line(a: IVec2, b: IVec2) -> Vec<IVec2> {
    let way = b - a;
    let steps = way.abs().max_element();
    let at = |i: i32| {
        let part = |way: i32| {
            // Half steps away from the start, so it is the same both ways.
            let doubled = 2 * i64::from(way) * i64::from(i) + i64::from(steps);
            doubled.div_euclid(2 * i64::from(steps)) as i32
        };
        a + ivec2(part(way.x), part(way.y))
    };
    if steps == 0 {
        return vec![a];
    }
    (0..=steps).map(at).collect()
}

/// The first and last cell of the box with `a` and `b` in its corners.
pub fn corners(a: IVec2, b: IVec2) -> [IVec2; 2] {
    [a.min(b), a.max(b)]
}

/// The cells from `lo` to `hi`, row by row.
pub fn area(lo: IVec2, hi: IVec2) -> impl Iterator<Item = IVec2> {
    (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| ivec2(x, y)))
}

/// The cells joined to `start` over the sides of `shape` that are `same`, between
/// `lo` and `hi`; and whether they reach that box.
pub fn joined(
    shape: TileShape,
    start: IVec2,
    [lo, hi]: [IVec2; 2],
    same: impl Fn(IVec2) -> bool,
) -> (Vec<IVec2>, bool) {
    let size = hi - lo + 1;
    let inside = |cell: IVec2| cell.cmpge(lo).all() && cell.cmple(hi).all();
    if !inside(start) || !same(start) {
        return (Vec::new(), false);
    }
    let at = |cell: IVec2| ((cell.y - lo.y) as usize) * size.x as usize + (cell.x - lo.x) as usize;
    let mut seen = vec![false; size.x as usize * size.y as usize];
    seen[at(start)] = true;
    let (mut out, mut next, mut reached) = (vec![start], 0, false);
    while next < out.len() {
        let cell = out[next];
        next += 1;
        for cell in shape.neighbours(cell) {
            if !inside(cell) {
                reached = true;
            } else if !seen[at(cell)] && same(cell) {
                seen[at(cell)] = true;
                out.push(cell);
            }
        }
    }
    (out, reached)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stamp() -> Stamp {
        Stamp {
            size: ivec2(3, 2),
            cells: vec![1, 2, 3, 0, 5, 6 | FLIP_X],
        }
    }

    #[test]
    fn six_turns_of_a_hexagon_are_none_and_flips_undo_themselves() {
        let one = Stamp::one(7);
        let mut turned = one.clone();
        let mut all = vec![];
        for _ in 0..6 {
            assert!(!all.contains(&turned), "{turned:x?}");
            all.push(turned.clone());
            for flip in [FLIP_X, FLIP_Y] {
                let flipped = turned.hexagons_flipped(flip);
                assert!(flipped != turned && flipped.hexagons_flipped(flip) == turned);
            }
            assert_eq!(turned.hexagons_turned(true).hexagons_turned(false), turned);
            turned = turned.hexagons_turned(true);
        }
        assert_eq!(turned, one);
        // Mirrored, it turns the other way.
        let (a, b) = (
            one.hexagons_turned(true).hexagons_flipped(FLIP_X),
            one.hexagons_flipped(FLIP_X),
        );
        assert_eq!(a, b.hexagons_turned(false));
        assert_eq!(tile(a.cells[0]), 7);
    }

    #[test]
    fn a_stamp_comes_back_after_two_flips_or_four_turns() {
        let stamp = stamp();
        assert_eq!(stamp.flipped_x().flipped_x(), stamp);
        assert_eq!(stamp.flipped_y().flipped_y(), stamp);
        let right = stamp.turned(true);
        assert_eq!(right.size, ivec2(2, 3));
        assert_eq!(
            right.get(ivec2(1, 0)),
            1 | FLIP_X | FLIP_D,
            "the first one is top right now"
        );
        assert_eq!(right.get(ivec2(0, 0)), 0);
        assert_eq!(right.turned(false), stamp);
        assert_eq!(right.turned(true).turned(true).turned(true), stamp);
        assert_eq!(right.turned(true), stamp.flipped_x().flipped_y());
        assert_eq!(stamp.repeated(ivec2(-1, 3)), 6 | FLIP_X);
    }

    #[test]
    fn cells_are_read_back_as_they_were_written_in_every_coding() {
        let mut grid = Grid::default();
        grid.reach(ivec2(-3, -20), ivec2(5, 2));
        for (i, cell) in [ivec2(-3, -20), ivec2(5, 2), ivec2(0, 0)].into_iter().enumerate() {
            grid.set(cell, (7 + i as u32) | FLIP_D);
        }
        let whole = grid.part(grid.origin, grid.origin + grid.size - 1);
        for coding in [Coding::Csv, Coding::Plain, Coding::Zlib, Coding::Gzip] {
            let [encoding, compression] = coding.names();
            let data: Value = serde_json::from_str(&coding.write(&whole, "  ")).unwrap();
            let chunk = json!({
                "x": grid.origin.x, "y": grid.origin.y, "width": grid.size.x, "height": grid.size.y, "data": data,
            });
            let layer = json!({ "encoding": encoding, "compression": compression, "chunks": [chunk] });
            assert_eq!(Grid::read(&layer).unwrap(), grid, "{coding:?}");
        }
        assert_eq!(grid.used(), Some([ivec2(-3, -20), ivec2(5, 2)]));
        assert!(Grid::read(&json!({ "width": 9, "height": 1, "data": [1] })).is_err());
    }

    #[test]
    fn a_line_has_no_gaps_and_a_filled_area_stops_at_other_tiles() {
        for to in [ivec2(7, 3), ivec2(-7, 3), ivec2(2, -9), ivec2(0, 0)] {
            let line = line(IVec2::ZERO, to);
            assert_eq!((line[0], line[line.len() - 1]), (IVec2::ZERO, to));
            assert!(line.windows(2).all(|w| (w[1] - w[0]).abs().max_element() == 1));
        }
        let wall = |cell: IVec2| cell.x != 3;
        let (cells, reached) = joined(TileShape::Square, IVec2::ZERO, [ivec2(0, 0), ivec2(9, 4)], wall);
        assert_eq!(cells.len(), 15);
        assert!(reached);
        let ring = |cell: IVec2| cell.abs().max_element() < 2;
        assert!(!joined(TileShape::Square, IVec2::ZERO, [ivec2(-4, -4), ivec2(4, 4)], ring).1);
    }
}
