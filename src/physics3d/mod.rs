//! 3D physics with rapier (feature `physics3d`): rigid bodies, colliders
//! (heightfield terrain and triangle meshes too), a character controller
//! and raycast-wheel vehicles as components, stepped inside the simulation
//! clock.
//!
//! See [3D physics](https://ponko.dev/guide/physics3d.html) in the guide.
//!
//! [`d3::Transform`](crate::d3::Transform) stays the source of truth: set it and the body teleports
//! (a kinematic one moves there);
//! moving bodies write their new pose back after every step, and between
//! steps (in windowed games) a pose blended between the last two steps, so
//! motion looks smooth at any frame rate.

#![deny(missing_docs)]

use std::sync::Mutex;

use rapier3d::prelude as rp;
use serde::{Deserialize, Serialize};

use crate::collision::{
    BodyKind, CollisionGroups, CollisionLayer, CollisionLayers, CollisionStarted, CollisionStopped, Kin, Pair, Side,
    Surface, capsule_half_line,
};
use crate::d3::Transform as Transform3D;
use crate::hierarchy::Disabled;
use crate::physics_links::LinkTable;
use crate::{ctx::Ctx, events::Events};
use glam::{Quat, Vec3};
use ponko_ecs::{Component, Entity, Without, World};

mod car;
mod character;
#[cfg(feature = "bench-internals")]
pub(crate) use character::PARALLEL_FROM as CHARACTERS_PARALLEL_FROM;
mod contacts;
pub use contacts::{ContactModifier3D, ContactPair3D};
mod dominance;
mod files;
#[cfg(feature = "navmesh")]
pub(crate) mod nav;
pub use files::CollisionMeshOptions;
pub(crate) use files::collect as collider_files;
mod joints;
pub(crate) mod level;
pub(crate) mod of_models;
pub use joints::{Joint3D, JointAxis3D};
mod query;
mod ragdoll;
mod state;
pub use state::Physics3DState;
mod streaming;
mod surfaces;
pub(crate) use surfaces::Surfaces;
mod vehicle;
mod walls;
mod zones;
pub(crate) use ragdoll::parts_leaving as ragdoll_leaving;
pub use ragdoll::{Ragdoll3D, RagdollBone};
pub(crate) use ragdoll::{blend_back, pose_ragdolls};
pub use streaming::{ColliderFocus, CollisionMeshData, SquareColliderFocus, TerrainCollider};
pub(crate) use zones::Outline;
pub use zones::{HitZone, HitZones, ZoneShape};

pub(crate) use car::find_wheels;
pub use car::{Car, CarInput, CarState, DrivenWheels, WheelModel};
pub use character::{Character3D, Ground3D};
pub use query::{Hit3D, Penetration3D, PointHit3D, QueryFilter3D};
pub use vehicle::{FrictionCurve, Vehicle3D, Wheel3D};

/// The simulation rate [`Game::physics3d`](crate::game::Game::physics3d) sets,
/// unless the game picked its own with
/// [`Game::fixed_hz`](crate::game::Game::fixed_hz): 50 steps per second.
pub(crate) const PHYSICS3D_HZ: u32 = 50;

/// Makes an entity a 3D physics body. It also needs a [`Collider3D`].
///
/// It requires a [`d3::Transform`](crate::d3::Transform) and a [`Velocity3D`]:
/// an entity that lacks them gets them (at the origin, at rest) when the body
/// arrives, so a spawn names only what differs.
///
/// ```
/// use ponko::prelude::*;
/// let crate_body = ponko::d3::RigidBody::dynamic();
/// let ground = ponko::d3::RigidBody::fixed();
/// assert_eq!(crate_body.gravity_scale, 1.0);
/// assert_eq!(ground.kind, ponko::collision::BodyKind::Fixed);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[component(requires(Transform3D, Velocity3D))]
#[serde(default)]
pub struct RigidBody3D {
    /// Dynamic, fixed or kinematic.
    pub kind: BodyKind,
    /// Higher groups push lower groups without contact reaction; equal groups react normally.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d3::RigidBody::dynamic().dominance(1).dominance, 1);
    /// ```
    pub dominance: i8,
    /// 1 normal, 0 floats, negative falls up.
    #[field(range = -1.0..=4.0)]
    pub gravity_scale: f32,
    /// Slows movement down over time (air drag); 0 none.
    #[field(range = 0.0..=10.0, unit = "1/s")]
    pub linear_damping: f32,
    /// Slows spinning down over time; 0 none.
    #[field(range = 0.0..=10.0, unit = "1/s")]
    pub angular_damping: f32,
    /// Never rotates.
    pub lock_rotation: bool,
    /// Continuous collision detection: fast bodies (bullets) don't pass
    /// through thin walls. Costs a little more.
    pub ccd: bool,
    /// Its mass in kg, instead of its collider's density × volume (its
    /// inertia scales along). `None` (the default): from the density.
    #[field(range = 0.0.., unit = "kg")]
    pub mass: Option<f32>,
    /// Its center of mass in its own frame (relative to its
    /// [`d3::Transform`](crate::d3::Transform) position), instead of its collider's center. A car
    /// wants it low, so it doesn't tip over in turns. `None` (the
    /// default): the collider's.
    #[field(unit = "m", handle = "point")]
    pub center_of_mass: Option<Vec3>,
}

impl Default for RigidBody3D {
    fn default() -> Self {
        Self::dynamic()
    }
}

impl RigidBody3D {
    /// Sets contact dominance (default zero). Does not change joint reactions.
    /// ```
    /// use ponko::prelude::*;
    /// let body = ponko::d3::RigidBody::dynamic().dominance(10);
    /// assert_eq!(body.dominance, 10);
    /// ```
    #[must_use]
    pub const fn dominance(self, dominance: i8) -> Self {
        Self { dominance, ..self }
    }

    /// A body moved by gravity and collisions.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let crate_body = ponko::d3::RigidBody::dynamic();
    /// assert_eq!(crate_body.kind, BodyKind::Dynamic);
    /// assert_eq!(crate_body.gravity_scale, 1.0);
    /// ```
    #[must_use]
    pub const fn dynamic() -> Self {
        Self {
            kind: BodyKind::Dynamic,
            dominance: 0,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            lock_rotation: false,
            ccd: false,
            mass: None,
            center_of_mass: None,
        }
    }
    /// A body that never moves (ground, walls, terrain).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let ground = ponko::d3::RigidBody::fixed();
    /// assert_eq!(ground.kind, BodyKind::Fixed);
    /// ```
    #[must_use]
    pub const fn fixed() -> Self {
        Self {
            kind: BodyKind::Fixed,
            ..Self::dynamic()
        }
    }
    /// A body only you move (platforms, lifts, doors), through its
    /// [`d3::Transform`](crate::d3::Transform) or its [`Velocity3D`]. It
    /// carries what stands on it: see [`BodyKind::Kinematic`].
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let door = ponko::d3::RigidBody::kinematic();
    /// assert_eq!(door.kind, BodyKind::Kinematic);
    /// ```
    #[must_use]
    pub const fn kinematic() -> Self {
        Self {
            kind: BodyKind::Kinematic,
            ..Self::dynamic()
        }
    }
    /// Weighing `kg`, whatever its collider's density.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let chassis = ponko::d3::RigidBody::dynamic().mass(1200.0).center_of_mass(vec3(0.0, -0.4, 0.0));
    /// assert_eq!(chassis.mass, Some(1200.0));
    /// ```
    #[must_use]
    pub const fn mass(self, kg: f32) -> Self {
        Self { mass: Some(kg), ..self }
    }
    /// With its center of mass at `center`, in its own frame.
    #[must_use]
    pub const fn center_of_mass(self, center: Vec3) -> Self {
        Self {
            center_of_mass: Some(center),
            ..self
        }
    }
}

/// A convex hull, triangle mesh or heightfield, built once with
/// [`Physics3D::convex_hull`], [`Physics3D::trimesh`],
/// [`Physics3D::heightfield`] or [`Physics3D::add_mesh`] and shared by any
/// number of [`Collider3D::mesh`] colliders and [`TerrainCollider`]s. A
/// [`Handle`](crate::handle::Handle): copying it doesn't copy the data; check it
/// with [`Physics3D::is_live`] (or `ctx.is_live`) and release it with
/// [`Physics3D::free`] (or `ctx.free`). Handles are only meaningful in the
/// run that made them, so serde never reads or writes one: in a
/// [`Shape3D`] or [`TerrainCollider`] it is saved as `null` and loaded as
/// [`CollisionMesh::NONE`](crate::handle::Handle::NONE). Scenes name the mesh file
/// instead (see [`Shape3D::Mesh`]).
///
/// ```compile_fail,E0277
/// // No handle from a number, through serde either.
/// let mesh: ponko::d3::CollisionMesh = serde_json::from_str(r#"{"id": 0}"#).unwrap();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CollisionMesh {
    pub(crate) id: u32,
}

/// Serde for a [`CollisionMesh`] field: written as `null`, read back as
/// [`CollisionMesh::NONE`](crate::handle::Handle::NONE), so no saved number
/// becomes a handle.
pub(crate) mod unsaved_mesh {
    use super::CollisionMesh;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(_: &CollisionMesh, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_unit()
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<CollisionMesh, D::Error> {
        <()>::deserialize(d).map(|()| <CollisionMesh as crate::handle::Handle>::NONE)
    }
}

/// A collider's shape, in world units (meters), centered on the entity
/// (plus [`Collider3D::offset`]), turned and scaled with it.
#[derive(ponko_macros::Describe, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Shape3D {
    /// A ball.
    Sphere {
        /// From the middle to the outside.
        #[field(range = 0.0..=10.0, unit = "m", handle = "radius")]
        radius: f32,
    },
    /// A box `size` wide, high and deep.
    Cuboid {
        /// Full size along X, Y and Z.
        #[field(range = 0.0..=20.0, unit = "m", handle = "box")]
        size: Vec3,
    },
    /// An upright capsule, `height` tall from end to end. One less than
    /// twice the radius tall is a ball of that radius.
    Capsule {
        /// The whole height, from end to end.
        #[field(range = 0.0..=10.0, unit = "m")]
        height: f32,
        /// Radius of the round ends.
        #[field(range = 0.0..=10.0, unit = "m", handle = "radius")]
        radius: f32,
    },
    /// An upright cylinder, `height` tall, flat at both ends: a barrel, a
    /// pillar, a coin. It stands on its ends and rolls on its side.
    Cylinder {
        /// From one flat end to the other.
        #[field(range = 0.0..=10.0, unit = "m")]
        height: f32,
        /// From the middle to the round side.
        #[field(range = 0.0..=10.0, unit = "m", handle = "radius")]
        radius: f32,
    },
    /// The shape of a mesh.
    ///
    /// A convex hull, triangle mesh or heightfield made by [`Physics3D`].
    /// Serde writes it as `{"Mesh": null}` and reads that back as
    /// [`CollisionMesh::NONE`](crate::handle::Handle::NONE): a handle only means
    /// something in the run that made it. In a scene, name the mesh file
    /// instead (`{"Mesh": {"file": "rock.glb"}}`); reflection leaves out
    /// colliders of meshes made in code.
    Mesh(#[serde(with = "unsaved_mesh")] CollisionMesh),
    /// The shape of a mesh, scaled.
    ///
    /// A convex hull, triangle mesh or heightfield made by [`Physics3D`],
    /// scaled by `scale` where it is used, so one mesh serves colliders of
    /// every size: see [`Collider3D::scaled_mesh`]. A negative component
    /// mirrors it (a heightfield along X and Z; its Y takes the size only).
    /// Serde writes the mesh as [`Shape3D::Mesh`] does. World saves and
    /// scenes keep such a collider of a mesh file (one loaded with
    /// [`Ctx::load_collision_mesh`](crate::ctx::Ctx::load_collision_mesh) or
    /// by a scene) by that file and its scale: `{"ScaledMesh": {"mesh":
    /// {"file": "rock.glb"}, "scale": [2, 2, 2]}}`; one of a mesh made in
    /// code is left out, as a [`Shape3D::Mesh`] is.
    ScaledMesh {
        /// The mesh, as it was made.
        #[serde(with = "unsaved_mesh")]
        mesh: CollisionMesh,
        /// Its scale along X, Y and Z, in the collider's frame.
        scale: Vec3,
    },
}

impl Shape3D {
    fn primitive_shape(self) -> Option<rp::SharedShape> {
        let tiny = f32::EPSILON;
        Some(match self {
            Self::Sphere { radius } => rp::SharedShape::ball(radius.max(tiny)),
            Self::Cuboid { size } => {
                let half = (size * 0.5).max(Vec3::splat(tiny));
                rp::SharedShape::cuboid(half.x, half.y, half.z)
            }
            Self::Capsule { height, radius } => {
                rp::SharedShape::capsule_y(capsule_half_line(height, radius), radius.max(tiny))
            }
            Self::Cylinder { height, radius } => rp::SharedShape::cylinder((height * 0.5).max(tiny), radius.max(tiny)),
            Self::Mesh(_) | Self::ScaledMesh { .. } => return None,
        })
    }

