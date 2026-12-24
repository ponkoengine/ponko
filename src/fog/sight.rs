//! What can be seen from one cell, in whole numbers: nothing here depends on
//! the machine.

use glam::IVec2;

/// What stands in the way: cells on straight axes, row by row.
pub(super) struct Ground<'a> {
    pub size: IVec2,
    /// How high somebody has to be to see over a cell; 255 for nobody.
    pub tall: &'a [u8],
    /// How high the ground of a cell is.
    pub levels: &'a [u8],
    /// The highest `tall` of each block of [`BLOCK`] by [`BLOCK`] cells.
    pub tops: &'a [u8],
    /// The axes are those of hexagons, 60 degrees apart.
    pub hex: bool,
}

/// Cells along each side of a block in [`Ground::tops`].
pub(super) const BLOCK: i32 = 8;
/// No unit sees further than this many cells.
pub(super) const FURTHEST: i32 = 255;

/// Who looks, apart from where from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Eye {
    /// The square of how far it sees, in cells.
    pub far2: i32,
    /// How high it is.
    pub level: u8,
    /// Which way it looks, and the cosine of how far to each side, in 1024ths.
    pub cone: Option<(IVec2, i32)>,
}

impl Eye {
    /// The cells to each side that can be in sight.
    fn reach(&self, hex: bool) -> i32 {
        // Along the axes of hexagons a circle reaches 2 / sqrt(3) as far.
        let far2 = if hex { self.far2 * 4 / 3 } else { self.far2 };
        root(far2).min(FURTHEST)
    }

    fn sees_toward(&self, by: IVec2, hex: bool) -> bool {
        let Some((dir, cos)) = self.cone else { return true };
        if by == IVec2::ZERO {
            return true;
        }
        // Twice the scalar product, on axes that needn't be square.
        let dot = |a: IVec2, b: IVec2| {
            let (a, b) = (a.as_i64vec2(), b.as_i64vec2());
            2 * (a.x * b.x + a.y * b.y) + if hex { a.x * b.y + a.y * b.x } else { 0 }
        };
        let (along, cos) = (dot(dir, by), i64::from(cos));
        let signed = |square: i128, of: i64| if of < 0 { -square } else { square };
        let ours = i128::from(along) * i128::from(along) * (1 << 20);
        let least = i128::from(cos * cos) * i128::from(dot(dir, dir)) * i128::from(dot(by, by));
        signed(ours, along) >= signed(least, cos)
    }
}

/// The whole part of a square root.
pub(super) fn root(n: i32) -> i32 {
    let mut r = f64::from(n.max(0)).sqrt() as i32;
    while r * r > n {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= n {
        r += 1;
    }
    r
}

/// Cells in a square around one: a bit for each.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct Mask {
    pub reach: i32,
    words: usize,
    bits: Vec<u64>,
}

impl Mask {
    fn clear(&mut self, reach: i32) {
        self.reach = reach;
        let side = (2 * reach + 1) as usize;
        self.words = side.div_ceil(64);
        self.bits.clear();
        self.bits.resize(self.words * side, 0);
    }

    fn set(&mut self, by: IVec2) {
        let at = (by + self.reach).as_uvec2();
        self.bits[at.y as usize * self.words + at.x as usize / 64] |= 1 << (at.x % 64);
    }

    /// Every cell in it, as seen from the middle.
    pub fn cells(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.bits.iter().enumerate().flat_map(move |(i, &word)| {
            let start = IVec2::new((i % self.words) as i32 * 64, (i / self.words) as i32) - self.reach;
            let mut left = word;
            std::iter::from_fn(move || {
                let bit = left.trailing_zeros();
                left &= left.wrapping_sub(1);
                (bit < 64).then(|| start + IVec2::new(bit as i32, 0))
            })
        })
    }
}

/// A row of a quarter, and the slopes it is seen between, as fractions.
#[derive(Clone, Copy)]
pub(super) struct Row {
    depth: i32,
    start: (i32, i32),
    end: (i32, i32),
}

