//! Roads as plain data: the network, how one is drawn and built, the meshes,
//! the ground beside them and the way along them. The engine's
//! `src/roads/` has the picture of it in a game (`RoadView`) and the page of
//! the module.

#![deny(missing_docs)]

mod crossing;
mod earth;
mod kind;
#[doc(hidden)]
pub mod mesh;
#[doc(hidden)]
pub mod network;
mod plan;
mod way;

pub use crossing::{RoadLaneId, RoadTurn};
pub use earth::RoadEarth;
pub use kind::{RoadBar, RoadKind, RoadLane, RoadLook, RoadPost};
pub use network::{JointId, PieceId, RoadChange, RoadJoint, RoadNetwork, RoadPiece, RoadSnap, RoadSpot};
pub use plan::{Bend, RoadGround, RoadOptions, RoadPlan, RoadProblem};
pub use way::{RoadWay, RoadWaySpot, RoadWayTurn};