    /// The collision mesh of a mesh shape.
    pub(crate) fn collision_mesh(&self) -> Option<CollisionMesh> {
        match *self {
            Shape3D::Mesh(mesh) | Shape3D::ScaledMesh { mesh, .. } => Some(mesh),
            _ => None,
        }
    }
}

/// The solid shape of a 3D body, its surface (friction, bounciness) and what
/// it touches.
///
/// It requires a [`RigidBody3D`]: an entity that gets a collider without one
/// gets [`RigidBody3D::fixed`] (ground, walls, a sensor that stays put), and
/// with it a [`d3::Transform`](crate::d3::Transform) and a [`Velocity3D`].
/// Give a body in the same spawn, or insert one, to make it move.
///
/// It is as large as its entity: the sizes here times the `scale` of the
/// [`d3::Transform`](crate::d3::Transform), so a model and its collider stay
/// as large as each other. [`at_scale`](Self::at_scale) has the rule.
///
/// ```
/// use ponko::prelude::*;
/// let ball = ponko::d3::Collider::sphere(0.5).restitution(0.8);
/// let trigger = ponko::d3::Collider::cuboid(vec3(4.0, 2.0, 4.0)).sensor();
/// assert!(trigger.sensor);
/// assert_eq!(ball.friction, 0.5);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[component(requires(RigidBody3D = RigidBody3D::fixed()))]
#[serde(default)]
pub struct Collider3D {
    /// Sphere, box, capsule, cylinder or a mesh.
    pub shape: Shape3D,
    /// Mass per cubic meter (mass = density × volume). Default 1000, water.
    #[field(range = 0.0..=10_000.0, unit = "kg/m³")]
    pub density: f32,
    /// 0 ice, 1 rubber. Default 0.5.
    #[field(range = 0.0..=1.0)]
    pub friction: f32,
    /// Bounciness: 0 none, 1 keeps all its speed. Default 0.
    #[field(range = 0.0..=1.0)]
    pub restitution: f32,
    /// Detects overlaps (sends [`CollisionStarted`]) but doesn't push.
    pub sensor: bool,
    /// Where the shape sits relative to the entity's position, in its frame.
    #[field(unit = "m", handle = "point")]
    pub offset: Vec3,
    /// What it is: the layer it is on. Which layers touch, the game says once
    /// with [`Game::collision_layers`](crate::game::Game::collision_layers).
    /// `"default"` if nothing says otherwise.
    pub layer: CollisionLayer,
}

impl Default for Collider3D {
    /// A solid box as large as the built-in `shape:cube`. Fields a file
    /// leaves out are as here.
    fn default() -> Self {
        Self::cuboid(Vec3::ONE)
    }
}

impl Collider3D {
    fn of(shape: Shape3D) -> Self {
        Self {
            shape,
            density: 1000.0,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            offset: Vec3::ZERO,
            layer: CollisionLayer::default(),
        }
    }
    /// A ball.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let ball = ponko::d3::Collider::sphere(0.5);
    /// assert_eq!(ball.shape, ponko::d3::Shape::Sphere { radius: 0.5 });
    /// ```
    #[must_use]
    pub fn sphere(radius: f32) -> Self {
        Self::of(Shape3D::Sphere { radius })
    }
    /// A box `size` wide, high and deep.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let wall = ponko::d3::Collider::cuboid(vec3(10.0, 3.0, 0.5));
    /// assert_eq!(wall.shape, ponko::d3::Shape::Cuboid { size: vec3(10.0, 3.0, 0.5) });
    /// ```
    #[must_use]
    pub fn cuboid(size: Vec3) -> Self {
        Self::of(Shape3D::Cuboid { size })
    }
    /// An upright capsule, `height` tall from end to end, round ends
    /// included. One less than twice the radius tall is a ball of that radius.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let hero = ponko::d3::Collider::capsule(1.8, 0.3);
    /// assert_eq!(hero.shape, ponko::d3::Shape::Capsule { height: 1.8, radius: 0.3 });
    /// ```
    #[must_use]
    pub fn capsule(height: f32, radius: f32) -> Self {
        Self::of(Shape3D::Capsule { height, radius })
    }
    /// An upright cylinder, `height` tall, flat at both ends. Turn its entity
    /// to lay it on its side, as a wheel.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let barrel = ponko::d3::Collider::cylinder(1.2, 0.4);
    /// assert_eq!(barrel.shape, ponko::d3::Shape::Cylinder { height: 1.2, radius: 0.4 });
    /// ```
    #[must_use]
    pub fn cylinder(height: f32, radius: f32) -> Self {
        Self::of(Shape3D::Cylinder { height, radius })
    }
    /// A convex hull, triangle mesh or heightfield made by [`Physics3D`].
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).physics3d(Vec3::ZERO).run_headless_with(1, |ctx| {
    ///     let ground = ctx.physics3d.heightfield(&[0.0; 3 * 3], 10.0);
    ///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::RigidBody::fixed(), ponko::d3::Collider::mesh(ground)));
    /// });
    /// ```
    #[must_use]
    pub fn mesh(mesh: CollisionMesh) -> Self {
        Self::of(Shape3D::Mesh(mesh))
    }
    /// A convex hull, triangle mesh or heightfield made by [`Physics3D`],
    /// scaled by `scale`, on top of the scale of the entity: for a mesh that
    /// was made at another size than the model it belongs to (a negative component mirrors it; a heightfield's
    /// Y takes the size only, so its ground still faces up). Colliders of one mesh at any number of sizes share the mesh;
    /// each collider gets its scaled copy when it enters the physics world,
    /// and colliders at the same scale share that copy too. A mesh loaded
    /// from a file is saved by its file and this scale. In a compound the
    /// boxes, spheres, capsules and cylinders follow the same rule as single ones
    /// ([`at_scale`](Self::at_scale)); a turned box that is stretched becomes
    /// a hull.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).physics3d(Vec3::ZERO).run_headless_with(1, |ctx| {
    ///     let corners = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0)];
    ///     let rock = ctx.physics3d.convex_hull(&corners).expect("a hull");
    ///     for (x, size) in [(0.0, 1.0), (5.0, 3.0)] {
    ///         let collider = ponko::d3::Collider::scaled_mesh(rock, Vec3::splat(size));
    ///         ctx.world.spawn((ponko::d3::Transform::at(vec3(x, 0.0, 0.0)), ponko::d3::RigidBody::fixed(), collider));
    ///     }
    ///     assert_eq!(ctx.live_counts().collision_meshes, 1);
    /// });
    /// ```
    #[must_use]
    pub fn scaled_mesh(mesh: CollisionMesh, scale: Vec3) -> Self {
        Self::of(Shape3D::ScaledMesh { mesh, scale })
    }
    /// This collider as large as it is on an entity with this `scale`, which
    /// is what the physics uses. A side of a box or a mesh takes the scale
    /// along it, and so does the offset. What can't be stretched takes the
    /// larger one: the radius of a sphere. A capsule and a cylinder are as tall
    /// as the scale along Y and as wide as the larger one along X and Z says. A negative
    /// scale mirrors.
    ///
    /// For a query with an entity's own shape
    /// ([`penetrations`](Physics3D::penetrations)).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d3::{Collider, Shape};
    /// let plank = Collider::cuboid(Vec3::ONE).at_scale(vec3(6.0, 0.5, 2.0));
    /// assert_eq!(plank.shape, Shape::Cuboid { size: vec3(6.0, 0.5, 2.0) });
    /// let ball = Collider::sphere(0.5).at_scale(vec3(1.0, 1.0, 2.0));
    /// assert_eq!(ball.shape, Shape::Sphere { radius: 1.0 });
    /// ```
    #[must_use]
    pub fn at_scale(self, scale: Vec3) -> Self {
        if scale == Vec3::ONE || !scale.is_finite() {
            return self;
        }
        let by = scale.abs();
        let shape = match self.shape {
            Shape3D::Sphere { radius } => Shape3D::Sphere {
                radius: radius * by.max_element(),
            },
            Shape3D::Cuboid { size } => Shape3D::Cuboid { size: size * by },
            Shape3D::Capsule { height, radius } => Shape3D::Capsule {
                height: height * by.y,
                radius: radius * by.x.max(by.z),
            },
            Shape3D::Cylinder { height, radius } => Shape3D::Cylinder {
                height: height * by.y,
                radius: radius * by.x.max(by.z),
            },
            Shape3D::Mesh(mesh) => Shape3D::ScaledMesh { mesh, scale },
            Shape3D::ScaledMesh { mesh, scale: own } => Shape3D::ScaledMesh {
                mesh,
                scale: own * scale,
            },
        };
        Self {
            shape,
            offset: self.offset * scale,
            ..self
        }
    }
    /// With this density.
    #[must_use]
    pub fn density(self, density: f32) -> Self {
        Self { density, ..self }
    }
    /// With this friction.
    #[must_use]
    pub fn friction(self, friction: f32) -> Self {
        Self { friction, ..self }
    }
    /// With this bounciness.
    #[must_use]
    pub fn restitution(self, restitution: f32) -> Self {
        Self { restitution, ..self }
    }
    /// As a sensor: reports overlaps, doesn't collide.
    #[must_use]
    pub fn sensor(self) -> Self {
        Self { sensor: true, ..self }
    }
    /// Shifted from the entity's position.
    #[must_use]
    pub fn offset(self, offset: Vec3) -> Self {
        Self { offset, ..self }
    }
    /// On the layer with this name: it touches the colliders on the layers
    /// [`Game::collision_layers`](crate::game::Game::collision_layers) lets
    /// it, and queries look for it by the name.
    ///
    /// ```
    /// use ponko::d3::Collider;
    /// let shot = Collider::sphere(0.05).layer("bullet");
    /// assert_eq!(shot.layer.name(), Some("bullet"));
    /// ```
    ///
    /// Where one collider needs a rule of its own, it takes
    /// [`CollisionGroups`](crate::collision::CollisionGroups) as well.
    #[must_use]
    pub fn layer(self, layer: impl Into<CollisionLayer>) -> Self {
        Self {
            layer: layer.into(),
            ..self
        }
    }
}

/// A 3D body's speed: meters per second, and radians per second around
/// each axis. Read it after a step; write it to set the speed.
///
/// ```
/// use ponko::prelude::*;
/// let thrown = ponko::d3::Velocity::linear(vec3(0.0, 4.0, -10.0));
/// assert_eq!(thrown.angular, Vec3::ZERO);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
#[repr(C)] // C sees it as PonkoVelocity3D.
pub struct Velocity3D {
    /// Meters per second.
    #[field(unit = "m/s")]
    pub linear: Vec3,
    /// Radians per second around X, Y and Z.
    #[field(unit = "rad/s")]
    pub angular: Vec3,
}

impl Velocity3D {
    /// Moving at `linear`, not spinning.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let jump = ponko::d3::Velocity::linear(vec3(0.0, 6.0, 0.0));
    /// assert_eq!(jump.angular, Vec3::ZERO);
    /// ```
    #[must_use]
    pub const fn linear(linear: Vec3) -> Self {
        Self {
            linear,
            angular: Vec3::ZERO,
        }
    }
}

/// A position and rotation, for blending between steps.
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    position: Vec3,
    rotation: Quat,
}

impl Pose {
    fn of(t: &Transform3D) -> Self {
        Self {
            position: t.position,
            rotation: t.rotation,
        }
    }
}

/// What the world last knew of one entity, to notice your changes.
#[derive(Clone, Copy)]
struct Link {
    entity: Entity,
    body: rp::RigidBodyHandle,
    /// Its (one) collider.
    collider: rp::ColliderHandle,
    /// Whether the collider is in the physics world (only static ones are
    /// ever left out, by collider streaming).
    active: bool,
    /// Where a static collider lies on the ground, for collider streaming.
    rect: streaming::Rect,
    kind: LinkKind,
    velocity: Velocity3D,
    /// The speed impulses gave the body since the last step: added to a
    /// [`Velocity3D`] written in the same tick, so both count.
    pushed: Velocity3D,
    /// The pose after the step before the last one, and after the last one:
    /// a transform that is anywhere else at a step is your change.
    prev: Pose,
    curr: Pose,
    /// Where its animation takes a character in the next steps.
    ahead: character::Ahead,
    /// Its entity is disabled: the body keeps its place and speed, out of
    /// the simulation. Only of what moves (see `switch_off`).
    off: bool,
    seen: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum LinkKind {
    /// Both as large as the scale of the transform makes them.
    Body(RigidBody3D, Collider3D),
    Character(character::Capsule),
    /// A terrain collider, and the scale of its transform.
    Terrain(TerrainCollider, Vec3),
}

impl LinkKind {
    /// The body of an entity with this `scale`.
    fn body(rigid: RigidBody3D, shape: Collider3D, scale: Vec3) -> Self {
        let center_of_mass = rigid
            .center_of_mass
            .map(|c| if scale.is_finite() { c * scale } else { c });
        LinkKind::Body(
            RigidBody3D {
                center_of_mass,
                ..rigid
            },
            shape.at_scale(scale),
        )
    }

    /// With the friction and bounciness its `surface` says, if it does.
    fn made_of(mut self, surface: Option<&Surface>) -> Self {
        let (friction, restitution) = match &mut self {
            LinkKind::Body(_, c) => (&mut c.friction, &mut c.restitution),
            LinkKind::Terrain(t, _) => (&mut t.friction, &mut t.restitution),
            LinkKind::Character(_) => return self,
        };
        if let Some(surface) = surface {
            *friction = surface.friction.unwrap_or(*friction);
            *restitution = surface.restitution.unwrap_or(*restitution);
        }
        self
    }

    fn moves(self) -> bool {
        match self {
            LinkKind::Body(rigid, _) => rigid.kind != BodyKind::Fixed,
            LinkKind::Character(_) => true,
            LinkKind::Terrain(..) => false,
        }
    }
}

struct MeshSlot {
    shape: Option<rp::SharedShape>,
    /// From the entity's position to the shape's center (a heightfield is
    /// placed by its corner, rapier's by its center).
    offset: Vec3,
    surfaces: Surfaces,
}

/// Collects collision events during a step, into a buffer that's reused.
#[derive(Default)]
struct Collector(Mutex<Vec<rp::CollisionEvent>>);

impl rp::EventHandler for Collector {
    fn handle_collision_event(
        &self,
        _: &rp::RigidBodySet,
        _: &rp::ColliderSet,
        event: rp::CollisionEvent,
        _: Option<&rp::ContactPair>,
    ) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }
    fn handle_contact_force_event(
        &self,
        _: f32,
        _: &rp::RigidBodySet,
        _: &rp::ColliderSet,
        _: &rp::ContactPair,
        _: f32,
    ) {
    }
    fn handle_soft_body_tear_event(&self, _: &rp::SoftBodySet, _: &rp::SoftBodyTearEvent) {}
}

/// The 3D physics world: `ctx.physics3d`. Add it to a game with
/// [`Game::physics3d`](crate::game::Game::physics3d); then entities with
/// [`RigidBody3D`], [`Collider3D`] and [`d3::Transform`](crate::d3::Transform) are simulated, and
/// entities with [`Character3D`] and [`d3::Transform`](crate::d3::Transform) walk.
///
/// # Query rules
///
/// The 3D and 2D queries follow the same rules (every 3D query has a 2D
/// form with the same name and arguments; a sphere is a circle there):
///
/// - **Direction.** Any non-zero direction works: it is normalized, so
///   distances are in world units along it. A zero or non-finite direction
///   finds nothing.
/// - **Range.** `max_distance` may be `f32::INFINITY`; a negative or NaN
///   one, or a non-finite origin or rotation, finds nothing.
/// - **Starting inside.** A ray that starts inside a collider hits it at
///   distance 0, at the origin, with a zero normal. A shape cast that starts
///   touching or overlapping a collider hits it at distance 0, with the
///   contact point and the normal that pushes the shape out.
/// - **Order.** Lists of hits come nearest first; equal distances are
///   ordered by entity id ([`Entity::to_bits`], lowest first).
///   [`penetrations`](Self::penetrations) come deepest first, equal depths
///   by entity id. Overlap lists come in no particular order. A single-hit
///   query with two hits at exactly the same distance returns either one.
/// - **Sizes.** A radius or size below `f32::EPSILON` (or NaN) counts as
///   that tiny shape.
/// - **Filter.** Every query takes a [`QueryFilter3D`]: solid colliders on
///   every layer by default, no sensors. `.exclude(e)` looks through one
///   entity, `.layers(["wall"])` sees only what is on these layers,
///   `.with_sensors()` sees sensors too.
/// - **Timing.** Queries see the world as the last physics step left it: a
///   body spawned or moved this tick is seen after the next step.
pub struct Physics3D {
    world: rp::PhysicsWorld,
    /// The colliders models have by their settings.
    pub(crate) models: of_models::ModelColliders,
    kin: Kin,
    joints: Vec<joints::Link>,
    /// Where each joint's entity is in `joints`, by entity index: made anew
    /// by the steps that need it, kept for its memory.
    joint_slots: crate::physics_links::IndexMap,
    /// By entity, packed: its memory follows the live bodies, not the
    /// highest entity index ever used.
    links: LinkTable<Link>,
    /// Entity indices to remove, sorted (reused).
    gone: Vec<u32>,
    /// The kinematic bodies whose transform the game set, and where they are
    /// after this step (reused; empty between steps).
    moves: Vec<(Entity, Pose)>,
    /// The colliders this step took out and whose they were: rapier reports
    /// the collisions they end during the step, by collider. Empty between
    /// steps.
    dropped: Vec<(rp::ColliderHandle, Entity)>,
    /// The forces and torques that hold for the next step only (water's
    /// lift), as rapier keeps the ones it's given.
    held: Vec<(Entity, Vec3, Vec3)>,
    /// The world's change tick when the last step looked at the bodies'
    /// components: the next step visits only what changed since (see
    /// `sync_into`). `None`: visit every entity (the first step, after a
    /// world load or a restored state).
    changes_seen: Option<ponko_ecs::Tick>,
    /// The bodies wheels held in the last step, sorted, and in the one before
    /// (kept to reuse its memory).
    on_wheels: Vec<rp::RigidBodyHandle>,
    were_on_wheels: Vec<rp::RigidBodyHandle>,
    /// Entities a step looks at again (reused).
    touched: Vec<Entity>,
    /// The slots in `links` of bodies and characters that move, in entity
    /// index order, so
    /// stepping and drawing visit them without looking at every entity.
    /// Rebuilt when a link comes or goes (`moving_dirty`).
    moving: Vec<u32>,
    moving_dirty: bool,
    /// The slots in `links` of fixed bodies and terrain, rebuilt with `moving`.
    statics: Vec<u32>,
    /// Collider streaming: at most this many static colliders come in per step.
    streaming: Option<usize>,
    /// Whether streaming may have left colliders out.
    streamed_out: bool,
    stream_scratch: streaming::Scratch,
    /// Whether some dynamic body has a non-zero dominance group, rebuilt
    /// with `moving`. Without one, no contact can need a dominance
    /// velocity transfer, so the pass over every contact pair is skipped.
    dominance: bool,
    /// The game's table as of the last step.
    layers: CollisionLayers,
    gravity: Vec3,
    /// Goes up whenever a fixed collider comes, goes or changes.
    fixed_changes: u64,
    /// Goes up when streaming brings a collider in or takes it out.
    streamed: u64,
    step: u64,
    /// From `pause`: the built-in step does nothing while set.
    paused: bool,
    /// Paused since the last step: bodies are drawn where it left them until
    /// the next, also in the frames between `resume` and that step.
    rested: bool,
    /// The world's load count when `links` were made (see `forget_bodies`).
    world_loads: u64,
    collector: Collector,
    /// Events taken from the collector, kept to reuse its memory.
    events: Vec<rp::CollisionEvent>,
    meshes: Vec<MeshSlot>,
    /// The scaled copies of meshes [`Shape3D::ScaledMesh`] colliders use,
    /// by mesh id and scale, while a collider holds them.
    scaled_meshes: std::collections::HashMap<(u32, [u32; 3]), std::sync::Weak<dyn rapier3d::parry::shape::Shape>>,
    /// The id each mesh slot was last given out as, and the freed ones.
    mesh_ids: ponko_base::slots::SlotIds,
    /// Reused by the character controller.
    character: character::Scratch,
    /// Reused when posing ragdolls.
    pub(crate) ragdolls: Vec<Entity>,
    /// Contact modifiers by entity index, this step's list of them, and the
    /// list from the step before (kept to reuse its memory).
    contact_table: Vec<Option<(Entity, ContactModifier3D)>>,
    contact_hooked: Vec<(Entity, ContactModifier3D)>,
    contact_spare: Vec<(Entity, ContactModifier3D)>,
    contact_hook: Option<contacts::ContactHook>,
    /// Makes loaded terrain tiles' heightfields (see `set_terrain_rebuild`).
    terrain_rebuild: Option<streaming::TerrainRebuild>,
    garage: car::Garage,
    /// The characters shots hit by their zones.
    pub(crate) zones: zones::Zones,
}

impl Default for Physics3D {
    fn default() -> Self {
        Self::new(Vec3::ZERO)
    }
}

fn groups_to_rp(groups: CollisionGroups) -> rp::InteractionGroups {
    rp::InteractionGroups::new(
        rp::Group::from_bits_retain(groups.memberships),
        rp::Group::from_bits_retain(groups.filter),
        rp::InteractionTestMode::And,
    )
}

/// Calls `edge` with the lines that show one part of a compound: a hull's
/// and a box's edges, three circles of a sphere, two circles and four
/// half ones of a capsule, and the two ends of a cylinder. For [`Physics3D::mesh_edges_near`].
fn part_edges(shape: &rp::SharedShape, mut edge: impl FnMut(rp::Vector, rp::Vector)) {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    let mut arc = |center: Vec3, x: Vec3, y: Vec3, angle: f32| {
        let steps = (angle / TAU * 24.0).round() as u32;
        let at = |k: u32| {
            let (sin, cos) = (angle * k as f32 / steps as f32).sin_cos();
            to_rp(center + x * cos + y * sin)
        };
        (0..steps).for_each(|k| edge(at(k), at(k + 1)));
    };
    if let Some(ball) = shape.as_ball() {
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|v| v * ball.radius);
        arc(Vec3::ZERO, x, y, TAU);
        arc(Vec3::ZERO, y, z, TAU);
        arc(Vec3::ZERO, z, x, TAU);
    } else if let Some(capsule) = shape.as_capsule() {
        let r = capsule.radius;
        for (end, up) in [(capsule.segment.b, 1.0), (capsule.segment.a, -1.0)] {
            let end = from_rp(end);
            arc(end, Vec3::X * r, Vec3::Z * r, TAU);
            arc(end, Vec3::X * r, Vec3::Y * (r * up), PI);
            arc(end, Vec3::Z * r, Vec3::Y * (r * up), PI);
        }
        for k in 0..4 {
            let side = Quat::from_rotation_y(FRAC_PI_2 * k as f32) * Vec3::X * r;
            edge(capsule.segment.a + to_rp(side), capsule.segment.b + to_rp(side));
        }
    } else if let Some(cylinder) = shape.as_cylinder() {
        let (up, r) = (Vec3::Y * cylinder.half_height, cylinder.radius);
        arc(up, Vec3::X * r, Vec3::Z * r, TAU);
        arc(-up, Vec3::X * r, Vec3::Z * r, TAU);
        for side in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            edge(to_rp(side * r - up), to_rp(side * r + up));
        }
    } else if let Some(cuboid) = shape.as_cuboid() {
        let half = from_rp(cuboid.half_extents);
        let corner = |i: usize| to_rp(half * Vec3::from([0, 1, 2].map(|b| if i >> b & 1 == 1 { 1.0 } else { -1.0 })));
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    edge(corner(i), corner(i | bit));
                }
            }
        }
    } else if let Some(hull) = shape.as_convex_polyhedron() {
        for e in hull.edges() {
            let [a, b] = e.vertices.map(|v| hull.points()[v as usize]);
            edge(a, b);
        }
    }
}

