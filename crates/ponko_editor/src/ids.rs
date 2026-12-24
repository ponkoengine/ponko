//! Maps and sets of entities. Moving thousands asks for tens of thousands of
//! them in every frame, and the hash that `HashMap` has by itself is made
//! for keys of strangers.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use crate::document::Id;

pub type Ids = HashSet<Id, BuildHasherDefault<Spread>>;
pub type ById<T> = HashMap<Id, T, BuildHasherDefault<Spread>>;

/// Spreads the bits of one id.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spread(u64);

impl Hasher for Spread {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u64(&mut self, id: u64) {
        let spread = (self.0.rotate_left(5) ^ id).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        // The map takes the lowest bits, which the multiplication mixed
        // the least.
        self.0 = spread ^ (spread >> 32);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}
