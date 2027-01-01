#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

// The derives of `ponko_macros` name this crate, here and in its examples.
extern crate self as ponko_base;

#[doc(hidden)]
pub mod alloc_count;
pub mod clock;
pub mod color;
#[doc(hidden)]
pub mod csv;
#[doc(hidden)]
pub mod curve;
pub mod ease;
pub mod error;
#[doc(hidden)]
pub mod floats;
#[doc(hidden)]
pub mod frame_pool;
#[doc(hidden)]
pub mod hierarchy;
#[doc(hidden)]
pub mod insets;
#[doc(hidden)]
pub mod joint;
#[doc(hidden)]
pub mod log;
pub mod math;
#[doc(hidden)]
pub mod mesh;
pub mod messages;
mod noise;
#[doc(hidden)]
pub mod notes;
#[doc(hidden)]
pub mod panics;
#[doc(hidden)]
pub mod particle_noise;
#[doc(hidden)]
pub mod particles;
#[doc(hidden)]
pub mod parts;
#[doc(hidden)]
pub mod path;
#[doc(hidden)]
pub mod plural;
pub mod random;
#[doc(hidden)]
pub mod reading;
pub mod rect;
#[doc(hidden)]
pub mod running;
#[doc(hidden)]
pub mod same_maths;
#[doc(hidden)]
pub mod scope;
#[doc(hidden)]
pub mod slots;
#[doc(hidden)]
pub mod sniff;
#[doc(hidden)]
pub mod suggest;
pub mod texture;
#[doc(hidden)]
pub mod tile_shape;
pub mod transform;

/// What the examples in this crate's documentation name, as `ponko::prelude`
/// has it.
#[doc(hidden)]
pub mod prelude {
    pub use crate::color::Color;
    pub use crate::ease::Ease;
    pub use crate::error::{Error, ErrorKind};
    pub use crate::math::*;
    pub use crate::profile_scope;
    pub use crate::random::{Random, Rng};
    pub use crate::rect::Rect;
    pub use crate::texture::Texture;
    pub use ponko_ecs::{Component, Entity, World};
}

/// As `ponko::perf`: for the examples, and what `profile_scope!` names.
#[doc(hidden)]
pub mod perf {
    pub use crate::alloc_count::{
        AllocCounts, CountingAllocator, alloc_counts, net_alloc_bytes, note_allocation, note_deallocation,
        thread_alloc_counts, thread_net_alloc_bytes,
    };
    pub use crate::scope::{ProfileScope, ScopeGuard, ScopeTiming, scope_named};
}

/// As `ponko::d2`, for the examples.
#[doc(hidden)]
pub mod d2 {
    pub use crate::transform::Transform2D as Transform;
}

/// As `ponko::d3`, for the examples.
#[doc(hidden)]
pub mod d3 {
    pub use crate::transform::{Transform3D as Transform, flat_distance};
}
