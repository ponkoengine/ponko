//! Flow fields: one shortest-path computation that every agent shares.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::flow::{FlowField, NavGrid};
//!
//! let mut map = NavGrid::new(100, 80, 4.0); // 100 x 80 cells of 4 units
//! for y in 0..60 {
//!     map.set_cost(40, y, NavGrid::WALL);
//! }
//! let mut flow = FlowField::new();
//! flow.compute(&map, &[vec2(390.0, 10.0)]); // one goal or many
//! let way = flow.direction_at(vec2(10.0, 10.0));
//! assert!(way.length() > 0.9);
//! ```
//!
//! See [Pathfinding](https://ponko.dev/guide/pathfinding.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! A [`FlowField`] holds, for every cell of a [`NavGrid`], the way to the
//! nearest goal. Computing it costs about as much as one pathfinding search
//! over the whole map; after that, each of a million agents asks
//! [`FlowField::direction_at`], a lookup, from inside `par_for_each`.

pub use ponko_nav::flow::{FlowField, FlowStatus, NavGrid, RawFlowView};
pub use ponko_nav::formation::{Arrangement, Facing, Formation};
pub use ponko_nav::orders::{GroupOrder, OrderId};

use crate::tilemap::TileMap;
use ponko_nav::flow::{TileLayer, Tiles};

impl TileLayer for TileMap {
    fn tiles(&self) -> Tiles<'_> {
        Tiles {
            size: self.size,
            tile_size: self.tile_size,
            shape: self.shape,
            tiles: &self.tiles,
            empty: Self::EMPTY,
        }
    }
}
