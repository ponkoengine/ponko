#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]

#[cfg(any(feature = "2d", feature = "3d"))]
mod links;
#[doc(hidden)]
pub mod pair;
#[cfg(feature = "2d")]
pub mod physics2d;
#[cfg(feature = "3d")]
pub mod physics3d;
#[cfg(any(feature = "2d", feature = "3d"))]
mod walls;

#[cfg(feature = "3d")]
use ponko_base::{error, frame_pool, profile_scope};
#[cfg(any(feature = "2d", feature = "3d"))]
use ponko_reflect as reflect;
#[cfg(feature = "3d")]
use ponko_world::attach;
#[cfg(any(feature = "2d", feature = "3d"))]
use ponko_world::{collision, events, hierarchy, moving_platform};

/// What the engine calls these, for the links in the docs.
#[allow(unused_imports)]
mod d2 {
    #[cfg(feature = "2d")]
    pub use crate::physics2d::{
        Character2D as Character, Collider, Ground2D as Ground, Joint2D as Joint, JointAxis2D as JointAxis,
        Penetration, Physics, PhysicsState, PointHit, QueryFilter, RayHit as Hit, RigidBody, Shape, Velocity,
    };
    pub use ponko_base::transform::Transform2D as Transform;
}
/// The same in 3D.
#[cfg(feature = "3d")]
#[allow(unused_imports)]
mod d3 {
    pub use crate::physics3d::{
        Car, CarInput, CarState, Character3D as Character, Collider3D as Collider, ColliderFocus, CollisionMesh,
        CollisionMeshData, ContactModifier3D as ContactModifier, ContactPair3D as ContactPair, DrivenWheels,
        FrictionCurve, Ground3D as Ground, Hit3D as Hit, HitZone, HitZones, Joint3D as Joint, JointAxis3D as JointAxis,
        Penetration3D as Penetration, Physics3D as Physics, Physics3DState as PhysicsState, PointHit3D as PointHit,
        QueryFilter3D as QueryFilter, Ragdoll3D as Ragdoll, RagdollBone, RigidBody3D as RigidBody, Shape3D as Shape,
        SquareColliderFocus, TerrainCollider, Vehicle3D as Vehicle, Velocity3D as Velocity, Wheel3D as Wheel,
        WheelModel, ZoneShape,
    };
    pub use ponko_base::transform::Transform3D as Transform;
}
#[cfg(feature = "3d")]
#[allow(unused_imports)]
mod anim {
    pub use ponko_render::three::{HumanBone, HumanoidMap, Skeleton};
}
