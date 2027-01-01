#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]

pub mod ai;
pub mod flow;
pub mod formation;
pub mod nav2d;
#[cfg(feature = "navmesh")]
pub mod nav3d;
pub mod orders;
#[cfg(all(test, feature = "navmesh"))]
mod test_mesh;

use ponko_base::frame_pool;
