//! Animate 3D models by playing and blending clips on a skeleton
//! (feature `3d`). Each `SkeletonJoint` holds a joint's parent and rest
//! pose. For sprite sheets and 2D rigs, see [`sheet`](crate::sheet) and
//! [`skeleton2d`](crate::skeleton2d).
//!
//! See [3D drawing and animation](https://ponko.dev/guide/3d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `3d.md`. Game: Shard Grove, played headless by
//! `tests/shard_grove.rs`; its package is played headless in the list of checks. Tests:
//! `tests/three.rs`, `tests/lights.rs`, `tests/morph3d.rs` and the 3D render tests. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics:
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: Shard Grove's frame-time baseline for the
//! `baseline` and `webgl2` tiers (`desktop` is recorded on Windows and macOS), and its web build
//! and window played by a person on a real GPU of each OS (#454).
//!
//! The state machine's indices, parameters, conditions, transitions and
//! events are here in every build: the 3D `AnimationGraph` and the 2D
//! [`SkeletonGraph`](crate::skeleton2d::SkeletonGraph) share them.

#![deny(missing_docs)]
pub(crate) mod graph;
#[cfg(feature = "3d")]
pub use crate::three::{
    AnimatedProperty, AnimationClip, AnimationGraph, AnimationLayer, AnimationState, AnimationTrack, Animator,
    AttachToJoint, HumanBone, HumanoidMap, Interpolation, JointAnimation, JointMask, LayerBlend, LayerId,
    MaterialProperty, MorphAnimation, MorphFrame, MorphTarget, MorphWeights, Motion, MotionChild, PropertyAnimation,
    RetargetError, Retargeter, RootMotion, Skeleton, SkeletonJoint, SkinOf, look_at_joint, two_bone_ik,
};
pub use graph::{
    AnimationCondition, AnimationEvent, AnimationGraphError, AnimationParameter, AnimationTransition, ParamId, StateId,
};

/// The 0.2.0 name of [`SkeletonJoint`]. Renamed because `anim::Joint` and the
/// physics joint `d3::Joint` clashed when `anim::*` and `d3::*` were both
/// glob-imported. Goes in 0.3.0.
#[cfg(feature = "3d")]
#[deprecated(
    since = "0.2.1",
    note = "renamed `ponko::anim::SkeletonJoint`: `Joint` clashed with the physics joint `d3::Joint`"
)]
pub type Joint = SkeletonJoint;
