#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]
// Much is public only for the engine's own files, which ask for no more.
#![allow(clippy::new_without_default)]

pub mod locale;
pub mod text;

use ponko_base::{color, error};
