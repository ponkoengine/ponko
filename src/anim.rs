//! Animate 3D models by playing and blending clips on a skeleton
//! (feature `3d`). Each `SkeletonJoint` holds a joint's parent and rest
//! pose. For sprite sheets and 2D rigs, see [`sheet`](crate::sheet) and
//! [`skeleton2d`](crate::skeleton2d).
//!
//! See [Animated characters](https://ponko.dev/guide/3d-animation.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `3d-animation.md`. Game: Shard Grove, played
//! headless by `tests/shard_grove.rs`. Tests: `tests/character_clips.rs`,
//! `tests/character_graph.rs`, `tests/animator_checked.rs`, `tests/retarget.rs`, `tests/morph3d.rs`
//! and the skinning render tests. Platforms: Linux, macOS and Windows, headless (the workspace
//! tests in the list of checks). Graphics: offscreen render tests, required on Windows (DirectX 12
//! on the WARP software adapter) and run on Linux and macOS only where a GPU is found.
//!
//! The state machine's indices, parameters, conditions, transitions and
//! events are here in every build: the 3D `AnimationGraph` and the 2D
//! [`SkeletonGraph`](crate::skeleton2d::SkeletonGraph) share them.

#![deny(missing_docs)]
#[cfg(feature = "3d")]
pub use crate::three::{
    AnimatedProperty, AnimationClip, AnimationGraph, AnimationLayer, AnimationState, AnimationTrack, Animator,
    AttachToJoint, CharacterAnimator, GraphNow, GraphValue, HumanBone, HumanoidMap, Interpolation, JointAnimation,
    JointMask, LayerBlend, LayerId, MaterialProperty, MorphAnimation, MorphFrame, MorphTarget, MorphWeights, Motion,
    MotionChild, PlayOnce, PropertyAnimation, RetargetError, Retargeter, RootMotion, Skeleton, SkeletonJoint,
    SkeletonPose, SkinOf, look_at_joint, two_bone_ik,
};
#[doc(hidden)]
pub use graph::file::GraphFile;
pub use graph::{
    AnimationCondition, AnimationEvent, AnimationGraphError, AnimationParameter, AnimationTransition, ParamId, StateId,
};
pub(crate) use ponko_anim::graph;
