#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

pub mod clock;
pub mod color;
pub mod ease;
pub mod error;
pub mod math;
pub mod random;
pub mod rect;
#[doc(hidden)]
pub mod suggest;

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
    pub use ponko_ecs::{Component, Entity};
}
