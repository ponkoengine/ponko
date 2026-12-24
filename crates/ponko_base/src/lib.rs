#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

// The derives of `ponko_macros` name this crate, here and in its examples.
extern crate self as ponko_base;

pub mod clock;
pub mod color;
pub mod ease;
pub mod error;
#[doc(hidden)]
pub mod floats;
pub mod math;
mod noise;
#[doc(hidden)]
pub mod notes;
#[doc(hidden)]
pub mod path;
pub mod random;
pub mod rect;
#[doc(hidden)]
pub mod suggest;
pub mod texture;
pub mod transform;

/// What the examples in this crate's documentation name, as `ponko::prelude`
/// has it.
#[doc(hidden)]
pub mod prelude {
    pub use crate::color::Color;
    pub use crate::ease::Ease;
    pub use crate::error::{Error, ErrorKind};
    pub use crate::math::*;
    pub use crate::random::{Random, Rng};
    pub use crate::rect::Rect;
    pub use crate::texture::Texture;
    pub use ponko_ecs::{Component, Entity};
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