pub(crate) fn to_rp(v: Vec3) -> rp::Vector {
    rp::Vector::new(v.x, v.y, v.z)
}
pub(crate) fn from_rp(v: rp::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
fn rot_to_rp(q: Quat) -> rp::Rotation {
    let q = q.normalize();
    if q.is_finite() {
        rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w)
    } else {
        rp::Rotation::IDENTITY
    }
}
fn rot_from_rp(q: rp::Rotation) -> Quat {
    Quat::from_xyzw(q.x, q.y, q.z, q.w)
}
pub(crate) fn pose_to_rp(position: Vec3, rotation: Quat) -> rp::Pose {
    rp::Pose::from_parts(to_rp(position), rot_to_rp(rotation))
}

impl Physics3D {
    /// The simulation rate [`Game::physics3d`](crate::game::Game::physics3d)
    /// sets, unless the game picked its own with
    /// [`Game::fixed_hz`](crate::game::Game::fixed_hz): 50 steps per second.
    ///
    /// ```
    /// assert_eq!(ponko::d3::Physics::HZ, 50);
    /// ```
    pub const HZ: u32 = PHYSICS3D_HZ;

    /// Physics pulling everything by `gravity` (meters/s²; `vec3(0.0, -9.81, 0.0)`
    /// is Earth's).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let physics = ponko::d3::Physics::new(vec3(0.0, -9.81, 0.0));
    /// assert_eq!(physics.gravity().y, -9.81);
    /// assert_eq!(physics.body_count(), 0);
    /// ```
    #[must_use]
    pub fn new(gravity: Vec3) -> Self {
        Self {
            garage: car::Garage::default(),
            zones: zones::Zones::default(),
            world: rp::PhysicsWorld::new(),
            models: Default::default(),
            kin: Kin::default(),
            joints: Vec::new(),
            joint_slots: Default::default(),
            links: LinkTable::default(),
            gone: Vec::new(),
            moves: Vec::new(),
            dropped: Vec::new(),
            held: Vec::new(),
            changes_seen: None,
            touched: Vec::new(),
            on_wheels: Vec::new(),
            were_on_wheels: Vec::new(),
            moving: Vec::new(),
            moving_dirty: false,
            statics: Vec::new(),
            streaming: None,
            streamed_out: false,
            stream_scratch: streaming::Scratch::default(),
            dominance: false,
            layers: CollisionLayers::default(),
            gravity,
            fixed_changes: 0,
            streamed: 0,
            step: 0,
            paused: false,
            rested: false,
            world_loads: 0,
            collector: Collector::default(),
            events: Vec::new(),
            meshes: Vec::new(),
            scaled_meshes: std::collections::HashMap::new(),
            mesh_ids: ponko_base::slots::SlotIds::default(),
            character: character::Scratch::default(),
            ragdolls: Vec::new(),
            contact_table: Vec::new(),
            contact_hooked: Vec::new(),
            contact_spare: Vec::new(),
            contact_hook: None,
            terrain_rebuild: None,
        }
    }

    /// Calls `hook` for the contacts of every body whose
    /// [`ContactModifier3D`] has `hook` set, each step, before the solver
    /// uses them: it can drop contacts or points, change friction and
    /// bounciness, or make a surface carry things along. It runs inside the
    /// physics step, so it sees only the [`ContactPair3D`]: capture what
    /// else it needs. Replaces an earlier hook.
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d3::Physics::new(Vec3::ZERO);
    /// // Ice: anything touching a hooked body slides.
    /// physics.set_contact_hook(|pair| pair.set_friction(0.0));
    /// physics.clear_contact_hook();
    /// ```
    pub fn set_contact_hook(&mut self, hook: impl Fn(&mut ContactPair3D) + Send + Sync + 'static) {
        self.contact_hook = Some(Box::new(hook));
    }

    /// Removes the custom contact hook.
    pub fn clear_contact_hook(&mut self) {
        self.contact_hook = None;
    }

    /// The pull on every dynamic body and character.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let physics = ponko::d3::Physics::new(Vec3::ZERO);
    /// assert_eq!(physics.gravity(), Vec3::ZERO);
    /// ```
    pub fn gravity(&self) -> Vec3 {
        self.gravity
    }
    /// Changes the pull on every dynamic body and character.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d3::Physics::new(Vec3::ZERO);
    /// physics.set_gravity(vec3(0.0, -1.62, 0.0)); // the moon
    /// assert_eq!(physics.gravity().y, -1.62);
    /// ```
    pub fn set_gravity(&mut self, gravity: Vec3) {
        self.gravity = gravity;
    }

    /// Holds the 3D physics step until [`resume`](Self::resume), while every
    /// other simulation system keeps running: a pause screen whose own sim
    /// systems read the "resume" press. The same call as the 2D
    /// `ctx.physics.pause`, on the 3D world. Unlike [`Time::pause`](crate::time::Time::pause), the tick
    /// counter goes on.
    ///
    /// While paused, [`step_physics3d`] does nothing: bodies keep their
    /// [`d3::Transform`](crate::d3::Transform) and [`Velocity3D`],
    /// characters and vehicles don't move (a [`Character3D`]'s velocity is
    /// kept, so a jump goes on where it stopped), navigation agents stand
    /// (unless a system of yours moves them), joints and ragdolls hold,
    /// no [`CollisionStarted`] or [`CollisionStopped`] events are sent and no
    /// contact hook runs, and ray, shape and overlap queries see the bodies
    /// where the last step left them. Bodies spawned, changed or despawned
    /// meanwhile are picked up by the first step after the pause. In a
    /// window, [`interpolate_physics3d`] draws bodies at their last pose
    /// instead of blending. Headless runs honour it like windowed ones. The
    /// flag belongs to this service, not the world: saves don't keep it and
    /// loading one doesn't clear it.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// fn pause_menu(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::Escape) {
    ///         if ctx.physics3d.is_paused() {
    ///             ctx.physics3d.resume();
    ///         } else {
    ///             ctx.physics3d.pause();
    ///         }
    ///     }
    /// }
    ///
    /// let game = Game::new("Pause", 800, 600)
    ///     .physics3d(vec3(0.0, -9.81, 0.0))
    ///     .sim_system(pause_menu);
    /// # let _ = game;
    /// ```
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Lets the step run again after a [`pause`](Self::pause).
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// `true` while [`pause`](Self::pause) holds the step.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// How many steps there were.
    pub(crate) fn steps(&self) -> u64 {
        self.step
    }

    /// How many bodies are simulated (characters included).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Bodies(usize);
    /// fn count(ctx: &mut Ctx) {
    ///     let n = ctx.physics3d.body_count();
    ///     ctx.world.insert_resource(Bodies(n));
    /// }
    /// let world = Game::new("t", 1, 1).physics3d(Vec3::ZERO).sim_system(count).run_headless_with(3, |ctx| {
    ///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::RigidBody::dynamic(), ponko::d3::Collider::sphere(0.5)));
    /// });
    /// assert_eq!(world.resource::<Bodies>().0, 1);
    /// ```
    pub fn body_count(&self) -> usize {
        self.world.bodies.len()
    }

    /// Whether the entity has a dynamic body that is asleep. Returns false
    /// before a new body joins the physics world and after it is removed.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let physics = ponko::d3::Physics::default();
    /// assert!(!physics.is_body_sleeping(Entity::from_bits(0)));
    /// ```
    #[must_use]
    pub fn is_body_sleeping(&self, entity: Entity) -> bool {
        self.link(entity)
            .and_then(|link| self.world.bodies.get(link.body))
            .is_some_and(|body| body.is_dynamic() && body.is_sleeping())
    }

    fn entity_of(&self, collider: rp::ColliderHandle) -> Option<Entity> {
        self.world
            .colliders
            .get(collider)
            .map(|c| Entity::from_bits(c.user_data as u64))
    }

    /// Whose collider an event of this step means, also one that was taken
    /// out (`dropped` is sorted by then).
    fn entity_in_event(&self, collider: rp::ColliderHandle) -> Option<Entity> {
        self.entity_of(collider).or_else(|| {
            let key = collider.into_raw_parts();
            let k = self
                .dropped
                .binary_search_by_key(&key, |(c, _)| c.into_raw_parts())
                .ok()?;
            Some(self.dropped[k].1)
        })
    }

    /// The world-space box around `e`'s collider, as of the last step.
    pub(crate) fn box_of(&self, e: Entity) -> Option<(Vec3, Vec3)> {
        let aabb = self.world.colliders.get(self.links.get(e)?.collider)?.compute_aabb();
        Some((from_rp(aabb.mins), from_rp(aabb.maxs)))
    }

    fn link(&self, e: Entity) -> Option<&Link> {
        self.links.get(e)
    }

    /// Pushes a dynamic body once (an explosion, a kick), in kg × m/s at its
    /// center of mass. Returns false if nothing was pushed: `e` isn't a
    /// physics body (yet: bodies join at the next physics step), or is a
    /// character or a fixed or kinematic body, which nothing pushes.
    ///
    /// A push and a [`Velocity3D`] written in the same tick both count, in
    /// either order: the body gets the speed you wrote plus the push.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Ball(Entity);
    /// struct Kicked(bool);
    /// fn kick(ctx: &mut Ctx) {
    ///     let ball = ctx.world.resource::<Ball>().0;
    ///     let kicked = ctx.physics3d.apply_impulse(ball, vec3(5.0, 0.0, 0.0));
    ///     ctx.world.insert_resource(Kicked(kicked));
    /// }
    /// let world = Game::new("t", 1, 1).physics3d(Vec3::ZERO).sim_system(kick).run_headless_with(3, |ctx| {
    ///     let ball = ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::RigidBody::dynamic(), ponko::d3::Collider::sphere(0.5)));
    ///     ctx.world.insert_resource(Ball(ball));
    /// });
    /// assert!(world.resource::<Kicked>().0);
    /// ```
    pub fn apply_impulse(&mut self, e: Entity, impulse: Vec3) -> bool {
        self.push(e, |body| body.apply_impulse(to_rp(impulse), true))
    }

    /// Pushes a dynamic body once at a point in the world (a bullet's hit),
    /// so it spins too. Otherwise as [`apply_impulse`](Self::apply_impulse).
    pub fn apply_impulse_at(&mut self, e: Entity, impulse: Vec3, point: Vec3) -> bool {
        self.push(e, |body| {
            body.apply_impulse_at_point(to_rp(impulse), to_rp(point), true)
        })
    }

    /// Holds a body with `force` at its centre of mass and `torque` for the
    /// next step, spread over it like gravity: a force that carries the
    /// body's weight leaves it exactly at rest, where an impulse up front
    /// would leave it reading a small fall speed.
    pub(crate) fn hold(&mut self, e: Entity, force: Vec3, torque: Vec3) {
        if !self.paused {
            self.held.push((e, force, torque));
        }
    }

    /// Gives the bodies the forces of [`hold`](Self::hold) (`on`), or takes
    /// them back after the step.
    fn held_forces(&mut self, on: bool) {
        for &(e, force, torque) in &self.held {
            let Some(link) = self.links.get(e) else { continue };
            let Some(body) = self.world.bodies.get_mut(link.body).filter(|b| b.is_dynamic()) else {
                continue;
            };
            if on {
                body.add_force(to_rp(force), true);
                body.add_torque(to_rp(torque), true);
            } else {
                body.reset_forces(false);
                body.reset_torques(false);
            }
        }
        if !on {
            self.held.clear();
        }
    }

