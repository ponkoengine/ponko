//! Animate 3D models by playing and blending clips on a skeleton
//! (feature `3d`). Each `SkeletonJoint` holds a joint's parent and rest
//! pose. For sprite sheets and 2D rigs, see [`sheet`](crate::sheet) and
//! [`skeleton2d`](crate::skeleton2d).
//!
//! ```
//! use ponko::anim::CharacterAnimator;
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     let hero = ctx.gfx.load_character("models/hero.glb").with_graph("models/hero-moves.json");
//!     ctx.world.spawn((d3::Transform::default(), hero));
//! }
//!
//! fn jump(ctx: &mut Ctx) {
//!     if ctx.input.key_pressed(Key::Space) {
//!         ctx.world.query::<&mut CharacterAnimator>().for_each(|hero| hero.fire("jump"));
//!     }
//! }
//! ```
//!
//! See [Animated characters](https://ponko.dev/guide/3d-animation.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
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
pub use graph::{
    AnimationCondition, AnimationEvent, AnimationGraphError, AnimationParameter, AnimationTransition, ParamId, StateId,
};
#[doc(hidden)]
pub use graph::{field::Field as BlendField, file::GraphFile};
pub(crate) use ponko_anim::graph;
