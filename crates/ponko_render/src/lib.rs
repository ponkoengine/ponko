#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]
// Without a window nothing draws; what a scene is made of stays.
// What only this crate's own tests use is built for the engine's as well.
#![cfg_attr(
    any(not(feature = "window"), all(feature = "test-support", not(test))),
    allow(dead_code)
)]
// Much is public only for the engine's own files, which ask for no more.
#![allow(clippy::len_without_is_empty, clippy::should_implement_trait)]
// Whether the texture tables are `Send + Sync` is proven through wgpu's
// internals, deeper than the default limit of 128 (newer compilers count
// every step of it).
#![recursion_limit = "256"]

// The derives of `ponko_macros` name this crate, here and in its examples.
extern crate self as ponko_render;

pub mod camera;
#[doc(hidden)]
pub mod light2d;
#[doc(hidden)]
pub mod post2d;
pub mod render;
#[doc(hidden)]
pub mod sprite_material;
#[cfg(feature = "3d")]
#[doc(hidden)]
pub mod three;
#[cfg(feature = "video")]
#[doc(hidden)]
pub mod video;

// What is below this crate, under the names the engine has for it.
pub(crate) use names::ecs;
#[cfg(any(feature = "window", feature = "3d"))]
pub(crate) use names::perf;
#[cfg(feature = "window")]
pub(crate) use names::profiler;
#[cfg(feature = "3d")]
pub(crate) use names::{anim, d3};
pub(crate) use ponko_base::{color, error, hierarchy, suggest, texture};
#[cfg(feature = "3d")]
pub(crate) use ponko_base::{frame_pool, particles, profile_scope, random};

/// The engine's names for what the renderer uses, so that code moves between
/// the two crates as it is.
#[allow(unused_imports)] // some are the tests' alone
mod names {
    /// `ponko::perf`
    pub mod perf {
        pub use ponko_base::clock::Instant;
        pub use ponko_base::scope::ProfileScope;
    }
    /// `ponko::ecs`
    pub mod ecs {
        pub use ponko_base::transform::Transform2D;
    }
    /// `ponko::profiler`
    pub mod profiler {
        pub use crate::render::report::{GpuPass, PassSpan};
    }
    /// `ponko::anim`
    #[cfg(feature = "3d")]
    pub mod anim {
        pub use crate::three::{
            AnimationClip, AnimationTrack, Interpolation, JointAnimation, MorphAnimation, MorphFrame, MorphTarget,
            MorphWeights, Skeleton, SkeletonJoint,
        };
        pub use ponko_anim::graph::{self, AnimationCondition, AnimationEvent, AnimationParameter};
    }
    /// `ponko::d3`
    #[cfg(feature = "3d")]
    pub mod d3 {
        pub use crate::camera::views3d::View3D as View;
        pub use crate::three::{
            Camera3D as Camera, Line3D as Line, ParticleBlend3D as ParticleBlend, ParticleEmitter3D as ParticleEmitter,
            ParticleSettings3D as ParticleSettings, Post, Transform3D as Transform, ViewModel,
        };
    }
}