    /// Pushes `e`'s body with `impulse` if it is a dynamic one, and notes the
    /// speed that gave it.
    fn push(&mut self, e: Entity, impulse: impl FnOnce(&mut rp::RigidBody)) -> bool {
        let Some(link) = self.links.get_mut(e) else {
            return false;
        };
        let Some(body) = self.world.bodies.get_mut(link.body).filter(|b| b.is_dynamic()) else {
            return false;
        };
        let before = velocity_of(body);
        impulse(body);
        let after = velocity_of(body);
        link.pushed.linear += after.linear - before.linear;
        link.pushed.angular += after.angular - before.angular;
        true
    }

    /// The mass of a body in kg (from its collider's density and volume,
    /// or [`RigidBody3D::mass`]).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Ball(Entity);
    /// struct Weight(Option<f32>);
    /// fn weigh(ctx: &mut Ctx) {
    ///     let ball = ctx.world.resource::<Ball>().0;
    ///     let mass = ctx.physics3d.mass(ball);
    ///     ctx.world.insert_resource(Weight(mass));
    /// }
    /// let world = Game::new("t", 1, 1).physics3d(Vec3::ZERO).sim_system(weigh).run_headless_with(3, |ctx| {
    ///     let ball = ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::RigidBody::dynamic(), ponko::d3::Collider::sphere(0.5)));
    ///     ctx.world.insert_resource(Ball(ball));
    /// });
    /// assert!(world.resource::<Weight>().0.unwrap() > 0.0);
    /// ```
    pub fn mass(&self, e: Entity) -> Option<f32> {
        let link = self.link(e)?;
        self.world.bodies.get(link.body).map(|b| b.mass())
    }

    /// What the water needs to know about `e`'s body, `scale` being its
    /// entity's.
    pub(crate) fn floating(&self, e: Entity, scale: Vec3) -> Option<crate::water::Floating> {
        let body = self.world.bodies.get(self.link(e)?.body)?;
        let properties = &body.mass_properties().local_mprops;
        Some(crate::water::Floating {
            position: self.position(e)?,
            rotation: self.rotation(e)?,
            scale: if scale.is_finite() { scale } else { Vec3::ONE },
            center: from_rp(body.center_of_mass()),
            inv_mass: if body.is_dynamic() { properties.inv_mass } else { 0.0 },
            inv_inertia: from_rp(properties.inv_principal_inertia).max_element(),
            gravity_scale: body.gravity_scale(),
        })
    }

    /// A body's center of mass in the world, as of the last physics step
    /// (see [`RigidBody3D::center_of_mass`]).
    pub fn center_of_mass(&self, e: Entity) -> Option<Vec3> {
        let link = self.link(e)?;
        self.world.bodies.get(link.body).map(|b| from_rp(b.center_of_mass()))
    }

    /// Where a body is as of the last physics step: what [`d3::Transform`](crate::d3::Transform)
    /// holds right after the step (between steps it holds a blend of the
    /// last two, for drawing).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Ball(Entity);
    /// struct Where(Option<Vec3>);
    /// fn look(ctx: &mut Ctx) {
    ///     let ball = ctx.world.resource::<Ball>().0;
    ///     let at = ctx.physics3d.position(ball);
    ///     ctx.world.insert_resource(Where(at));
    /// }
    /// let world = Game::new("t", 1, 1).physics3d(Vec3::ZERO).sim_system(look).run_headless_with(3, |ctx| {
    ///     let at = ponko::d3::Transform::at(vec3(1.0, 2.0, 3.0));
    ///     let ball = ctx.world.spawn((at, ponko::d3::RigidBody::dynamic(), ponko::d3::Collider::sphere(0.5)));
    ///     ctx.world.insert_resource(Ball(ball));
    /// });
    /// assert_eq!(world.resource::<Where>().0, Some(vec3(1.0, 2.0, 3.0)));
    /// ```
    pub fn position(&self, e: Entity) -> Option<Vec3> {
        self.link(e).map(|l| l.curr.position)
    }

    /// How a body is turned as of the last physics step (the rotation
    /// [`position`](Self::position)'s transform holds right after it).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Ball(Entity);
    /// struct Turned(Option<Quat>);
    /// fn look(ctx: &mut Ctx) {
    ///     let ball = ctx.world.resource::<Ball>().0;
    ///     let turned = ctx.physics3d.rotation(ball);
    ///     ctx.world.insert_resource(Turned(turned));
    /// }
    /// let world = Game::new("t", 1, 1).physics3d(Vec3::ZERO).sim_system(look).run_headless_with(3, |ctx| {
    ///     let ball = ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::RigidBody::dynamic(), ponko::d3::Collider::sphere(0.5)));
    ///     ctx.world.insert_resource(Ball(ball));
    /// });
    /// assert_eq!(world.resource::<Turned>().0, Some(Quat::IDENTITY));
    /// ```
    pub fn rotation(&self, e: Entity) -> Option<Quat> {
        self.link(e).map(|l| l.curr.rotation)
    }

    /// How fast a body's point at `point` (in the world) moves, as of the
    /// last physics step: its velocity plus its spin around its centre of
    /// mass. `None` if `e` isn't a physics body.
    pub fn velocity_at(&self, e: Entity, point: Vec3) -> Option<Vec3> {
        let link = self.link(e)?;
        self.world
            .bodies
            .get(link.body)
            .map(|b| from_rp(b.velocity_at_point(to_rp(point))))
    }

    /// A convex hull around `points` (rocks, crates, vehicle bodies), for
    /// [`Collider3D::mesh`]. `None` if the points are all on one plane or
    /// not finite.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d3::Physics::default();
    /// let corners = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0)];
    /// assert!(physics.convex_hull(&corners).is_some());
    /// assert!(physics.convex_hull(&corners[..3]).is_none(), "flat");
    /// ```
    pub fn convex_hull(&mut self, points: &[Vec3]) -> Option<CollisionMesh> {
        Some(self.add_mesh(&CollisionMeshData::convex_hull(points)?))
    }

    /// A triangle mesh (buildings, rocks, any static level geometry), for
    /// [`Collider3D::mesh`]: `indices` are three per triangle into
    /// `vertices`. Best on fixed bodies: a dynamic one gets the mass of its
    /// bounding box.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d3::Physics::default();
    /// let floor = physics.trimesh(
    ///     &[vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 1.0)],
    ///     &[[0, 2, 1], [1, 2, 3]],
    /// );
    /// assert!(floor.is_some());
    /// ```
    ///
    /// `None` if there are no triangles, an index is out of range or a
    /// vertex isn't finite.
    pub fn trimesh(&mut self, vertices: &[Vec3], indices: &[[u32; 3]]) -> Option<CollisionMesh> {
        Some(self.add_mesh(&CollisionMeshData::trimesh(vertices, indices)?))
    }

    /// Ground for a terrain tile, from the same heights and size as
    /// [`Graphics::create_terrain_tile`](crate::gfx::Graphics::create_terrain_tile) (n × n
    /// heights, row by row along +Z, each row along +X; NaN for a hole), so
    /// the collider matches the drawn ground triangle for triangle. Give it
    /// to a [`TerrainCollider`] on the tile's entity (or a fixed body at the
    /// tile's [`d3::Transform`](crate::d3::Transform): its corner). [`CollisionMeshData::heightfield`]
    /// builds it on another thread.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d3::Physics::default();
    /// let heights = [0.0, 1.0, 2.0, 0.0, 1.0, 2.0, 0.0, 1.0, 2.0];
    /// let ground = physics.heightfield(&heights, 8.0);
    /// # let _ = ground;
    /// ```
    ///
    /// # Panics
    ///
    /// If `heights` isn't a square grid of at least 2 × 2 or `size` isn't above 0.
    #[track_caller]
    pub fn heightfield(&mut self, heights: &[f32], size: f32) -> CollisionMesh {
        self.add_mesh(&CollisionMeshData::heightfield_named(
            heights,
            size,
            "Physics3D::heightfield",
        ))
    }

    /// Lets go of a mesh made here, as [`Ctx::free`](crate::ctx::Ctx::free)
    /// does. Colliders already using it keep it until they're removed; new
    /// colliders with this handle get no shape. Its slot goes to the next
    /// mesh made, under a new handle, so this one stays dead. Freeing it
    /// again, or freeing [`Handle::NONE`](crate::handle::Handle::NONE), does nothing.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d3::Physics::default();
    /// let ground = physics.heightfield(&[0.0; 4], 2.0);
    /// assert!(physics.is_live(ground));
    /// physics.free(ground);
    /// assert!(!physics.is_live(ground));
    /// let next = physics.heightfield(&[0.0; 4], 2.0);
    /// assert!(physics.is_live(next) && next != ground);
    /// ```
    pub fn free(&mut self, mesh: CollisionMesh) {
        if let Some(slot) = self.mesh_ids.slot(mesh.id)
            && let Some(s) = self.meshes.get_mut(slot)
            && s.shape.take().is_some()
        {
            self.mesh_ids.release(mesh.id);
        }
    }

    /// Puts another shape in live `mesh` (its file changed while the game
    /// runs): the colliders that use it, scaled ones too, have the new shape
    /// from now on, where their bodies are and as fast as they move.
    pub(crate) fn replace_mesh(&mut self, mesh: CollisionMesh, data: &CollisionMeshData) {
        let Some(slot) = self.mesh_ids.slot(mesh.id).filter(|_| self.is_live(mesh)) else {
            return;
        };
        self.meshes[slot] = MeshSlot {
            shape: Some(data.shape.clone()),
            offset: data.offset,
            surfaces: data.surfaces.clone(),
        };
        self.scaled_meshes.retain(|(id, _), _| *id != mesh.id);
        for k in 0..self.links.iter().count() {
            let link = self.links.at(k);
            let (kind, pose, collider) = (link.kind, link.curr, link.collider);
            let uses = match kind {
                LinkKind::Body(_, c) => c.shape.collision_mesh() == Some(mesh),
                LinkKind::Terrain(t, _) => t.mesh == mesh,
                LinkKind::Character(_) => false,
            };
            if uses && self.change_link(k, kind, None) && !kind.moves() {
                self.links.at_mut(k).rect = self.rect_of(collider, pose);
            }
        }
    }

    /// Says anew what live `mesh` is made of.
    pub(crate) fn set_surfaces(&mut self, mesh: CollisionMesh, surfaces: Surfaces) {
        if let Some(slot) = self.mesh_ids.slot(mesh.id).filter(|_| self.is_live(mesh)) {
            self.meshes[slot].surfaces = surfaces;
        }
    }

    /// Whether `mesh` is a live mesh of this world, as
    /// [`Ctx::is_live`](crate::ctx::Ctx::is_live) tells. False for
    /// [`Handle::NONE`](crate::handle::Handle::NONE).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let physics = ponko::d3::Physics::default();
    /// assert!(!physics.is_live(Handle::NONE));
    /// ```
    #[must_use]
    pub fn is_live(&self, mesh: CollisionMesh) -> bool {
        self.mesh(mesh).is_some()
    }

    /// Calls `edge` with the edges of `mesh` scaled by `scale` (mirrored by
    /// a negative component, but a heightfield's Y), in the collider's
    /// frame (the entity's, before its rotation and position):
    /// every edge of a convex hull and of a compound's parts, and of triangle meshes and heightfields
    /// the three edges of each triangle within `reach` of `near` (in that
    /// frame too), found through the mesh's own tree or grid, so a big mesh
    /// costs what is near. For debug drawing's colliders view; allocates
    /// nothing. `false` for a freed mesh.
    pub(crate) fn mesh_edges_near(
        &self,
        mesh: CollisionMesh,
        scale: Vec3,
        (near, reach): (Vec3, f32),
        mut edge: impl FnMut(Vec3, Vec3),
    ) -> bool {
        use rapier3d::parry::bounding_volume::Aabb;
        use rapier3d::parry::query::PointQuery;
        use rapier3d::parry::shape::Triangle;
        let Some(slot) = self.mesh(mesh) else {
            return false;
        };
        let Some(shape) = slot.shape.as_ref() else {
            return false;
        };
        // A negative component mirrors the mesh, as it does its collider;
        // a heightfield's Y takes the size only.
        let tiny = Vec3::splat(1e-6);
        let scale = if shape.as_heightfield().is_some() {
            scale.with_y(scale.y.abs())
        } else {
            scale
        };
        let scale = Vec3::select(scale.abs().cmplt(tiny), tiny.copysign(scale), scale);
        let place = |p: rp::Vector| (from_rp(p) + slot.offset) * scale;
        // The query box in the shape's own (unscaled) frame.
        let center = near / scale - slot.offset;
        let half = Vec3::splat(reach) / scale.abs();
        let query = Aabb::new(to_rp(center - half), to_rp(center + half));
        let mut triangle = |t: &Triangle| {
            let (a, b, c) = (place(t.a), place(t.b), place(t.c));
            let placed = Triangle::new(to_rp(a), to_rp(b), to_rp(c));
            if placed.distance_to_local_point(to_rp(near), true) <= reach {
                edge(a, b);
                edge(b, c);
                edge(c, a);
            }
        };
        if let Some(field) = shape.as_heightfield() {
            field.map_elements_in_local_aabb(&query, &mut |_, t| triangle(t));
        } else if let Some(trimesh) = shape.as_trimesh() {
            for i in trimesh.bvh().intersect_aabb(&query) {
                triangle(&trimesh.triangle(i));
            }
        } else if let Some(hull) = shape.as_convex_polyhedron() {
            let points = hull.points();
            for e in hull.edges() {
                let [a, b] = e.vertices;
                edge(place(points[a as usize]), place(points[b as usize]));
            }
        } else if shape.as_compound().is_some()
            && let Some((scaled, offset, _)) = self.scaled_mesh(mesh, scale)
            && let Some(compound) = scaled.as_compound()
        {
            // Its parts don't all stretch.
            let place = |p: rp::Vector| from_rp(p) + offset;
            for (pose, part) in compound.shapes() {
                part_edges(part, |a, b| {
                    edge(place(pose.transform_point(a)), place(pose.transform_point(b)));
                });
            }
        }
        true
    }

    /// How many collision meshes are live.
    pub(crate) fn live_count(&self) -> usize {
        self.meshes.iter().filter(|s| s.shape.is_some()).count()
    }

    fn mesh(&self, mesh: CollisionMesh) -> Option<&MeshSlot> {
        let slot = self.mesh_ids.slot(mesh.id)?;
        self.meshes.get(slot).filter(|s| s.shape.is_some())
    }

    fn add_shape(&mut self, shape: rp::SharedShape, offset: Vec3, surfaces: Surfaces) -> CollisionMesh {
        let id = self.mesh_ids.make(self.meshes.len(), "collision mesh");
        let slot = (id & ponko_base::slots::INDEX_MASK) as usize;
        let made = MeshSlot {
            shape: Some(shape),
            offset,
            surfaces,
        };
        if slot == self.meshes.len() {
            self.meshes.push(made);
        } else {
            self.meshes[slot] = made;
        }
        CollisionMesh { id }
    }

    /// `mesh` scaled by `scale` for a [`Shape3D::ScaledMesh`], with where
    /// it sits: the copy a collider already uses, or a new one (then
    /// `true`). `None` for a freed mesh, or a scale that leaves nothing.
    pub(crate) fn scaled_mesh(&self, mesh: CollisionMesh, scale: Vec3) -> Option<(rp::SharedShape, Vec3, bool)> {
        let slot = self.mesh(mesh)?;
        let base = slot.shape.as_ref()?;
        if scale == Vec3::ONE {
            return Some((base.clone(), slot.offset, false));
        }
        let offset = if base.as_heightfield().is_some() {
            // A mirrored heightfield is built mirrored, around its center.
            slot.offset * scale.with_y(scale.y.abs())
        } else {
            slot.offset * scale
        };
        let key = (mesh.id, scale.to_array().map(f32::to_bits));
        if let Some(shape) = self.scaled_meshes.get(&key).and_then(std::sync::Weak::upgrade) {
            return Some((rp::SharedShape(shape), offset, false));
        }
        Some((streaming::scaled_copy(base, scale)?, offset, true))
    }

