//! Roads, tracks, walls and fences drawn with the mouse: a network that
//! snaps, bends, shapes the ground, builds bridges and tells vehicles the
//! way.
//!
//! See [Roads and rails](https://ponko.dev/guide/roads.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `roads.md`. Game: none yet. Tests:
//! `tests/roads.rs`. Platforms: Linux, macOS and Windows, headless (the workspace tests in the list
//! of checks). Graphics: pictures of a small town by day and in the evening were looked at on
//! macOS. Rust only.
//!
//! - [`RoadNetwork`] is the network: plain data that the simulation changes.
//! - [`RoadKind`] is what a road is like: width, lanes, limits, prices, looks.
//! - [`RoadNetwork::snap`], [`plan`](RoadNetwork::plan) and
//!   [`build`](RoadNetwork::build) draw a road; the [`RoadChange`] takes it back.
//! - [`RoadEarth`] is the ground with the roads in it, [`RoadView`] the picture.
//! - [`RoadNetwork::way`] is the way of a vehicle, and
//!   [`RoadNetwork::on`] where it is on it.

#![deny(missing_docs)]

mod crossing;
mod earth;
mod kind;
mod mesh;
mod network;
mod plan;
mod view;
mod way;

pub use crossing::{RoadLaneId, RoadTurn};
pub use earth::RoadEarth;
pub use kind::{RoadBar, RoadKind, RoadLane, RoadLook, RoadPost};
pub use network::{JointId, PieceId, RoadChange, RoadJoint, RoadNetwork, RoadPiece, RoadSnap, RoadSpot};
pub use plan::{Bend, RoadGround, RoadOptions, RoadPlan, RoadProblem};
pub use view::RoadView;
pub use way::{RoadWay, RoadWaySpot, RoadWayTurn};
