//! The cells of a block map in a file: runs along X, by block and turn.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::IVec3;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

use super::{Cells, SIDE, cell_of};

/// The same block in many cells.
#[derive(ponko_macros::Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Same {
    /// Its name.
    block: String,
    /// Its quarter turns to the left, seen from above.
    #[serde(default, skip_serializing_if = "is_zero")]
    turned: u8,
    /// Where: x, y and z of a first cell, and how many there are along X.
    at: Vec<[i32; 4]>,
}

fn is_zero(turned: &u8) -> bool {
    *turned == 0
}

pub(super) fn serialize<S: Serializer>(cells: &Cells, to: S) -> Result<S::Ok, S::Error> {
    // Row after row, however the chunks lie.
    let mut rows: Vec<([i32; 2], i32, u32)> = Vec::new();
    for (at, chunk) in &cells.chunks {
        let full = chunk.cells.iter().enumerate().filter(|(_, value)| **value != 0);
        rows.extend(full.map(|(slot, value)| {
            let cell = cell_of(IVec3::from_array(*at), slot);
            ([cell.y, cell.z], cell.x, *value)
        }));
    }
    rows.sort_unstable();
    let mut found: BTreeMap<(&str, u32), Vec<[i32; 4]>> = BTreeMap::new();
    for ([y, z], x, value) in rows {
        let (kind, turned) = ((value - 1) / 4, (value - 1) % 4);
        let runs = found.entry((&cells.kinds[kind as usize], turned)).or_default();
        match runs.last_mut() {
            Some(run) if [run[1], run[2]] == [y, z] && run[0] + run[3] == x => run[3] += 1,
            _ => runs.push([x, y, z, 1]),
        }
    }
    let all = found.into_iter().map(|((block, turned), at)| Same {
        block: block.to_string(),
        turned: turned as u8,
        at,
    });
    to.collect_seq(all)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Cells, D::Error> {
    let mut cells = Cells::default();
    for same in Vec::<Same>::deserialize(from)? {
        let name: Arc<str> = same.block.into();
        let value = 1 + 4 * cells.kind(&name) + u32::from(same.turned % 4);
        for [x, y, z, count] in same.at {
            // The first cell says whether a whole piece fits; `put` the rest.
            if !(1..=1024 * SIDE).contains(&count) {
                let wrong = format!(
                    "a run of {count} \"{name}\" at ({x}, {y}, {z}): it has 1 to {}",
                    1024 * SIDE
                );
                return Err(D::Error::custom(wrong));
            }
            for step in 0..count {
                if !cells.put(IVec3::new(x.saturating_add(step), y, z), value) {
                    let wrong = format!("\"{name}\" at ({x}, {y}, {z}) is too far away, or the map is too large");
                    return Err(D::Error::custom(wrong));
                }
            }
        }
    }
    Ok(cells)
}
