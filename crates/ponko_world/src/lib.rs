#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]
// Much is public only for the engine's own files, which ask for no more.
#![allow(clippy::new_without_default)]

pub mod attach;
pub mod collision;
pub mod events;
pub mod hierarchy;
pub mod moving_platform;
pub mod spatial;
pub mod time;
#[doc(hidden)]
pub mod walker;
#[doc(hidden)]
pub mod walls;

#[cfg(feature = "3d")]
use ponko_base::d3;
#[cfg(test)]
use ponko_base::random;
use ponko_base::{d2, error, frame_pool, suggest};
use ponko_reflect as reflect;