    /// [`scaled_mesh`](Self::scaled_mesh), keeping a new copy for the
    /// next collider at the same scale.
    fn scaled_mesh_kept(&mut self, mesh: CollisionMesh, scale: Vec3) -> Option<(rp::SharedShape, Vec3)> {
        let (shape, offset, fresh) = self.scaled_mesh(mesh, scale)?;
        if fresh {
            // Copies no collider holds any more go first.
            self.scaled_meshes.retain(|_, copy| copy.strong_count() > 0);
            let key = (mesh.id, scale.to_array().map(f32::to_bits));
            self.scaled_meshes.insert(key, std::sync::Arc::downgrade(&shape.0));
        }
        Some((shape, offset))
    }

    /// A rapier collider for a terrain collider, scaled with its tile: the
    /// scaled copy a [`Shape3D::ScaledMesh`] uses (a triangle mesh is built
    /// again from its scaled corners, so a mirrored tile is mirrored and
    /// its triangles still face out), not rapier's own scaling.
    fn terrain_collider_of(&mut self, t: &TerrainCollider, scale: Vec3, e: Entity) -> rp::Collider {
        let c = Collider3D {
            friction: t.friction,
            restitution: t.restitution,
            layer: t.layer,
            ..Collider3D::scaled_mesh(t.mesh, scale)
        };
        self.collider_of(&c, e)
    }

    /// The shape of `c` and where it sits, before the collider's own offset;
    /// `None` for a freed mesh.
    pub(crate) fn shape_of(&mut self, c: &Collider3D) -> Option<(rp::SharedShape, Vec3)> {
        match c.shape {
            Shape3D::Mesh(mesh) => self
                .mesh(mesh)
                .and_then(|slot| slot.shape.clone().map(|shape| (shape, slot.offset))),
            Shape3D::ScaledMesh { mesh, scale } => self.scaled_mesh_kept(mesh, scale),
            primitive => primitive.primitive_shape().map(|shape| (shape, Vec3::ZERO)),
        }
    }

    /// A rapier collider for `c` (a speck touching nothing for a freed mesh).
    fn collider_of(&mut self, c: &Collider3D, e: Entity) -> rp::Collider {
        let resolved = self.shape_of(c);
        let dead = resolved.is_none();
        // A freed mesh leaves a speck that touches nothing.
        let (shape, offset) = resolved.unwrap_or_else(|| (rp::SharedShape::ball(f32::EPSILON), Vec3::ZERO));
        let mut types = rp::ActiveCollisionTypes::default();
        if c.sensor {
            // Characters are kinematic: let them set off fixed triggers.
            types |= rp::ActiveCollisionTypes::KINEMATIC_FIXED | rp::ActiveCollisionTypes::KINEMATIC_KINEMATIC;
        }
        let groups = if dead {
            CollisionGroups::NONE
        } else {
            self.layers.groups(c.layer)
        };
        rp::ColliderBuilder::new(shape)
            .density(c.density)
            .friction(c.friction)
            .restitution(c.restitution)
            .sensor(c.sensor)
            .translation(to_rp(c.offset + offset))
            .collision_groups(groups_to_rp(groups))
            .active_collision_types(types)
            .active_events(rp::ActiveEvents::COLLISION_EVENTS)
            .user_data(u128::from(e.to_bits()))
            .build()
    }

    /// The slots of links that move, rebuilt if links changed.
    fn moving(&mut self) -> &[u32] {
        if self.moving_dirty {
            self.moving_dirty = false;
            let links = &self.links;
            links.sorted_slots(&mut self.moving, |l| l.kind.moves());
            links.sorted_slots(&mut self.statics, |l| !l.kind.moves());
            self.dominance = links.iter().any(|l| {
                matches!(l.kind, LinkKind::Body(rigid, _) if rigid.kind == BodyKind::Dynamic && rigid.dominance != 0)
            });
        }
        &self.moving
    }

    /// See [`Physics3D::dominance`](Self::dominance).
    fn uses_dominance(&mut self) -> bool {
        self.moving();
        self.dominance
    }

    /// What [`Ctx::why_no_contact`] needs to know about two bodies.
    pub(crate) fn pair(&self, a: Entity, b: Entity) -> Option<Pair> {
        let (one, two) = (self.link(a)?, self.link(b)?);
        let (ca, cb) = (
            self.world.colliders.get(one.collider)?,
            self.world.colliders.get(two.collider)?,
        );
        let narrow = &self.world.narrow_phase;
        let contact = narrow.contact_pair(one.collider, two.collider);
        let distance = rapier3d::parry::query::distance(ca.position(), ca.shape(), cb.position(), cb.shape());
        Some(Pair {
            sides: [self.side(one, ca), self.side(two, cb)],
            distance: distance.map_or(0.0, |d| d.distance),
            touching: contact.is_some_and(|pair| pair.has_any_active_contact())
                || narrow.intersection_pair(one.collider, two.collider) == Some(true),
        })
    }

    fn side(&self, link: &Link, collider: &rp::Collider) -> Side {
        let (kind, character, layer) = match link.kind {
            LinkKind::Body(rigid, shape) => (rigid.kind, false, shape.layer),
            LinkKind::Character(capsule) => (BodyKind::Kinematic, true, capsule.layer),
            LinkKind::Terrain(terrain, _) => (BodyKind::Fixed, false, terrain.layer),
        };
        let size = from_rp(collider.compute_aabb().extents());
        let body = self.world.bodies.get(link.body);
        let groups = collider.collision_groups();
        Side {
            kind,
            character,
            sensor: collider.is_sensor(),
            one_way: false,
            ccd: body.is_some_and(|b| b.is_ccd_enabled()),
            layer,
            groups: CollisionGroups::new(groups.memberships.bits(), groups.filter.bits()),
            empty: size.max_element() < 1e-4,
            streamed_out: !link.active,
            step: body.map_or(0.0, |b| {
                from_rp(b.linvel()).length() * self.world.integration_parameters.dt
            }),
            thickness: size.min_element(),
            offset: collider
                .position_wrt_parent()
                .map_or(0.0, |p| from_rp(p.translation).length()),
        }
    }

    /// Takes over the game's table of layers when it changed since the last
    /// step: every collider is asked again what it touches.
    fn sync_layers(&mut self, world: &World) {
        let Some(layers) = world.get_resource::<CollisionLayers>() else {
            return;
        };
        if *layers == self.layers {
            return;
        }
        self.layers = layers.clone();
        for link in self.links.iter() {
            let layer = match link.kind {
                LinkKind::Body(_, shape) => shape.layer,
                LinkKind::Character(capsule) => capsule.layer,
                LinkKind::Terrain(terrain, _) => terrain.layer,
            };
            let groups = groups_to_rp(self.layers.groups(layer));
            let nothing = groups_to_rp(CollisionGroups::NONE);
            if let Some(collider) = self.world.colliders.get_mut(link.collider)
                && collider.collision_groups() != groups
                // The speck of a freed mesh goes on touching nothing.
                && collider.collision_groups() != nothing
            {
                collider.set_collision_groups(groups);
                // Has the broad phase look for new neighbours.
                collider.set_translation_wrt_parent(
                    collider
                        .position_wrt_parent()
                        .map_or(rp::Vector::ZERO, |p| p.translation),
                );
            }
        }
        // What slept on something may fall through it now.
        for (_, body) in self.world.bodies.iter_mut() {
            if !body.is_fixed() {
                body.wake_up(true);
            }
        }
    }

    /// Puts `e` in the physics world. With collider streaming on, a static
    /// collider starts out (the streaming pass brings it in when it's near).
    /// `pose` is where, `t` the transform it has now.
    fn insert_link(&mut self, e: Entity, pose: Pose, kind: LinkKind, velocity: Velocity3D) {
        self.moving_dirty = true;
        self.fixed_changes += u64::from(!kind.moves());
        let active = kind.moves() || self.streaming.is_none();
        let (body, collider) = match kind {
            LinkKind::Body(rigid, shape) => {
                let body = self.world.insert_body(body_of(pose, rigid, velocity));
                let mut collider = self.collider_of(&shape, e);
                set_mass(&mut collider, rigid);
                collider.set_enabled(active);
                (body, self.world.insert_collider(collider, Some(body)))
            }
            LinkKind::Character(capsule) => {
                let body = self.world.insert_body(
                    rp::RigidBodyBuilder::kinematic_position_based()
                        .pose(pose_to_rp(pose.position, Quat::IDENTITY))
                        .build(),
                );
                let collider = capsule.collider(e, &self.layers);
                (body, self.world.insert_collider(collider, Some(body)))
            }
            LinkKind::Terrain(terrain, scale) => {
                let body = self
                    .world
                    .insert_body(body_of(pose, RigidBody3D::fixed(), Velocity3D::default()));
                let mut collider = self.terrain_collider_of(&terrain, scale, e);
                collider.set_enabled(active);
                (body, self.world.insert_collider(collider, Some(body)))
            }
        };
        if !active {
            self.streamed_out = true;
        }
        let rect = if kind.moves() {
            [0.0; 4]
        } else {
            self.rect_of(collider, pose)
        };
        // Any link with `e`'s index was taken out (its body removed) first.
        self.links.insert(
            e,
            Link {
                entity: e,
                body,
                collider,
                active,
                rect,
                kind,
                velocity,
                pushed: Velocity3D::default(),
                prev: pose,
                curr: pose,
                ahead: character::Ahead::default(),
                off: false,
                seen: self.step,
            },
        );
    }

    /// Takes the body of disabled entity `e` out of the simulation. One that
    /// moves keeps its place and speed for when it is enabled; ground, which
    /// has nothing to keep, is made again then.
    fn switch_off(&mut self, e: Entity, step: u64) {
        let Some(k) = self.links.slot(e) else { return };
        let link = self.links.at_mut(k);
        if !link.kind.moves() {
            self.remove(e.index());
            return;
        }
        link.seen = step;
        if !link.off {
            link.off = true;
            link.prev = link.curr;
            link.pushed = Velocity3D::default();
            if let Some(body) = self.world.bodies.get_mut(link.body) {
                body.set_enabled(false);
            }
        }
    }

    /// Removes the link of the entity with `index`, and its body.
    fn remove(&mut self, index: u32) {
        if let Some(link) = self.links.remove_index(index) {
            self.moving_dirty = true;
            self.fixed_changes += u64::from(!link.kind.moves());
            self.dropped.push((link.collider, link.entity));
            self.world.remove_body(link.body);
        }
    }

    /// Changes the body of the link at slot `k` to `kind` where it stands:
    /// it keeps its pose, its speed and what it touches. Returns false for
    /// another sort of link (a body that becomes a character), which needs
    /// a new body.
    fn change_link(&mut self, k: usize, mut kind: LinkKind, velocity: Option<Velocity3D>) -> bool {
        let link = *self.links.at(k);
        if let (LinkKind::Character(has), LinkKind::Character(capsule)) = (link.kind, &mut kind) {
            *capsule = capsule.or_as_it_was(has, self, link.body, link.curr.position);
            if kind == link.kind {
                return true; // No room to grow: asked again at every step.
            }
        }
        let mut density = None;
        let collider = match (link.kind, kind) {
            (LinkKind::Body(old, _), LinkKind::Body(rigid, shape)) => {
                if let Some(body) = self.world.bodies.get_mut(link.body) {
                    set_body(body, rigid);
                    if old.kind != rigid.kind {
                        let v = velocity.unwrap_or(link.velocity);
                        set_velocity(body, v);
                        let link = self.links.at_mut(k);
                        link.velocity = v;
                        link.pushed = Velocity3D::default();
                    }
                }
                let mut collider = self.collider_of(&shape, link.entity);
                if !set_mass(&mut collider, rigid) {
                    density = Some(shape.density);
                }
                collider
            }
            (LinkKind::Character(_), LinkKind::Character(capsule)) => capsule.collider(link.entity, &self.layers),
            (LinkKind::Terrain(..), LinkKind::Terrain(terrain, scale)) => {
                self.terrain_collider_of(&terrain, scale, link.entity)
            }
            _ => return false,
        };
        if let Some(old) = self.world.colliders.get_mut(link.collider) {
            set_collider(old, &collider, density);
        }
        self.links.at_mut(k).kind = kind;
        self.moving_dirty = true;
        self.fixed_changes += u64::from(!(kind.moves() && link.kind.moves()));
        if kind.moves() && !link.active {
            // Streaming only leaves out what stands still.
            self.set_active(k, true);
        }
        true
    }

    /// Removes the links `pick` accepts, in entity-index order so runs
    /// stay deterministic.
    fn remove_where(&mut self, pick: impl FnMut(&Link) -> bool) {
        let mut gone = std::mem::take(&mut self.gone);
        self.links.sorted_indices(&mut gone, pick);
        for &index in &gone {
            self.remove(index);
        }
        self.gone = gone;
    }

    /// Bytes the links table holds on the heap.
    #[cfg(test)]
    pub(crate) fn links_heap_bytes(&self) -> usize {
        self.links.heap_bytes()
    }

    /// The world tick up to which the step has read what changed. Removal logs
    /// are kept from there on, or the next step must look at every entity.
    /// `None` when it does so anyway, and while paused: the logs would grow.
    pub(crate) fn changes_seen(&self) -> Option<ponko_ecs::Tick> {
        self.changes_seen.filter(|_| !self.paused)
    }

    /// Removes every body and character (and with them their joints),
    /// keeping gravity, collision meshes, hooks and settings: the world's
    /// entities were replaced (a scene or save was loaded), so ids may now
    /// name different entities and nothing of the old bodies may carry
    /// over. The next step builds them afresh from the components; until
    /// then queries find nothing.
    pub(crate) fn forget_bodies(&mut self) {
        joints::forget(self);
        self.remove_where(|_| true);
        // Their ids mean nothing now: nobody hears of the collisions they were in.
        self.dropped.clear();
        // Emptied sets remember who was in them, in the ids and the order of
        // what comes next: a save would go on in another way after each load.
        self.world = rp::PhysicsWorld {
            gravity: self.world.gravity,
            integration_parameters: self.world.integration_parameters,
            ..rp::PhysicsWorld::new()
        };
    }

    /// Makes every body again at the next step, from the components, as on a
    /// machine that just loaded the world.
    pub(crate) fn start_over(&mut self) {
        self.forget_bodies();
        self.world_loads = u64::MAX;
    }

    /// Moves every body and collider by `-delta`, and the poses physics
    /// draws between, for [`origin::shift`](crate::origin::shift):
    /// nothing is made again, so velocities, contacts and sleep carry on,
    /// and queries see the moved world at once.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        if delta == Vec3::ZERO {
            return;
        }
        self.fixed_changes += 1;
        let d = to_rp(delta);
        for (_, body) in self.world.bodies.iter_mut() {
            let mut pose = *body.position();
            pose.translation -= d;
            body.set_position(pose, false);
        }
        for (_, collider) in self.world.colliders.iter_mut() {
            if collider.parent().is_none() {
                let mut pose = *collider.position();
                pose.translation -= d;
                collider.set_position(pose);
            }
        }
        self.world
            .bodies
            .propagate_modified_body_positions_to_colliders(&mut self.world.colliders);
        // Only where things are found. The next step looks for contacts: one
        // that began here would be told to nobody.
        let world = &mut self.world;
        for (handle, collider) in world.colliders.iter().filter(|(_, c)| c.is_enabled()) {
            let area = collider.compute_aabb();
            world.broad_phase.set_aabb(&world.integration_parameters, handle, area);
        }
        for link in self.links.iter_mut() {
            link.prev.position -= delta;
            link.curr.position -= delta;
            let [x0, z0, x1, z1] = link.rect;
            link.rect = [x0 - delta.x, z0 - delta.z, x1 - delta.x, z1 - delta.z];
        }
    }
}

