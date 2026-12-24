//! Place models, cameras, and lights in a 3D scene. The `physics3d`
//! feature adds rigid bodies and colliders to the same scene.
//!
//! See [3D tutorial](https://ponko.dev/guide/tutorial-3d.html) in the guide.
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
//! `use ponko::d3::*;` brings in the types of a 3D world that have a 2D
//! twin or would otherwise carry a `3D` in their name: the transform, the
//! camera, lights, decals, text, lines, trails, particle emitters,
//! reflection probes, the look of the picture and its effects, positional
//! audio, navigation agents, world-space UI panels and the physics (feature
//! `physics3d`). This module is their one path, under these names, so it is
//! the name rustdoc and the guide use.
//!
//! The rest of 3D lives in its topic module: [`render`](crate::render)
//! (meshes, materials, models, shaders, level of detail, render settings),
//! [`anim`](crate::anim) (skeletons, clips, animators, IK),
//! [`terrain`](crate::terrain), [`particles`](crate::particles) (curves and
#![cfg_attr(
    any(feature = "physics", feature = "physics3d"),
    doc = " gradients shared with 2D), [`collision`](crate::collision) (body kinds"
)]
#![cfg_attr(
    not(any(feature = "physics", feature = "physics3d")),
    doc = " gradients shared with 2D), `collision` (body kinds"
)]
//! and collision events, shared with 2D), [`attach`](crate::attach)
//! (3D attachments, `Attached3D`, with the 2D ones) and [`nav`](crate::nav)
//! (navigation mesh baking).
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::d3::*;
//! use ponko::render::MaterialDesc;
//!
//! let desc = MaterialDesc::color(Color::WHITE);
//! let light = PointLight { intensity: 20.0, ..Default::default() };
//! # let _ = (desc, light, Transform::default());
//! ```
//!
//! ## Physics
//!
//! 3D physics with rapier (feature `physics3d`): rigid bodies, colliders
//! (heightfield terrain and triangle meshes too), a character controller
//! and raycast-wheel vehicles as components, stepped inside the simulation
//! clock. [`Transform`] stays the source of truth: set it and the body
//! teleports; moving bodies write their new pose back after every step,
//! and between steps (in windowed games) a pose blended between the last
//! two steps, so motion looks smooth at any frame rate. Turn it on with
#![cfg_attr(feature = "physics3d", doc = " [`Game::physics3d`](crate::game::Game::physics3d).")]
#![cfg_attr(not(feature = "physics3d"), doc = " `Game::physics3d`.")]
#![deny(missing_docs)]

// Types whose home is this module.
#[doc(inline)]
pub use crate::camera::map::MapCamera3D as MapCamera;
pub use crate::camera::rigs3d::{Behind, FirstPersonCamera, OrbitCamera, ThirdPersonCamera};
/// Another 3D camera in the window: split screen, a minimap (see [`SceneSettings::views`](crate::render::SceneSettings::views)).
pub use crate::camera::views3d::View3D as View;
#[doc(inline)]
pub use crate::three::Camera3D as Camera;
#[doc(inline)]
pub use crate::three::Decal3D as Decal;
#[doc(inline)]
pub use crate::three::Line3D as Line;
#[doc(inline)]
pub use crate::three::ParticleBlend3D as ParticleBlend;
#[doc(inline)]
pub use crate::three::ParticleDirection3D as ParticleDirection;
#[doc(inline)]
pub use crate::three::ParticleEmitter3D as ParticleEmitter;
#[doc(inline)]
pub use crate::three::ParticleSettings3D as ParticleSettings;
#[doc(inline)]
pub use crate::three::ParticleShape3D as ParticleShape;
#[doc(inline)]
pub use crate::three::ParticleTurbulence3D as ParticleTurbulence;
#[doc(inline)]
pub use crate::three::PointLight3D as PointLight;
#[doc(inline)]
pub use crate::three::ProbeRefresh;
#[doc(inline)]
pub use crate::three::ReflectionProbe3D as ReflectionProbe;
#[doc(inline)]
pub use crate::three::ReflectionRefresh3D as ReflectionRefresh;
#[doc(inline)]
pub use crate::three::SpotLight3D as SpotLight;
#[doc(inline)]
pub use crate::three::Text3D as Text;
#[doc(inline)]
pub use crate::three::Trail3D as Trail;
#[doc(inline)]
pub use crate::three::Transform3D as Transform;
#[doc(inline)]
pub use crate::three::flat_distance;
#[doc(inline)]
pub use crate::three::{Effect, Post, ScreenEffect};
#[doc(inline)]
pub use crate::three::{
    GltfAnimation, GltfNode, GltfOptions, GltfRoot, GltfScene, GltfSceneNode, NodeBody, NodeCollider, NodeProperties,
    SpawnPoint, gltf_properties_schema,
};
#[doc(inline)]
pub use crate::three::{HeldItem, VIEW_MODEL_LAYER, ViewModel};

#[doc(inline)]
pub use crate::audio::spatial::{
    AudioListener3D as AudioListener, AudioSettings3D as AudioSettings, AudioSource3D as AudioSource,
};
#[cfg(feature = "physics3d")]
pub use crate::collision::{JointDrive, JointMotion};
#[cfg(feature = "navmesh")]
#[doc(inline)]
pub use crate::nav3d::{
    NavAgent3D as NavAgent, NavAgentState, NavAgentStatus, NavConvexPolygon, NavCrossing, NavLink, NavLinkKind,
    NavMesh3D as NavMesh, NavObstacle3D as NavObstacle, NavObstacleShape,
};
#[cfg(feature = "physics3d")]
pub(crate) use crate::physics3d_impl::Surfaces;
#[cfg(feature = "physics3d")]
#[doc(inline)]
pub use crate::physics3d_impl::{
    Car, CarInput, CarState, Character3D as Character, Collider3D as Collider, ColliderFocus, CollisionMesh,
    CollisionMeshData, CollisionMeshOptions, ContactModifier3D as ContactModifier, ContactPair3D as ContactPair,
    DrivenWheels, FrictionCurve, Ground3D as Ground, Hit3D as Hit, HitZone, HitZones, Joint3D as Joint,
    JointAxis3D as JointAxis, Penetration3D as Penetration, Physics3D as Physics, Physics3DState as PhysicsState,
    PointHit3D as PointHit, QueryFilter3D as QueryFilter, Ragdoll3D as Ragdoll, RagdollBone, RigidBody3D as RigidBody,
    Shape3D as Shape, SquareColliderFocus, TerrainCollider, Vehicle3D as Vehicle, Velocity3D as Velocity,
    Wheel3D as Wheel, WheelModel, ZoneShape,
};
#[doc(inline)]
pub use crate::ui::panel3d::UiPanel3D as UiPanel;
