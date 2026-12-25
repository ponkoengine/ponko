//! 2D skeletons: the data (bones, slots, attachments, clips, constraints),
//! the files it is read from and written to, and the pose of one that plays.

mod atlas;
mod clip;
pub(crate) mod data;
mod graph;
pub(crate) mod json;
mod path;
mod physics;
mod skeleton;
mod spine;

pub use atlas::SpineAtlas;
pub use clip::{
    Bezier, BoneChannel, BoneTrack, ChannelTrack, Clip, Curve, DeformTrack, IkTrack, Keyframe, PathTrack, PhysicsTrack,
    SlotTrack, TransformTrack,
};
pub use data::{
    Attachment, Bone, BonePose, ClipId, ClipRef, ClippingMask, IkConstraint, Inherit, MeshVertex, SkeletonData,
    SkeletonError, SkinnedMesh, Slot, SpritePart, TransformConstraint,
};
pub use graph::{SkeletonGraph, SkeletonMotion, SkeletonState};
pub use path::{PathConstraint, PathPosition, PathRotate, PathShape, PathSpacing};
pub use physics::PhysicsConstraint;
pub use skeleton::Skeleton;