impl Ground<'_> {
    fn index(&self, at: IVec2) -> Option<usize> {
        let inside = at.x >= 0 && at.y >= 0 && at.x < self.size.x && at.y < self.size.y;
        inside.then(|| (at.y * self.size.x + at.x) as usize)
    }

    /// Whether nobody on `level` sees past this cell.
    fn stops(&self, at: IVec2, level: u8) -> bool {
        self.index(at).is_none_or(|i| self.tall[i] > level)
    }

    /// Whether the cell itself is seen from `level`, once the way is free:
    /// a wall is, higher ground isn't.
    fn shows(&self, at: IVec2, level: u8) -> bool {
        self.index(at).is_some_and(|i| self.levels[i] <= level)
    }

    /// Whether nothing within `reach` of `from` is higher than `level`.
    fn is_open(&self, from: IVec2, reach: i32, level: u8) -> bool {
        let across = (self.size.x + BLOCK - 1) / BLOCK;
        let lo = (from - reach).max(IVec2::ZERO) / BLOCK;
        let hi = (from + reach).min(self.size - 1) / BLOCK;
        (lo.y..=hi.y).all(|y| {
            let row = (y * across) as usize;
            self.tops[row + lo.x as usize..=row + hi.x as usize]
                .iter()
                .all(|&top| top <= level)
        })
    }

    /// Puts what `eye` sees from `from`, a cell of the ground, into `mask`.
    /// Between two eyes on one level and with one range it goes both ways.
    pub fn look(&self, from: IVec2, eye: Eye, mask: &mut Mask, rows: &mut Vec<Row>) {
        let reach = eye.reach(self.hex);
        mask.clear(reach);
        let mut see = |by: IVec2| {
            if self.shows(from + by, eye.level) && eye.sees_toward(by, self.hex) {
                mask.set(by);
            }
        };
        let open = self.is_open(from, reach, eye.level);
        if self.hex {
            for y in -reach..=reach {
                for x in -reach..=reach {
                    let by = IVec2::new(x, y);
                    if x * x + y * y + x * y <= eye.far2 && (open || self.hex_way(from, from + by, eye.level)) {
                        see(by);
                    }
                }
            }
            return;
        }
        if open {
            for y in -reach..=reach {
                let half = root(eye.far2 - y * y).min(reach);
                (-half..=half).for_each(|x| see(IVec2::new(x, y)));
            }
            return;
        }
        // Symmetric shadow casting: each quarter row by row, from the inside
        // out, between the slopes the rows before left free. A floor cell is
        // seen if its middle is, which is what makes it go both ways.
        see(IVec2::ZERO);
        for quarter in 0..4 {
            let turned = |depth: i32, col: i32| match quarter {
                0 => IVec2::new(col, -depth),
                1 => IVec2::new(depth, col),
                2 => IVec2::new(col, depth),
                _ => IVec2::new(-depth, col),
            };
            rows.clear();
            rows.push(Row {
                depth: 1,
                start: (-1, 1),
                end: (1, 1),
            });
            while let Some(mut row) = rows.pop() {
                let Row {
                    depth, end: (en, ed), ..
                } = row;
                if depth > reach {
                    continue;
                }
                // What is past the circle in this row hides nothing in it.
                let half = root(eye.far2 - depth * depth).min(reach);
                let (sn, sd) = row.start;
                let first = (2 * depth * sn + sd).div_euclid(2 * sd).max(-half);
                let last = -(ed - 2 * depth * en).div_euclid(2 * ed);
                let mut before = None;
                for col in first..=last.min(half) {
                    let by = turned(depth, col);
                    let wall = self.stops(from + by, eye.level);
                    if wall || (col * sd >= depth * sn && col * ed <= depth * en) {
                        see(by);
                    }
                    let edge = (2 * col - 1, 2 * depth);
                    match before {
                        Some(true) if !wall => row.start = edge,
                        Some(false) if wall => rows.push(Row {
                            depth: depth + 1,
                            start: row.start,
                            end: edge,
                        }),
                        _ => {}
                    }
                    before = Some(wall);
                }
                if before == Some(false) {
                    rows.push(Row {
                        depth: depth + 1,
                        ..row
                    });
                }
            }
        }
    }

    /// Whether the straight way between the middles of two hexagons is free.
    /// Where it runs along a side, one of the two lines of cells is enough.
    fn hex_way(&self, a: IVec2, b: IVec2, level: u8) -> bool {
        // The same cells whichever end one asks from.
        let (a, b) = if (a.x, a.y) <= (b.x, b.y) { (a, b) } else { (b, a) };
        let by = b - a;
        let steps = by.x.abs().max(by.y.abs()).max((by.x + by.y).abs());
        let free = |nudge: i32| {
            (1..steps).all(|i| {
                let unit = steps * 1024;
                let x = by.x * i * 1024 + nudge;
                let y = by.y * i * 1024 + 2 * nudge;
                let z = -x - y;
                let near = |v: i32| (v + unit / 2).div_euclid(unit);
                let (mut rx, mut ry, rz) = (near(x), near(y), near(z));
                let off = |v: i32, r: i32| (v - r * unit).abs();
                let (dx, dy, dz) = (off(x, rx), off(y, ry), off(z, rz));
                if dx > dy && dx > dz {
                    rx = -ry - rz;
                } else if dy > dz {
                    ry = -rx - rz;
                }
                !self.stops(a + IVec2::new(rx, ry), level)
            })
        };
        steps < 2 || free(1) || free(-1)
    }
}

/// The cosine and sine of an angle, the same on every machine.
pub(super) fn cos_sin(angle: f32) -> (f32, f32) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let turn = f64::from(angle).rem_euclid(TAU);
    let quarter = (turn / FRAC_PI_2 + 0.5) as i32;
    let x = turn - f64::from(quarter) * FRAC_PI_2;
    let x2 = x * x;
    let sin = x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0))));
    let cos = 1.0 - x2 / 2.0 * (1.0 - x2 / 12.0 * (1.0 - x2 / 30.0 * (1.0 - x2 / 56.0 * (1.0 - x2 / 90.0))));
    let (cos, sin) = match quarter % 4 {
        0 => (cos, sin),
        1 => (-sin, cos),
        2 => (-cos, -sin),
        _ => (sin, -cos),
    };
    (cos as f32, sin as f32)
}