/// The body's own mass and center of mass, if it has them, on its collider
/// (a collider's mass properties are in its own frame, shifted by its offset).
/// Returns whether it has any. The collider isn't in the physics world yet.
fn set_mass(collider: &mut rp::Collider, rigid: RigidBody3D) -> bool {
    let mass = rigid.mass.filter(|m| *m > 0.0 && m.is_finite());
    let center = rigid.center_of_mass.filter(|c| c.is_finite());
    if mass.is_none() && center.is_none() {
        return false;
    }
    let mut props = collider.mass_properties();
    if let Some(mass) = mass {
        if props.mass() > 0.0 {
            props.set_mass(mass, true);
        } else {
            props = rp::MassProperties::new(props.local_com, mass, rp::Vector::splat(mass * 0.1));
        }
    }
    if let Some(center) = center {
        props.local_com = to_rp(center) - collider.position().translation;
    }
    collider.set_mass_properties(props);
    true
}

fn body_of(pose: Pose, rigid: RigidBody3D, velocity: Velocity3D) -> rp::RigidBody {
    let mut body = rp::RigidBodyBuilder::new(body_type(rigid.kind))
        .pose(pose_to_rp(pose.position, pose.rotation))
        .linvel(to_rp(velocity.linear))
        .angvel(to_rp(velocity.angular))
        .build();
    set_body(&mut body, rigid);
    body
}

fn body_type(kind: BodyKind) -> rp::RigidBodyType {
    match kind {
        BodyKind::Dynamic => rp::RigidBodyType::Dynamic,
        BodyKind::Kinematic => rp::RigidBodyType::KinematicVelocityBased,
        // `Fixed`, the last one: the type may get more.
        _ => rp::RigidBodyType::Fixed,
    }
}

/// Gives a new or a simulated body the settings of `rigid` (its mass is
/// its collider's, see [`set_mass`]).
fn set_body(body: &mut rp::RigidBody, rigid: RigidBody3D) {
    body.set_body_type(body_type(rigid.kind), true);
    body.set_dominance_group(rigid.dominance);
    body.set_gravity_scale(rigid.gravity_scale, true);
    body.set_linear_damping(rigid.linear_damping);
    body.set_angular_damping(rigid.angular_damping);
    body.enable_ccd(rigid.ccd);
    body.lock_rotations(rigid.lock_rotation, true);
}

/// Gives a simulated collider the settings of `new`, which isn't in the
/// physics world, with the mass of `density` or else that of `new`. It
/// stays the same collider, so what touches it goes on touching it.
fn set_collider(collider: &mut rp::Collider, new: &rp::Collider, density: Option<f32>) {
    // Also when the shape is the same: rapier takes a new friction or
    // bounciness into contacts it already has only with a new shape, which
    // also wakes the body and what rests on it.
    collider.set_shape(new.shared_shape().clone());
    match density {
        Some(density) => collider.set_density(density),
        None => collider.set_mass_properties(new.mass_properties()),
    }
    collider.set_friction(new.friction());
    collider.set_restitution(new.restitution());
    collider.set_sensor(new.is_sensor());
    collider.set_active_collision_types(new.active_collision_types());
    collider.set_collision_groups(new.collision_groups());
    // Has the broad phase look around again too, for the pairs a sensor
    // meets and a solid collider doesn't.
    collider.set_translation_wrt_parent(new.translation());
}

fn velocity_of(body: &rp::RigidBody) -> Velocity3D {
    Velocity3D {
        linear: from_rp(body.linvel()),
        angular: from_rp(body.angvel()),
    }
}

fn set_velocity(body: &mut rp::RigidBody, v: Velocity3D) {
    body.set_linvel(to_rp(v.linear), true);
    body.set_angvel(to_rp(v.angular), true);
}

/// Makes the components visible to the inspector, saves and agents, also in
/// a game that doesn't turn physics on: its levels load all the same.
pub(crate) fn reflect(world: &mut World) {
    use crate::reflect::WorldReflect;
    world.reflect::<RigidBody3D>();
    crate::reflect::reflect_collider(world);
    world.reflect::<Velocity3D>();
    world.reflect::<Surface>();
    world.reflect::<HitZones>();
    world.reflect::<Car>();
    world.reflect::<WheelModel>();
    world.reflect::<Character3D>();
    world.reflect::<Vehicle3D>();
    world.reflect::<ColliderFocus>();
    world.reflect::<SquareColliderFocus>();
    world.reflect::<TerrainCollider>();
    world.reflect::<Joint3D>();
    world.reflect::<ContactModifier3D>();
    world.reflect::<crate::water::Buoyancy>();
}

/// Sets up `ctx.physics3d` for a game that uses 3D physics.
pub(crate) fn start(ctx: &mut Ctx, gravity: Vec3) {
    ctx.physics3d = Physics3D::new(gravity);
    ctx.physics3d.sync_layers(&ctx.world);
    Drawn3D::install(&mut ctx.world);
}

/// Says so, once, if the level just loaded from `path` has 3D bodies and nothing
/// moves them: the game never called [`Game::physics3d`](crate::game::Game::physics3d).
pub(crate) fn warn_if_off(ctx: &mut Ctx, path: &str) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if ctx.world.get_resource::<Drawn3D>().is_none() && !ctx.world.query::<&RigidBody3D>().is_empty() {
        SAID.call_once(|| {
            ponko_base::say!(
                Warn,
                "warning: {path} has 3D bodies, but the game doesn't turn physics on, so they stay where they \
                 are: add `.physics3d(vec3(0.0, -9.81, 0.0))` after `Game::new(..)`"
            )
        });
    }
}

/// Steps the 3D physics world one simulation tick: picks up new, changed
/// and removed bodies, moves characters, simulates, writes poses and
/// velocities back, and sends [`CollisionStarted`] / [`CollisionStopped`]
/// events. Added by [`Game::physics3d`](crate::game::Game::physics3d); remove or
/// reorder it like any other system.
///
/// Does nothing while [`ctx.physics3d.pause()`](Physics3D::pause)
/// holds it.
pub fn step_physics3d(ctx: &mut Ctx) {
    ctx.physics3d.rested = ctx.physics3d.paused;
    if ctx.physics3d.paused {
        return;
    }
    let dt = ctx.time.dt();
    step(&mut ctx.physics3d, &mut ctx.world, &mut ctx.events, dt);
}

/// What [`step_physics3d`] uses, as a declaration: it writes the 3D physics
/// service ([`Service::Physics3D`](crate::access::Service::Physics3D)), reads
/// the timestep ([`Service::Time`](crate::access::Service::Time)), reads the
/// body, collider, contact-modifier, terrain and streaming-focus
/// components and the count of world loads (a load drops every body), writes
/// [`d3::Transform`](crate::d3::Transform), [`Velocity3D`], [`Character3D`], [`Vehicle3D`],
/// [`Car`] with the body, the collider and the attached wheels of one,
/// [`Joint3D`] (where a new joint holds), [`Ragdoll3D`] and the ragdolls' skeletons, and sends [`CollisionStarted`]
/// and [`CollisionStopped`]. Nothing else: no other resources, commands,
/// drawing or input.
///
/// [`Game::physics3d`](crate::game::Game::physics3d) registers the step with this
/// declaration, so [`Game::access_report`](crate::game::Game::access_report) lists
/// what the step touches and debug builds check that it stays inside it.
/// Declare it ([`IntoSystem::access`](crate::game::IntoSystem::access)) when you
/// place the step yourself. The step keeps `&mut Ctx` and its place in
/// the order; see [`access`](crate::access).
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn step_physics3d_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .write_service(Service::Physics3D)
        .read_service(Service::Time)
        .write::<Transform3D>()
        .write::<Car>()
        .read::<WheelModel>()
        .write::<RigidBody3D>()
        .write::<Collider3D>()
        .read::<Surface>()
        .read::<crate::attach::Attached>()
        .write::<crate::attach::Attached3D>()
        .read_resource::<CollisionLayers>()
        .write::<Velocity3D>()
        .write::<Character3D>()
        .write::<Vehicle3D>()
        .write::<Joint3D>()
        .read::<ContactModifier3D>()
        .read::<TerrainCollider>()
        .read::<ColliderFocus>()
        .read::<SquareColliderFocus>()
        .read::<Disabled>()
        .read_resource::<crate::reflect::WorldLoads>()
        .write::<Ragdoll3D>()
        .read::<HitZones>()
        .read::<crate::hierarchy::Hidden>()
        .read::<crate::hierarchy::Children>()
        .write::<crate::anim::Skeleton>()
        .send_events::<CollisionStarted>()
        .send_events::<CollisionStopped>()
}

/// What the last frame drew at a blend of two steps.
type Drawn3D = crate::hierarchy::DrawnPoses<Transform3D>;

/// What [`interpolate_physics3d`] uses, as a declaration: it reads the 3D
/// physics service, the frame's place between two steps
/// ([`Service::Time`](crate::access::Service::Time)) and what is attached to
/// the bodies, and writes [`d3::Transform`](crate::d3::Transform) and its own
/// notes. [`Game::physics3d`](crate::game::Game::physics3d)
/// registers the blend with it.
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn interpolate_physics3d_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .read_service(Service::Physics3D)
        .read_service(Service::Time)
        .write::<Transform3D>()
        .read::<crate::hierarchy::Children>()
        .read::<crate::attach::Attached>()
        .read::<crate::attach::Attached3D>()
        .write_resource::<Drawn3D>()
}

