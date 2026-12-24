#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

pub mod error;

/// What the examples in this crate's documentation name, as `ponko::prelude`
/// has it.
#[doc(hidden)]
pub mod prelude {
    pub use crate::error::{Error, ErrorKind};
}
