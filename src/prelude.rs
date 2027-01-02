//! The one glob import a game starts with: `use ponko::prelude::*;`.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::d2::*;
//!
//! struct Pose; // the game's own; no clash with the prelude
//! let mut world = World::new();
//! let e = world.spawn((Transform::at(vec2(1.0, 2.0)),));
//! assert_eq!(world.get::<d2::Transform>(e).unwrap().position, vec2(1.0, 2.0));
//! # let _ = Pose;
//! ```
//!
//! See [Getting started](https://ponko.dev/guide/getting-started.html) in the guide.
//!
//! It holds what a typical game touches in its first hour: the game loop
//! ([`Game`], [`Ctx`], [`Phase`], [`Plugin`], [`Error`]), the ECS ([`World`],
//! [`Entity`], [`Query`], [`Commands`]), math (`Vec2`, `Vec3`, `Vec4`, `Quat`,
//! `Mat4` and their constructors, from [`ponko::math`](crate::math)), input
//! ([`Key`], [`MouseButton`], the gamepad types, the action map), [`Color`],
//! textures, sounds and fonts, menus ([`Ui`], [`UiEvent`], [`UiLayout`]),
//! [`Rect`], the entity the camera rigs follow ([`CameraTarget`]),
//! [`Random`], [`Events`], game-state run conditions
//! ([`in_state`]), reflection, and the [`d2`] and `d3` modules, so code for
//! both dimensions can write `d2::Transform` next to `d3::Transform`.
//!
//! Add `use ponko::d2::*;` or `use ponko::d3::*;` for one dimension's names
//! (`Transform`, `Camera`, `RigidBody`, `Physics`, `Hit`, the camera rigs,
//! ...), and import service modules (`ponko::net`, `ponko::perf`,
//! `ponko::render`, `ponko::anim`, ...) where a file needs them. Every item
//! has one path, its home: its topic module (`ponko::render::Material`,
//! `ponko::anim::Animator`), or `d2`/`d3` for the types named after a
//! dimension (`d3::Camera`, `d3::PointLight`). The prelude re-exports a few
//! common ones as the same items. Short generic names a game is likely to
//! define itself (`Pose`, `Material`, `Job`, `Motion`, `Shader`, `Joint`,
//! `State`, `Storage`, `Mesh`, ...) stay out of the prelude, and so does
//! machinery a game implements or names only when it extends the engine
//! (`ponko::assets::AssetSource`, `MemorySource`, `PackSource`).
pub use crate::actions;
pub use crate::actions::{
    Action, ActionId, ActionMap, ActionRef, Axis2Binding, AxisBinding, ButtonBinding, GamepadSelector, PressedInput,
};
pub use crate::assets::Assets;
pub use crate::audio::{AudioBus, Playing, Sound, SoundParams};
pub use crate::away::{PauseWhenAway, PlayerAway};
pub use crate::bag::{Bag, BagsUi, Items};
#[cfg(feature = "3d")]
pub use crate::blocks::{Block, BlockMap};
pub use crate::camera::{CameraTarget, Rect};
#[cfg(any(feature = "physics", feature = "physics3d"))]
#[doc(no_inline)]
pub use crate::collision::{BodyKind, CollisionLayers, CollisionStarted, CollisionStopped, Surface, SurfaceId};
pub use crate::color::Color;
pub use crate::ctx::Ctx;
pub use crate::d2::Sprite;
#[cfg(feature = "3d")]
pub use crate::d3;
pub use crate::day::DayClock;
pub use crate::draw_space::DrawSpace;
pub use crate::error::{Error, ErrorKind};
pub use crate::events::Events;
pub use crate::game::{Game, IntoSystem, Phase, Plugin, SystemId, Systems};
pub use crate::handle::Handle;
pub use crate::hierarchy::{CommandsHierarchy, WorldHierarchy};
pub use crate::input::{
    Gamepad, GamepadAxis, GamepadButton, GamepadStick, Gesture, Key, MouseButton, MouseMotion, WheelAxis, WheelStep,
};
pub use crate::interact::{Usable, Used, Uses};
pub use crate::level_began::{LevelBegan, LevelWhy};
pub use crate::level_memory::{BelongsToLevel, LevelMemory};
pub use crate::look::{LevelLook, Look};
pub use crate::math::Mat4;
pub use crate::math::{IVec2, IVec3, Quat, UVec2, Vec2, Vec3, Vec4, ivec2, ivec3, uvec2, vec2, vec3, vec4};
pub use crate::moving_platform::MovingPlatform;
pub use crate::path::{Path, PathCurve, PathDone, PathEnd, PathFollower, PathSpot};
pub use crate::pointer::{Clickable, Draggable};
pub use crate::profile_scope;
pub use crate::random::{Random, Rng};
pub use crate::reflect::{Describe, Resource, WorldReflect};
pub use crate::scene::{Placement, PrefabParts, SceneRoot};
pub use crate::sequence::{Sequence, SequenceDone, SequenceSignal};
pub use crate::sheet::{SpriteAnimator, SpriteClips, SpriteEvent, SpriteSheet};
pub use crate::smooth::SmoothMotion;
pub use crate::state::{DespawnOnExit, in_stack, in_state};
pub use crate::table::Table;
pub use crate::text::{Font, TextParams, TextShaping};
pub use crate::texture::{DrawParams, Texture, TextureFilter};
pub use crate::time::{RealTime, Time, Turns};
pub use crate::timeline::{CommandsTimelines, PlayWhen, TimelineDone, TimelineEvent, Timelines, WorldTimelines};
pub use crate::timers::{Cooldown, Lifetime, Recent, Repeat};
pub use crate::tween::{CommandsTweens, Ease, Tween, TweenDone, WorldTweens};
pub use crate::wipe::ScreenWipe;
pub use crate::{d2, systems};
pub use ponko_ecs::{Added, Changed, Commands, Component, Entity, HookWorld, Or, Query, Tick, With, Without, World};
pub use serde_json::json;

#[cfg(feature = "3d")]
pub use crate::render::Model;
pub use crate::ui::{Ui, UiEvent, UiId, UiLayout};

/// `Default::default()`, shorter: for the settings you don't name.
///
/// ```
/// use ponko::prelude::*;
/// let quiet = SoundParams { volume: 0.3, ..default() };
/// assert_eq!(quiet.speed, 1.0);
/// ```
#[must_use]
pub fn default<T: Default>() -> T {
    T::default()
}
