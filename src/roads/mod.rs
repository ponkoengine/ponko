//! Roads, tracks, walls and fences drawn with the mouse: a network that
//! snaps, bends, shapes the ground, builds bridges and tells vehicles the
//! way.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::roads::{RoadKind, RoadNetwork, RoadOptions};
//!
//! let flat = |_: Vec2| 0.0; // the height of the ground
//! let mut roads = RoadNetwork::new(RoadKind::country());
//! let plan = roads.plan(&flat, vec3(0.0, 0.0, 0.0), vec3(100.0, 0.0, 0.0), RoadOptions::default());
//! println!("{} m for {} coins", plan.length, plan.cost);
//! let built = roads.build(&plan);
//! assert!(built.is_some());
//! ```
//!
//! See [Roads and rails](https://ponko.dev/guide/roads.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! - [`RoadNetwork`] is the network: plain data that the simulation changes.
//! - [`RoadKind`] is what a road is like: width, lanes, limits, prices, looks.
//! - [`RoadNetwork::snap`], [`plan`](RoadNetwork::plan) and
//!   [`build`](RoadNetwork::build) draw a road; the [`RoadChange`] takes it back.
//! - [`RoadEarth`] is the ground with the roads in it, [`RoadView`] the picture.
//! - [`RoadNetwork::way`] is the way of a vehicle, and
//!   [`RoadNetwork::on`] where it is on it.

#![deny(missing_docs)]

mod view;

pub use ponko_render::three::roads::{
    Bend, JointId, PieceId, RoadBar, RoadChange, RoadEarth, RoadGround, RoadJoint, RoadKind, RoadLane, RoadLaneId,
    RoadLook, RoadNetwork, RoadOptions, RoadPiece, RoadPlan, RoadPost, RoadProblem, RoadSnap, RoadSpot, RoadTurn,
    RoadWay, RoadWaySpot, RoadWayTurn,
};
pub use view::RoadView;
