//! [`FogOfWar`] in a save: every grid as runs of equal cells.

use glam::{UVec2, Vec2};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

use super::FogOfWar;
use crate::tilemap::TileShape;

#[derive(Serialize, Deserialize)]
#[serde(remote = "TileShape")]
enum Shape {
    Square,
    Isometric,
    Staggered { columns: bool, even: bool },
    Hexagon { pointy: bool, even: bool, side: f32 },
}

#[derive(Serialize, Deserialize)]
struct Saved {
    size: UVec2,
    cell: Vec2,
    #[serde(with = "Shape")]
    shape: TileShape,
    origin: Vec2,
    on_ground: bool,
    /// How many cells, and what is in them, again and again.
    walls: Vec<u32>,
    levels: Vec<u32>,
    now: Vec<u32>,
    seen: Vec<u32>,
}

fn runs(cells: impl Iterator<Item = u32>) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for cell in cells {
        match out.as_mut_slice() {
            [.., count, last] if *last == cell => *count += 1,
            _ => out.extend([1, cell]),
        }
    }
    out
}

/// Fills `cells` with `runs`; whether they are as many.
fn fill<T>(cells: &mut [T], runs: &[u32], to: impl Fn(&mut T, u32)) -> bool {
    let mut left = cells.iter_mut();
    for run in runs.chunks(2) {
        let &[count, value] = run else { return false };
        for _ in 0..count {
            let Some(cell) = left.next() else { return false };
            to(cell, value);
        }
    }
    left.next().is_none()
}

impl Serialize for FogOfWar {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let bytes = |cells: &[u8]| runs(cells.iter().map(|&c| u32::from(c)));
        Saved {
            size: self.size,
            cell: self.cell,
            shape: self.shape,
            origin: self.origin,
            on_ground: self.on_ground,
            walls: runs(self.cells.tall.iter().map(|&t| u32::from(t == u8::MAX))),
            levels: bytes(&self.cells.levels),
            now: runs(self.cells.now.iter().copied()),
            seen: runs(self.cells.seen.iter().copied()),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for FogOfWar {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let saved = Saved::deserialize(d)?;
        let (size, cell) = (saved.size, saved.cell);
        let good = size.min_element() > 0
            && u64::from(size.x) * u64::from(size.y) <= 1 << 24
            && cell.is_finite()
            && cell.min_element() > 0.0
            && saved.origin.is_finite();
        // Before room is made for them.
        let cells = |runs: &[u32]| runs.iter().step_by(2).map(|&n| u64::from(n)).sum::<u64>();
        let same = [&saved.walls, &saved.levels, &saved.now, &saved.seen].map(|runs| cells(runs));
        if !good || same.iter().any(|&n| n != same[0] || n > 1 << 26) {
            return Err(D::Error::custom(
                "a fog of war with no size, or not one value for each cell",
            ));
        }
        let mut fog = Self::made(size, cell, saved.shape).with_origin(saved.origin);
        fog.on_ground = saved.on_ground;
        let on = &mut fog.cells;
        let mut whole = fill(&mut on.levels, &saved.levels, |to, v| *to = v.min(255) as u8);
        on.tall.copy_from_slice(&on.levels);
        whole &= fill(&mut on.tall, &saved.walls, |to, wall| {
            if wall != 0 {
                *to = u8::MAX;
            }
        });
        whole &= fill(&mut on.now, &saved.now, |to, v| *to = v);
        whole &= fill(&mut on.seen, &saved.seen, |to, v| *to = v);
        if !whole {
            return Err(D::Error::custom("a fog of war without a value for each cell"));
        }
        fog.find_tops();
        // The eyes come with the entities: they count again in the next step.
        fog.anew = true;
        Ok(fog)
    }
}