/// The step itself, with only what it touches: the physics state (bodies,
/// joints, contact rules, ragdolls), the world whose body, character,
/// vehicle, joint and terrain components it reads and writes, the event
/// queue that gets the collision events, and the timestep. No `Ctx`, window
/// or device is needed, so tests (and a future scheduler) can see and
/// supply exactly these inputs.
fn step(physics: &mut Physics3D, world: &mut World, events: &mut Events, dt: f32) {
    physics.step += 1;
    physics.world.integration_parameters.dt = dt;
    {
        crate::profile_scope!("physics3d/sync");
        car::build(world, &mut physics.garage);
        sync_into(physics, world);
    }
    {
        crate::profile_scope!("physics3d/stream");
        streaming::stream(physics, world);
    }
    joints::sync(physics, world);
    contacts::sync(physics, world);
    physics.world.gravity = to_rp(physics.gravity);
    {
        crate::profile_scope!("physics3d/characters");
        character::move_characters(physics, world, dt);
    }
    {
        crate::profile_scope!("physics3d/vehicles");
        car::drive(world, &physics.garage, dt);
        vehicle::step_vehicles(physics, world, dt);
    }
    physics.held_forces(true);
    let hooks = contacts::Hooks {
        table: &physics.contact_table,
        custom: physics.contact_hook.as_deref(),
    };
    {
        crate::profile_scope!("physics3d/simulate");
        physics.world.step_with_events(&hooks, &physics.collector);
    }
    vehicle::let_go(physics);
    physics.held_forces(false);
    if physics.uses_dominance() {
        dominance::transfer_velocity(physics, dt);
    }
    physics.end_moves();
    {
        crate::profile_scope!("physics3d/write_back");
        write_back(physics, world);
        car::after_step(world, &mut physics.garage, dt);
        pose_ragdolls(world, &mut physics.ragdolls);
    }
    {
        crate::profile_scope!("physics3d/hit zones");
        physics.zones.sync(world, dt);
    }
    std::mem::swap(
        &mut physics.events,
        &mut *physics
            .collector
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    physics.dropped.sort_unstable_by_key(|(c, _)| c.into_raw_parts());
    for i in 0..physics.events.len() {
        let (a, b, flags, started) = match physics.events[i] {
            rp::CollisionEvent::Started(a, b, f) => (a, b, f, true),
            rp::CollisionEvent::Stopped(a, b, f) => (a, b, f, false),
        };
        let (Some(a), Some(b)) = (physics.entity_in_event(a), physics.entity_in_event(b)) else {
            continue;
        };
        let sensor = flags.contains(rp::CollisionEventFlags::SENSOR);
        if started {
            events.send(CollisionStarted { a, b, sensor });
        } else {
            events.send(CollisionStopped { a, b, sensor });
        }
    }
    physics.events.clear();
    physics.dropped.clear();
}

/// Draws moving bodies smoothly: from here to the next simulation tick, each
/// moving body's [`d3::Transform`](crate::d3::Transform) is a blend of its
/// last two poses, by how far the frame is between them
/// ([`Time::fixed_alpha`](crate::time::Time::fixed_alpha)). Added as the first
/// frame system by [`Game::physics3d`](crate::game::Game::physics3d), so camera
/// code sees the blended pose too.
///
/// What is attached to a body ([`Attached3D`](crate::attach::Attached3D), at
/// any depth) and kept in place by
/// [`follow_attachments`](crate::systems::follow_attachments) is placed from
/// the blended pose with it.
///
/// The blend is only for frames: before each tick every transform is back at
/// the pose of the last step, so simulation systems see exact steps, and so
/// do world saves, also one made in a frame system. A position you set (a
/// teleport) isn't blended. A rotation you set is drawn as you set it, and
/// the body still moves smoothly. While
/// [`pause`](Physics3D::pause) holds the step, bodies are drawn
/// where the last step left them, so they don't sway between two poses. Does
/// nothing in headless runs, where frames and ticks line up, but for those
/// with a [`headless_frame_rate`](crate::game::Game::headless_frame_rate).
pub fn interpolate_physics3d(ctx: &mut Ctx) {
    if !ctx.draws_between_ticks() {
        return;
    }
    let world = &mut ctx.world;
    let alpha = ctx.time.fixed_alpha();
    let physics = &mut ctx.physics3d;
    physics.rested |= physics.paused;
    if physics.rested || !(0.0..1.0).contains(&alpha) || physics.links.is_empty() {
        return;
    }
    if world.get_resource::<Drawn3D>().is_none() {
        // The world was replaced since the game started.
        Drawn3D::install(world);
    }
    physics.moving();
    let (links, moving) = (&physics.links, &physics.moving);
    world.resource_scope::<Drawn3D, _>(|world, crate::hierarchy::DrawnPoses(drawn)| {
        for &i in moving {
            let link = links.at(i as usize);
            if link.prev == link.curr {
                // It stands still. What hangs off it still follows a turn
                // you gave it since.
                if let Some(&t) = world.get::<Transform3D>(link.entity)
                    && t.position == link.curr.position
                    && t.rotation != link.curr.rotation
                {
                    crate::hierarchy::draw_children_at(world, link.entity, t, drawn);
                }
                continue;
            }
            let Some(t) = world.get_mut::<Transform3D>(link.entity) else {
                continue;
            };
            if t.position != link.curr.position {
                continue; // you moved it since: a teleport at the next step
            }
            let stepped = *t;
            t.position = link.prev.position.lerp(link.curr.position, alpha);
            // A rotation you wrote since is drawn as it is, and a
            // character's is always yours.
            if let LinkKind::Body(..) = link.kind
                && t.rotation == link.curr.rotation
            {
                t.rotation = link.prev.rotation.slerp(link.curr.rotation, alpha);
            }
            let now = *t;
            drawn.push(crate::hierarchy::Drawn {
                entity: link.entity,
                stepped,
                drawn: now,
            });
            crate::hierarchy::draw_children_at(world, link.entity, now, drawn);
        }
    });
}

/// Whether `t` is where the last step left the body of `link`: characters
/// only own their position, so turning one isn't a teleport. The scale is no
/// part of where a body is.
fn at_step(link: &Link, t: &Transform3D) -> bool {
    link.curr.position == t.position
        && (matches!(link.kind, LinkKind::Character(_)) || link.curr.rotation == t.rotation)
}

/// A kinematic body whose transform the game set further than this away, in
/// meters, is put there instead of moved.
const FARTHEST_MOVE: f32 = 2.0;

/// Gives a kinematic body the speed that takes it in one step to where the
/// game put it, and as far as its `own` velocity takes it from there: so it
/// carries and pushes. Gives where that is, or `None` if it is too far to be
/// a move.
fn start_move(body: &mut rp::RigidBody, to: Pose, own: Velocity3D, dt: f32) -> Option<Pose> {
    let from = *body.position();
    let turn = (to.rotation.normalize() * rot_from_rp(from.rotation).inverse()).normalize();
    // The short way round.
    let turn = if turn.w < 0.0 { -turn } else { turn };
    let axis = Vec3::new(turn.x, turn.y, turn.z);
    let angle = 2.0 * ponko_base::same_maths::atan2(axis.length(), turn.w);
    let far = to.position.distance(from_rp(from.translation));
    if !(dt > 0.0 && far <= FARTHEST_MOVE && angle <= std::f32::consts::FRAC_PI_2) {
        return None;
    }
    // Bodies move by their center of mass, and turn around it.
    let center = body.local_center_of_mass();
    let put = pose_to_rp(to.position, to.rotation);
    let reached = put.transform_point(center) + to_rp(own.linear * dt);
    let velocity = Velocity3D {
        linear: from_rp(reached - from.transform_point(center)) / dt,
        angular: axis.normalize_or_zero() * angle / dt + own.angular,
    };
    set_velocity(body, velocity);
    if own == Velocity3D::default() {
        return Some(to);
    }
    let rotation = Quat::from_scaled_axis(own.angular * dt) * to.rotation;
    let position = from_rp(reached) - rotation * from_rp(center);
    Some(Pose { position, rotation })
}

/// What a body is made from: a change to any of these is something the
/// step must apply.
type BodyChanged = ponko_ecs::Or<(
    ponko_ecs::Changed<Transform3D>,
    ponko_ecs::Changed<RigidBody3D>,
    ponko_ecs::Changed<Collider3D>,
    ponko_ecs::Changed<Velocity3D>,
    ponko_ecs::Changed<Character3D>,
    ponko_ecs::Changed<TerrainCollider>,
    ponko_ecs::Changed<Surface>,
)>;

/// Turns on change tracking for the components bodies are made from.
fn track_body_changes(world: &mut World) {
    world.track_changes::<Transform3D>();
    world.track_changes::<RigidBody3D>();
    world.track_changes::<Collider3D>();
    world.track_changes::<Velocity3D>();
    world.track_changes::<Character3D>();
    world.track_changes::<TerrainCollider>();
    world.track_changes::<Surface>();
    world.track_changes::<Disabled>();
}

/// New bodies in, your changes applied, gone ones out.
///
/// The first step (and the first after a world load or a restored state)
/// looks at every entity. After that, a step looks only at the entities
/// whose body components changed or were removed since the last one: a
/// large world's static colliders cost nothing while they stay put.
fn sync_into(physics: &mut Physics3D, world: &mut World) {
    let step = physics.step;
    let loads = crate::reflect::world_loads(world);
    if loads != physics.world_loads {
        physics.world_loads = loads;
        physics.forget_bodies();
        physics.changes_seen = None;
    }
    physics.sync_layers(world);
    physics.kin.sync(world);
    track_body_changes(world);
    let since = physics.changes_seen.filter(|&t| t >= world.history_start());
    // Ends this tick: what changes from here on (this step's own writes
    // included) is newer than what the next step will have seen.
    physics.changes_seen = Some(world.advance_change_tick());
    let mut touched = std::mem::take(&mut physics.touched);
    touched.clear();
    if let Some(since) = since {
        touched_since(world, since, &mut touched);
    } else {
        touched_of_all(physics, world, &mut touched);
    }
    // Gone ones out, then the others in or up to date, in index order, each
    // once: the same whether a step looks at every entity or only at what
    // changed. The solver goes by the order bodies came in, so a rollback,
    // which looks at every entity, would else end in another world.
    touched.sort_unstable_by_key(|e| e.to_bits());
    touched.dedup();
    for &e in &touched {
        if physics.links.get(e).is_some() && kind_of(world, e).is_none() {
            physics.remove(e.index());
        }
    }
    for &e in &touched {
        sync_entity(physics, world, e, step);
    }
    physics.touched = touched;
}

/// The entities whose body isn't what their components say, of all there are.
/// Most are: asking the world for each on its own would take far longer.
fn touched_of_all(physics: &mut Physics3D, world: &mut World, touched: &mut Vec<Entity>) {
    let step = physics.step;
    let links = &mut physics.links;
    let mut look = |e, t: &Transform3D, kind, velocity: Option<&Velocity3D>| match links.get_mut(e) {
        Some(link)
            if !link.off && link.kind == kind && at_step(link, t) && velocity.is_none_or(|v| *v == link.velocity) =>
        {
            link.seen = step;
        }
        _ => touched.push(e),
    };
    world
        .query::<(
            Entity,
            &Transform3D,
            &RigidBody3D,
            &Collider3D,
            Option<&Velocity3D>,
            Option<&Surface>,
        )>()
        .filter::<Without<Character3D>>()
        .for_each(|(e, t, rigid, shape, velocity, surface)| {
            look(e, t, LinkKind::body(*rigid, *shape, t.scale).made_of(surface), velocity);
        });
    world
        .query::<(Entity, &Transform3D, &Character3D)>()
        .for_each(|(e, t, c)| {
            look(e, t, LinkKind::Character(character::Capsule::of(c, t.scale)), None);
        });
    world
        .query::<(Entity, &Transform3D, &TerrainCollider, Option<&Surface>)>()
        .filter::<Without<RigidBody3D>>()
        .filter::<Without<Character3D>>()
        .for_each(|(e, t, terrain, surface)| {
            look(e, t, LinkKind::Terrain(*terrain, t.scale).made_of(surface), None);
        });
    // Despawned ones, ones that lost a physics component, and disabled ones,
    // which the queries skip.
    let rest = physics.links.iter().filter(|link| link.seen != step);
    touched.extend(rest.map(|link| link.entity));
}

/// The entities whose body components changed or were removed since then.
fn touched_since(world: &mut World, since: ponko_ecs::Tick, touched: &mut Vec<Entity>) {
    touched.extend_from_slice(world.removed_since::<Transform3D>(since));
    touched.extend_from_slice(world.removed_since::<RigidBody3D>(since));
    touched.extend_from_slice(world.removed_since::<Collider3D>(since));
    touched.extend_from_slice(world.removed_since::<Velocity3D>(since));
    touched.extend_from_slice(world.removed_since::<Character3D>(since));
    touched.extend_from_slice(world.removed_since::<TerrainCollider>(since));
    touched.extend_from_slice(world.removed_since::<Surface>(since));
    touched.extend_from_slice(world.removed_since::<Disabled>(since));
    // Only entities with a body component: a moved model without one is none
    // of the step's business.
    world
        .query::<Entity>()
        .filter::<ponko_ecs::With<RigidBody3D>>()
        .filter::<BodyChanged>()
        .since(since)
        .for_each(|e| touched.push(e));
    world
        .query::<Entity>()
        .filter::<ponko_ecs::With<Character3D>>()
        .filter::<Without<RigidBody3D>>()
        .filter::<BodyChanged>()
        .since(since)
        .for_each(|e| touched.push(e));
    world
        .query::<Entity>()
        .filter::<ponko_ecs::With<TerrainCollider>>()
        .filter::<Without<RigidBody3D>>()
        .filter::<Without<Character3D>>()
        .filter::<BodyChanged>()
        .since(since)
        .for_each(|e| touched.push(e));
    world
        .query::<Entity>()
        .filter::<ponko_ecs::Changed<Disabled>>()
        .include_disabled()
        .since(since)
        .for_each(|e| touched.push(e));
}

/// The body `e` has by its components, where, and its velocity component.
fn kind_of(world: &World, e: Entity) -> Option<(&Transform3D, LinkKind, Option<Velocity3D>)> {
    let t = world.get::<Transform3D>(e)?;
    if let Some(c) = world.get::<Character3D>(e) {
        return Some((t, LinkKind::Character(character::Capsule::of(c, t.scale)), None));
    }
    if let (Some(rigid), Some(shape)) = (world.get::<RigidBody3D>(e), world.get::<Collider3D>(e)) {
        let kind = LinkKind::body(*rigid, *shape, t.scale).made_of(world.get(e));
        return Some((t, kind, world.get::<Velocity3D>(e).copied()));
    }
    let terrain = world.get::<TerrainCollider>(e)?;
    let kind = LinkKind::Terrain(*terrain, t.scale).made_of(world.get(e));
    (world.get::<RigidBody3D>(e).is_none()).then_some((t, kind, None))
}

/// Brings one entity's body up to date with its components, or removes it
/// when it has none any more.
fn sync_entity(physics: &mut Physics3D, world: &World, e: Entity, step: u64) {
    match kind_of(world, e) {
        Some(_) if world.has::<Disabled>(e) => physics.switch_off(e, step),
        Some((t, kind, velocity)) => sync_one(physics, e, t, kind, velocity, step),
        None => {
            if physics.links.get_mut(e).is_some() {
                physics.remove(e.index());
            }
        }
    }
}

fn sync_one(
    physics: &mut Physics3D,
    e: Entity,
    t: &Transform3D,
    kind: LinkKind,
    velocity: Option<Velocity3D>,
    step: u64,
) {
    let Some(k) = physics.links.slot(e) else {
        // A recycled index: the old entity's body goes first.
        physics.remove(e.index());
        physics.insert_link(e, Pose::of(t), kind, velocity.unwrap_or_default());
        return;
    };
    let link = physics.links.at_mut(k);
    link.seen = step;
    if link.off {
        link.off = false;
        if let Some(body) = physics.world.bodies.get_mut(link.body) {
            body.set_enabled(true);
            body.wake_up(true);
        }
    }
    // Rare: a door that becomes dynamic, a resized collider, edited terrain.
    let changed = link.kind != kind;
    if changed && !physics.change_link(k, kind, velocity) {
        // Another sort of thing now: made again, where it was. A static
        // collider that was in stays in, so nothing standing on it falls
        // through.
        let link = *physics.links.at(k);
        physics.remove(e.index());
        physics.insert_link(e, Pose::of(t), kind, velocity.unwrap_or(link.velocity));
        if link.active
            && let Some(k) = physics.links.slot(e)
            && !physics.links.at(k).active
        {
            physics.set_active(k, true);
        }
        return;
    }
    let link = physics.links.at_mut(k);
    // `bodies.get_mut` marks a body as changed (rapier then redoes its
    // broad phase and wakes it), so only touch bodies you changed.
    let moved = !at_step(link, t);
    let moves = matches!(kind, LinkKind::Body(rigid, _) if rigid.kind == BodyKind::Kinematic);
    let own = velocity.unwrap_or(link.velocity);
    if moved
        && moves
        && let Some(body) = physics.world.bodies.get_mut(link.body)
        && let Some(to) = start_move(body, Pose::of(t), own, physics.world.integration_parameters.dt)
    {
        physics.moves.push((e, to));
        link.velocity = own;
    } else if moved && let Some(body) = physics.world.bodies.get_mut(link.body) {
        // A teleport isn't blended.
        link.curr = Pose::of(t);
        link.prev = link.curr;
        link.ahead = character::Ahead::default();
        let rotation = match kind {
            LinkKind::Body(..) | LinkKind::Terrain(..) => link.curr.rotation,
            LinkKind::Character(_) => Quat::IDENTITY,
        };
        body.set_position(pose_to_rp(link.curr.position, rotation), true);
        physics.fixed_changes += u64::from(!kind.moves());
    }
    if let Some(v) = velocity
        && link.velocity != v
        && let Some(body) = physics.world.bodies.get_mut(link.body)
    {
        let pushed = link.pushed;
        set_velocity(
            body,
            Velocity3D {
                linear: v.linear + pushed.linear,
                angular: v.angular + pushed.angular,
            },
        );
        link.velocity = v;
    }
    if (moved || changed) && !kind.moves() {
        // Ground that moved or has a new shape: where it lies, for collider
        // streaming.
        let (collider, pose) = (link.collider, link.curr);
        physics.links.at_mut(k).rect = physics.rect_of(collider, pose);
    }
}

impl Physics3D {
    /// The bodies of `moves` are exactly where they were told to be, and only
    /// have their own velocity left.
    fn end_moves(&mut self) {
        for &(e, to) in &self.moves {
            if let Some(link) = self.links.get(e)
                && let Some(body) = self.world.bodies.get_mut(link.body)
            {
                body.set_position(pose_to_rp(to.position, to.rotation), true);
                set_velocity(body, link.velocity);
            }
        }
    }
}

fn write_back(physics: &mut Physics3D, world: &mut World) {
    let n = physics.moving().len();
    for k in 0..n {
        let i = physics.moving[k] as usize;
        let link = physics.links.at_mut(i);
        if link.off {
            continue;
        }
        link.pushed = Velocity3D::default();
        let e = link.entity;
        let Some(body) = physics.world.bodies.get(link.body) else {
            continue;
        };
        // A sleeping body hasn't moved since it fell asleep: it only
        // needs its speed cleared, once. Checked before looking the
        // entity up, since most bodies in a big scene are asleep.
        if body.is_sleeping() {
            link.prev = link.curr;
            if let LinkKind::Body(..) = link.kind
                && link.velocity != Velocity3D::default()
                && world.get::<Transform3D>(e).is_some()
            {
                link.velocity = Velocity3D::default();
                if let Some(velocity) = world.get_mut::<Velocity3D>(e) {
                    *velocity = link.velocity;
                }
            }
            continue;
        }
        // Only entities that still have a transform (as the old query).
        if world.get::<Transform3D>(e).is_none() {
            continue;
        }
        link.prev = link.curr;
        link.curr.position = from_rp(body.translation());
        let moved_rotation = matches!(link.kind, LinkKind::Body(..)).then(|| rot_from_rp(*body.rotation()));
        if let Some(rotation) = moved_rotation {
            link.curr.rotation = rotation;
            let v = velocity_of(body);
            link.velocity = v;
            if let Some(velocity) = world.get_mut::<Velocity3D>(e) {
                *velocity = v;
            }
        }
        let Some(t) = world.get_mut::<Transform3D>(e) else {
            continue;
        };
        t.position = link.curr.position;
        if let Some(rotation) = moved_rotation {
            t.rotation = rotation;
        }
    }
    // To the bit what the game wrote, so that it finds what it put there.
    let mut moves = std::mem::take(&mut physics.moves);
    for (e, to) in moves.drain(..) {
        if let Some(link) = physics.links.get_mut(e)
            && let Some(t) = world.get_mut::<Transform3D>(e)
        {
            link.curr = to;
            (t.position, t.rotation) = (to.position, to.rotation);
        }
    }
    physics.moves = moves;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::FrameTiming;
    use glam::{Vec2, vec3};

    fn tick(ctx: &mut Ctx) {
        Drawn3D::undraw(&mut ctx.world);
        ctx.set_in_sim(true);
        step_physics3d(ctx);
        ctx.set_in_sim(false);
    }

    fn frame(ctx: &mut Ctx, alpha: f32) {
        ctx.begin_frame(FrameTiming {
            dt: 0.01,
            seconds: 0.01,
            fixed_steps: 0,
            alpha,
            game: 0.01,
        });
        Drawn3D::undraw(&mut ctx.world);
        interpolate_physics3d(ctx);
    }

    /// The rapier shape of `e`'s collider.
    fn rapier_shape(ctx: &Ctx, e: Entity) -> rp::SharedShape {
        let link = ctx.physics3d.links.get(e).expect("a linked entity");
        ctx.physics3d.world.colliders[link.collider].shared_shape().clone()
    }

    /// What changed since a step is there for the next one, whichever systems
    /// a game has: without it the step looks at every entity.
    #[test]
    fn the_world_keeps_what_changed_for_the_next_step() {
        let mut last = None;
        let looked = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = looked.clone();
        crate::game::Game::new("t", 1, 1)
            .physics3d(Vec3::ZERO)
            .add(crate::game::Phase::AfterPhysics, move |ctx: &mut Ctx| {
                let before = last.replace(ctx.physics3d.changes_seen().expect("a step has run"));
                if let Some(before) = before {
                    assert!(before >= ctx.world.history_start(), "the step's history is gone");
                    count.set(count.get() + 1);
                }
            })
            .run_headless(5);
        assert_eq!(looked.get(), 4);
    }

    #[test]
    fn colliders_of_one_mesh_at_one_scale_share_one_scaled_copy_while_they_use_it() {
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        let corners = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        let rock = ctx.physics3d.convex_hull(&corners).expect("a hull");
        let spawn = |ctx: &mut Ctx, x: f32, scale: Vec3| {
            let at = Transform3D::at(vec3(x, 0.0, 0.0));
            ctx.world
                .spawn((at, RigidBody3D::fixed(), Collider3D::scaled_mesh(rock, scale)))
        };
        let doubled: Vec<Entity> = (0..3)
            .map(|i| spawn(&mut ctx, i as f32 * 5.0, Vec3::splat(2.0)))
            .collect();
        let mirrored = spawn(&mut ctx, 20.0, vec3(-2.0, 2.0, 2.0));
        let plain = spawn(&mut ctx, 25.0, Vec3::ONE);
        tick(&mut ctx);
        let first = rapier_shape(&ctx, doubled[0]);
        for &e in &doubled[1..] {
            assert!(
                std::sync::Arc::ptr_eq(&rapier_shape(&ctx, e).0, &first.0),
                "one copy at one scale"
            );
        }
        assert!(!std::sync::Arc::ptr_eq(&rapier_shape(&ctx, mirrored).0, &first.0));
        let base = ctx.physics3d.mesh(rock).and_then(|s| s.shape.clone()).expect("live");
        assert!(
            std::sync::Arc::ptr_eq(&rapier_shape(&ctx, plain).0, &base.0),
            "scale one: the mesh itself"
        );
        let hull = first.as_convex_polyhedron().expect("a hull");
        let top = hull.points().iter().map(|p| p.y).fold(f32::MIN, f32::max);
        assert!((top - 2.0).abs() < 1e-5, "scaled by 2: {top}");
        let mirrored_shape = rapier_shape(&ctx, mirrored);
        let hull = mirrored_shape.as_convex_polyhedron().expect("a hull");
        let left = hull.points().iter().map(|p| p.x).fold(f32::MAX, f32::min);
        assert!((left + 2.0).abs() < 1e-5, "mirrored along X: {left}");
        assert_eq!(ctx.physics3d.live_count(), 1, "still one collision mesh");

        // Copies go with the last collider that uses them.
        for e in doubled.into_iter().chain([mirrored]) {
            ctx.world.despawn(e);
        }
        drop((first, mirrored_shape));
        tick(&mut ctx);
        assert!(
            ctx.physics3d
                .scaled_meshes
                .values()
                .all(|copy| copy.strong_count() == 0)
        );
    }

    #[test]
    fn frames_between_steps_draw_a_blend_and_steps_continue_from_the_physics_pose() {
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        let ball = ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::dynamic(),
            Collider3D::sphere(0.5),
            Velocity3D::linear(vec3(10.0, 0.0, 0.0)),
        ));
        tick(&mut ctx);
        tick(&mut ctx);
        let x = |ctx: &mut Ctx| ctx.world.get::<Transform3D>(ball).unwrap().position.x;
        assert!((x(&mut ctx) - 0.4).abs() < 1e-4, "two steps of 0.2 m");
        frame(&mut ctx, 0.5);
        assert!(
            (x(&mut ctx) - 0.3).abs() < 1e-4,
            "halfway between the last two: {}",
            x(&mut ctx)
        );
        frame(&mut ctx, 0.75);
        assert!((x(&mut ctx) - 0.35).abs() < 1e-4);
        // The blend isn't a teleport: the next step goes on from 0.4.
        tick(&mut ctx);
        assert!((x(&mut ctx) - 0.6).abs() < 1e-4, "{}", x(&mut ctx));
        // But your own change between steps is.
        ctx.world.get_mut::<Transform3D>(ball).unwrap().position = vec3(-5.0, 0.0, 0.0);
        frame(&mut ctx, 0.5);
        assert_eq!(x(&mut ctx), -5.0, "left alone by the blend");
        tick(&mut ctx);
        assert!((x(&mut ctx) + 4.8).abs() < 1e-4, "{}", x(&mut ctx));
    }

    #[test]
    fn neither_ticks_nor_saves_nor_snapshots_see_the_blend_of_a_frame() {
        use crate::reflect::WorldReflect;
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        ctx.world.reflect::<Transform3D>();
        let spinning = Velocity3D {
            linear: vec3(10.0, 0.0, 0.0),
            angular: vec3(0.0, 3.0, 0.0),
        };
        let ball = ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::dynamic(),
            Collider3D::sphere(0.5),
            spinning,
        ));
        let at = |ctx: &Ctx| *ctx.world.get::<Transform3D>(ball).unwrap();
        tick(&mut ctx);
        tick(&mut ctx);
        let (exact, save) = (at(&ctx), ctx.world.save());
        frame(&mut ctx, 0.25);
        assert!((at(&ctx).position.x - 0.25).abs() < 1e-4);
        assert_ne!(at(&ctx).rotation, exact.rotation);
        assert_eq!(ctx.world.save(), save, "a save has the step");
        let mut snapshot = ponko_ecs::WorldSnapshot::new();
        ctx.world.save_snapshot(&mut snapshot).unwrap();
        // What the first system of the next tick finds.
        Drawn3D::undraw(&mut ctx.world);
        assert_eq!(at(&ctx), exact);
        ctx.world.restore_snapshot(&snapshot).unwrap();
        Drawn3D::undraw(&mut ctx.world);
        assert_eq!(at(&ctx), exact, "a snapshot knows what was drawn");
    }

    /// A tank a frame system turns towards the mouse still moves smoothly,
    /// and is drawn turned the way it was set.
    #[test]
    fn a_body_the_game_turns_each_frame_keeps_its_smooth_motion() {
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        let tank = ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::dynamic(),
            Collider3D::sphere(0.5),
            Velocity3D::linear(vec3(10.0, 0.0, 0.0)),
        ));
        for step in 1..4 {
            tick(&mut ctx);
            for (i, alpha) in [0.25, 0.5, 0.75].into_iter().enumerate() {
                let aim = Quat::from_rotation_y((step * 3 + i) as f32 * 0.1);
                ctx.world.get_mut::<Transform3D>(tank).unwrap().rotation = aim;
                frame(&mut ctx, alpha);
                let t = *ctx.world.get::<Transform3D>(tank).unwrap();
                let x = 0.2 * (step as f32 - 1.0 + alpha);
                assert!((t.position.x - x).abs() < 1e-4, "{} at {x}", t.position.x);
                assert_eq!(t.rotation, aim);
            }
        }
    }

    #[test]
    fn a_blend_skips_entities_removed_since_the_step_and_the_next_step_drops_their_bodies() {
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        let spawn = |ctx: &mut Ctx, z: f32| {
            ctx.world.spawn((
                Transform3D::at(vec3(0.0, 0.0, z)),
                RigidBody3D::dynamic(),
                Collider3D::sphere(0.5),
                Velocity3D::linear(vec3(10.0, 0.0, 0.0)),
            ))
        };
        let (gone, kept) = (spawn(&mut ctx, 0.0), spawn(&mut ctx, 5.0));
        tick(&mut ctx);
        tick(&mut ctx);
        ctx.world.despawn(gone);
        frame(&mut ctx, 0.5);
        let x = ctx.world.get::<Transform3D>(kept).unwrap().position.x;
        assert!((x - 0.3).abs() < 1e-4, "the other body is still blended: {x}");
        assert_eq!(ctx.physics3d.body_count(), 2, "bodies leave on a step, not on a frame");
        tick(&mut ctx);
        assert_eq!(ctx.physics3d.body_count(), 1);
        frame(&mut ctx, 0.5);
        let x = ctx.world.get::<Transform3D>(kept).unwrap().position.x;
        assert!((x - 0.5).abs() < 1e-4, "{x}");
    }

    /// Drawn halfway between two steps, a body whose mass or height changes
    /// goes on from its stepped pose, and one made fixed rests there.
    #[test]
    fn a_changed_setting_leaves_a_moving_body_at_its_stepped_pose() {
        type Change = fn(&mut World, Entity);
        let mass: Change = |w, e| w.get_mut::<RigidBody3D>(e).unwrap().mass = Some(5.0);
        let crouch: Change = |w, e| w.get_mut::<Character3D>(e).unwrap().height = 1.0;
        let fix: Change = |w, e| w.get_mut::<RigidBody3D>(e).unwrap().kind = BodyKind::Fixed;
        for (change, walks, moves) in [(mass, false, 0.2), (crouch, true, 0.2), (fix, false, 0.0)] {
            let mut ctx = Ctx::new(0.02, Vec2::ZERO);
            start(&mut ctx, Vec3::ZERO);
            let speed = vec3(10.0, 0.0, 0.0);
            let e = if walks {
                let mut walker = Character3D::new(1.8, 0.3);
                walker.velocity = speed;
                ctx.world.spawn((Transform3D::default(), walker))
            } else {
                let body = (RigidBody3D::dynamic(), Collider3D::sphere(0.5));
                ctx.world
                    .spawn((Transform3D::default(), body.0, body.1, Velocity3D::linear(speed)))
            };
            tick(&mut ctx);
            tick(&mut ctx);
            let stepped = ctx.physics3d.position(e).unwrap().x;
            frame(&mut ctx, 0.5);
            change(&mut ctx.world, e);
            tick(&mut ctx);
            let x = ctx.world.get::<Transform3D>(e).unwrap().position.x;
            assert!((x - stepped - moves).abs() < 1e-3, "{x} after {stepped}");
        }
    }

    /// A turret on a tank and a lamp on the turret are drawn where the tank
    /// is drawn, and are back at their stepped place for the next step.
    #[test]
    fn what_hangs_off_a_body_is_drawn_with_its_blend() {
        use crate::hierarchy::WorldHierarchy;
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        let tank = ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::dynamic(),
            Collider3D::sphere(0.5),
            Velocity3D::linear(vec3(10.0, 0.0, 0.0)),
        ));
        let attach = |to| crate::attach::Attached3D::to(to).offset(Transform3D::at(Vec3::Y));
        let turret = ctx.world.spawn((Transform3D::default(), attach(tank)));
        let lamp = ctx.world.spawn((Transform3D::default(), attach(turret)));
        for _ in 0..3 {
            tick(&mut ctx);
            ctx.world.update_hierarchy();
        }
        let at = |ctx: &Ctx, e| ctx.world.get::<Transform3D>(e).unwrap().position;
        let stepped = at(&ctx, lamp);
        for alpha in [0.5, 0.25] {
            frame(&mut ctx, alpha);
            assert!(at(&ctx, tank).x < stepped.x - 0.05);
            assert_eq!(at(&ctx, turret) - at(&ctx, tank), Vec3::Y);
            assert_eq!(at(&ctx, lamp) - at(&ctx, tank), Vec3::Y * 2.0);
        }
        Drawn3D::undraw(&mut ctx.world);
        assert_eq!(at(&ctx, lamp), stepped);
    }

    /// A floor, a stack of boxes and a walking character.
    fn pile(world: &mut World) -> Vec<Entity> {
        let mut entities = vec![world.spawn((
            Transform3D::at(vec3(0.0, -0.5, 0.0)),
            RigidBody3D::fixed(),
            Collider3D::cuboid(vec3(20.0, 1.0, 20.0)),
        ))];
        for i in 0..27 {
            let at = vec3(
                (i % 3) as f32 * 0.6,
                0.5 + (i / 9) as f32 * 0.6,
                (i / 3 % 3) as f32 * 0.6,
            );
            entities.push(world.spawn((
                Transform3D::at(at),
                RigidBody3D::dynamic(),
                Collider3D::cuboid(Vec3::splat(0.5)),
            )));
        }
        entities.push(world.spawn((Transform3D::at(vec3(4.0, 1.0, 0.0)), Character3D::default())));
        entities
    }

    /// Every pose and velocity, bit for bit.
    fn fingerprint(world: &World, entities: &[Entity]) -> Vec<[u32; 10]> {
        entities
            .iter()
            .map(|&e| {
                let t = world.get::<Transform3D>(e).copied().unwrap_or_default();
                let v = world.get::<Velocity3D>(e).copied().unwrap_or_default();
                let (p, r, l) = (t.position, t.rotation, v.linear);
                [p.x, p.y, p.z, r.x, r.y, r.z, r.w, l.x, l.y, l.z].map(f32::to_bits)
            })
            .collect()
    }

    #[test]
    fn the_core_step_needs_only_its_inputs_and_matches_the_ctx_system() {
        const DT: f32 = 0.02;
        let gravity = vec3(0.0, -9.81, 0.0);
        // The core, on a bare world: no Ctx, window or device.
        let mut physics = Physics3D::new(gravity);
        let mut world = World::new();
        let mut events = Events::default();
        let bare = pile(&mut world);
        for _ in 0..100 {
            step(&mut physics, &mut world, &mut events, DT);
        }

        // The public system, through a Ctx.
        let mut ctx = Ctx::new(f64::from(DT), Vec2::ZERO);
        ctx.set_headless(true);
        start(&mut ctx, gravity);
        let wrapped = pile(&mut ctx.world);
        for _ in 0..100 {
            tick(&mut ctx);
        }

        assert_eq!(physics.step, 100);
        assert_eq!(fingerprint(&world, &bare), fingerprint(&ctx.world, &wrapped));
        let started = events.peek::<CollisionStarted>();
        assert!(!started.is_empty(), "the boxes land");
        assert_eq!(started, ctx.events.peek::<CollisionStarted>());
        assert_eq!(events.peek::<CollisionStopped>(), ctx.events.peek::<CollisionStopped>());
    }

    #[test]
    fn headless_runs_draw_the_stepped_pose() {
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        ctx.set_headless(true);
        start(&mut ctx, Vec3::ZERO);
        let ball = ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::dynamic(),
            Collider3D::sphere(0.5),
            Velocity3D::linear(vec3(10.0, 0.0, 0.0)),
        ));
        tick(&mut ctx);
        frame(&mut ctx, 0.5);
        assert!((ctx.world.get::<Transform3D>(ball).unwrap().position.x - 0.2).abs() < 1e-4);
    }

    /// Waves of short-lived bodies and characters among scenery that keeps
    /// growing, so entity indices climb: the links table follows the live
    /// physics entities, and every lookup still finds its own.
    #[test]
    fn links_table_stays_bounded_by_the_live_bodies_under_churn() {
        const LIVE: usize = 100;
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        start(&mut ctx, Vec3::ZERO);
        ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::fixed(),
            Collider3D::cuboid(Vec3::splat(1.0)),
        ));
        let (mut bodies, mut highest) = (Vec::new(), 0);
        for wave in 0..40 {
            for e in bodies.drain(..) {
                ctx.world.despawn(e);
            }
            for i in 0..LIVE {
                for _ in 0..20 {
                    ctx.world.spawn((Transform3D::default(),));
                }
                let at = vec3(i as f32 * 3.0, 5.0 + wave as f32, 0.0);
                let e = if i % 10 == 0 {
                    ctx.world.spawn((Transform3D::at(at), Character3D::new(1.8, 0.3)))
                } else {
                    let rigid = if i % 3 == 0 {
                        RigidBody3D::fixed()
                    } else {
                        RigidBody3D::dynamic()
                    };
                    ctx.world.spawn((Transform3D::at(at), rigid, Collider3D::sphere(0.5)))
                };
                highest = highest.max(e.index() as usize);
                bodies.push(e);
            }
            tick(&mut ctx);
            assert_eq!(ctx.physics3d.body_count(), LIVE + 1);
            for &e in &bodies {
                assert!(ctx.physics3d.link(e).is_some_and(|l| l.entity == e));
            }
        }
        let bytes = ctx.physics3d.links_heap_bytes();
        let per = size_of::<Link>() + size_of::<Entity>() + 9;
        let bound = (LIVE + 1) * 4 * per;
        assert!(bytes <= bound, "{bytes} bytes for {} bodies (bound {bound})", LIVE + 1);
        // Negative control: the old table held one slot per index up to the
        // highest one ever used.
        let old = (highest + 1) * size_of::<Option<Link>>();
        assert!(old > 10 * bytes, "old {old} vs {bytes} bytes");

        // Everything leaves: the table gives its memory back.
        for e in bodies.drain(..) {
            ctx.world.despawn(e);
        }
        tick(&mut ctx);
        assert_eq!(ctx.physics3d.body_count(), 1);
        // At most the small floor the table keeps (64 slots, its map rounded up).
        let left = ctx.physics3d.links_heap_bytes();
        assert!(left <= 2 * 64 * per, "{left} bytes");
    }
}
