//! 2D physics with rapier (feature `physics`): rigid bodies and colliders as
//! components, stepped inside the simulation clock.
//!
//! [`d2::Transform`](crate::d2::Transform) stays the source of truth: set it and the body teleports;
//! dynamic bodies write their new position back after every step.
//! Physics is opt-in per entity, so the million-entity paths (spatial grid,
//! flow fields) stay as fast as before.

#![deny(missing_docs)]

use std::f32::consts::TAU;
use std::sync::mpsc;

use rapier2d::prelude as rp;
use serde::{Deserialize, Serialize};

use crate::collision::{BodyKind, CollisionStarted, CollisionStopped};
use crate::collision::{CollisionGroups, CollisionLayer, CollisionLayers, Kin, Pair, Side, Surface, capsule_half_line};
use crate::d2::Transform as Transform2D;
use crate::hierarchy::{self, Disabled, Drawn};
use crate::physics_links::LinkTable;
use crate::{ctx::Ctx, events::Events};
use glam::Vec2;
use ponko_ecs::{Component, Entity, With, World};

mod character;
mod joints;
pub(crate) mod level;
mod nav;
mod one_way;
mod query;
mod state;
mod walls;
pub use character::{Character2D, Ground2D};
pub use joints::{Joint2D, JointAxis2D};
pub use query::{Penetration, PointHit, QueryFilter, RayHit};
pub use state::PhysicsState;

/// Makes an entity a physics body. It also needs a [`Collider`].
///
/// It requires a [`d2::Transform`](crate::d2::Transform) and a [`Velocity`]:
/// an entity that lacks them gets them (at the origin, at rest) when the body
/// arrives, so a spawn names only what differs.
///
/// ```
/// use ponko::prelude::*;
/// let crate_body = ponko::d2::RigidBody::dynamic();
/// let wall = ponko::d2::RigidBody::fixed();
/// assert_eq!(crate_body.gravity_scale, 1.0);
/// assert_eq!(wall.kind, ponko::collision::BodyKind::Fixed);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[component(requires(Transform2D, Velocity))]
#[serde(default)]
pub struct RigidBody {
    /// Dynamic, fixed or kinematic.
    pub kind: BodyKind,
    /// 1 normal, 0 floats, negative falls up.
    #[field(range = -1.0..=4.0)]
    pub gravity_scale: f32,
    /// Slows movement down over time (air drag); 0 none.
    #[field(range = 0.0..=10.0, unit = "1/s")]
    pub linear_damping: f32,
    /// Slows spinning down over time; 0 none.
    #[field(range = 0.0..=10.0, unit = "1/s")]
    pub angular_damping: f32,
    /// Never rotates (characters).
    pub lock_rotation: bool,
    /// Continuous collision detection: fast bodies (bullets) don't pass
    /// through thin walls. Costs a little more.
    pub ccd: bool,
    /// Its mass, instead of its collider's density × area (its inertia scales
    /// along). `None` (the default): from the density.
    #[field(range = 0.0..)]
    pub mass: Option<f32>,
    /// Its center of mass in its own frame (relative to its
    /// [`d2::Transform`](crate::d2::Transform) position), instead of its
    /// collider's center. `None` (the default): the collider's.
    #[field(unit = "px", handle = "point")]
    pub center_of_mass: Option<Vec2>,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self::dynamic()
    }
}

impl RigidBody {
    /// A body moved by gravity and collisions.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let crate_body = ponko::d2::RigidBody::dynamic();
    /// assert_eq!(crate_body.kind, BodyKind::Dynamic);
    /// assert_eq!(crate_body.gravity_scale, 1.0);
    /// ```
    #[must_use]
    pub const fn dynamic() -> Self {
        Self {
            kind: BodyKind::Dynamic,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            lock_rotation: false,
            ccd: false,
            mass: None,
            center_of_mass: None,
        }
    }
    /// A body that never moves.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let wall = ponko::d2::RigidBody::fixed();
    /// assert_eq!(wall.kind, BodyKind::Fixed);
    /// ```
    #[must_use]
    pub const fn fixed() -> Self {
        Self {
            kind: BodyKind::Fixed,
            ..Self::dynamic()
        }
    }
    /// A body only you move (platforms, lifts, doors), through its
    /// [`d2::Transform`](crate::d2::Transform) or its [`Velocity`]. It carries
    /// what stands on it: see [`BodyKind::Kinematic`].
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let platform = ponko::d2::RigidBody::kinematic();
    /// assert_eq!(platform.kind, BodyKind::Kinematic);
    /// ```
    #[must_use]
    pub const fn kinematic() -> Self {
        Self {
            kind: BodyKind::Kinematic,
            ..Self::dynamic()
        }
    }
    /// Weighing `mass`, whatever its collider's density. A 20 by 20 pixel
    /// body of the default density weighs 400.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let boat = ponko::d2::RigidBody::dynamic().mass(900.0).center_of_mass(vec2(0.0, 6.0));
    /// assert_eq!(boat.mass, Some(900.0));
    /// ```
    #[must_use]
    pub const fn mass(self, mass: f32) -> Self {
        Self {
            mass: Some(mass),
            ..self
        }
    }
    /// With its center of mass at `center`, in its own frame.
    #[must_use]
    pub const fn center_of_mass(self, center: Vec2) -> Self {
        Self {
            center_of_mass: Some(center),
            ..self
        }
    }
}

/// Most corners a [`Shape::Polygon`] can have.
pub(crate) const MAX_POLYGON_POINTS: usize = 8;

/// A collider's shape, in pixels, centered on the entity (plus
/// [`Collider::offset`]), turned and scaled with it.
#[derive(ponko_macros::Describe, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Shape {
    /// A circle.
    Circle {
        /// From the middle to the edge.
        #[field(range = 0.0..=500.0, unit = "px", handle = "radius")]
        radius: f32,
    },
    /// A rectangle `size` wide and high.
    Rect {
        /// Width and height.
        #[field(range = 0.0..=1000.0, unit = "px", handle = "box")]
        size: Vec2,
    },
    /// A vertical capsule, `height` tall from end to end. One less than
    /// twice the radius tall is a ball of that radius.
    Capsule {
        /// The whole height, from end to end.
        #[field(range = 0.0..=500.0, unit = "px")]
        height: f32,
        /// Radius of the round ends.
        #[field(range = 0.0..=500.0, unit = "px", handle = "radius")]
        radius: f32,
    },
    /// A convex polygon: the convex hull of its corners, in pixels around
    /// the entity's position. Make one with [`Collider::polygon`]; read the
    /// corners with [`Shape::points`].
    Polygon {
        /// The corners; only the first `count` are used.
        #[field(unit = "px", handle = "points")]
        points: [Vec2; MAX_POLYGON_POINTS],
        /// How many corners: 3 to 8 ([`MAX_POLYGON_POINTS`](Shape::MAX_POLYGON_POINTS)).
        #[field(range = 3.0..=8.0)]
        count: u8,
    },
}

impl Shape {
    /// Most corners a [`Shape::Polygon`] can have.
    ///
    /// ```
    /// assert_eq!(ponko::d2::Shape::MAX_POLYGON_POINTS, 8);
    /// ```
    pub const MAX_POLYGON_POINTS: usize = MAX_POLYGON_POINTS;

    /// A polygon's corners (empty for other shapes).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let wedge = ponko::d2::Collider::polygon(&[vec2(0.0, 0.0), vec2(40.0, 0.0), vec2(0.0, -20.0)]);
    /// assert_eq!(wedge.shape.points().len(), 3);
    /// assert!(ponko::d2::Collider::circle(5.0).shape.points().is_empty());
    /// ```
    #[must_use]
    pub fn points(&self) -> &[Vec2] {
        match self {
            Shape::Polygon { points, count } => &points[..usize::from(*count).min(MAX_POLYGON_POINTS)],
            _ => &[],
        }
    }
}

/// The solid shape of a body, and how it touches others. It requires a
/// [`RigidBody`]: an entity that gets a collider without one gets
/// [`RigidBody::fixed`] (a wall, a floor, a sensor that stays put), and with
/// it a [`d2::Transform`](crate::d2::Transform) and a [`Velocity`].
///
/// Give a body in the same spawn, or insert one, to make it move.
///
/// It is as large as its entity: the sizes here times the `scale` of the
/// [`d2::Transform`](crate::d2::Transform), so a picture and its collider
/// stay as large as each other. [`at_scale`](Self::at_scale) has the rule.
///
/// ```
/// use ponko::prelude::*;
/// let ball = ponko::d2::Collider::circle(8.0).restitution(0.9);
/// let trigger = ponko::d2::Collider::rect(vec2(64.0, 64.0)).sensor();
/// assert!(trigger.sensor);
/// assert_eq!(ball.restitution, 0.9);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[component(requires(RigidBody = RigidBody::fixed()))]
#[serde(default)]
pub struct Collider {
    /// Circle, rectangle, capsule or convex polygon.
    pub shape: Shape,
    /// Mass per square pixel (mass = density × area). Default 1.
    #[field(range = 0.0..=10.0)]
    pub density: f32,
    /// 0 ice, 1 rubber. Default 0.5.
    #[field(range = 0.0..=1.0)]
    pub friction: f32,
    /// Bounciness: 0 none, 1 keeps all its speed. Default 0.
    #[field(range = 0.0..=1.0)]
    pub restitution: f32,
    /// Detects overlaps (sends [`CollisionStarted`]) but doesn't push.
    pub sensor: bool,
    /// Where the shape sits relative to the entity's position.
    #[field(unit = "px", handle = "point")]
    pub offset: Vec2,
    /// What it is: the layer it is on. Which layers touch, the game says once
    /// with [`Game::collision_layers`](crate::game::Game::collision_layers).
    /// `"default"` if nothing says otherwise.
    pub layer: CollisionLayer,
    /// Solid only from the side this direction points to, in the entity's
    /// own frame ([`one_way`](Self::one_way)); from anywhere else bodies
    /// pass through. `None` (the default): solid all round.
    pub one_way: Option<Vec2>,
}

impl Default for Collider {
    /// A solid rectangle as large as the built-in `shape:square`. Fields a
    /// file leaves out are as here.
    fn default() -> Self {
        Self::rect(Vec2::splat(128.0))
    }
}

impl Collider {
    fn of(shape: Shape) -> Self {
        Self {
            shape,
            density: 1.0,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            offset: Vec2::ZERO,
            layer: CollisionLayer::default(),
            one_way: None,
        }
    }
    /// A circle.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let ball = ponko::d2::Collider::circle(8.0);
    /// assert_eq!(ball.shape, ponko::d2::Shape::Circle { radius: 8.0 });
    /// ```
    #[must_use]
    pub fn circle(radius: f32) -> Self {
        Self::of(Shape::Circle { radius })
    }
    /// A rectangle `size` wide and high.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let crate_shape = ponko::d2::Collider::rect(vec2(32.0, 16.0));
    /// assert_eq!(crate_shape.shape, ponko::d2::Shape::Rect { size: vec2(32.0, 16.0) });
    /// ```
    #[must_use]
    pub fn rect(size: Vec2) -> Self {
        Self::of(Shape::Rect { size })
    }
    /// A vertical capsule (good for characters), `height` tall from end to
    /// end, round ends included. One less than twice the radius tall is a
    /// ball of that radius.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let hero = ponko::d2::Collider::capsule(24.0, 8.0);
    /// assert_eq!(hero.shape, ponko::d2::Shape::Capsule { height: 24.0, radius: 8.0 });
    /// ```
    #[must_use]
    pub fn capsule(height: f32, radius: f32) -> Self {
        Self::of(Shape::Capsule { height, radius })
    }
    /// A convex polygon around the entity's position: the convex hull of
    /// `points` (3 to 8 of them, any order). Ramps, wedges, rocks, ships.
    /// For a concave shape, put convex pieces on separate bodies. Points
    /// that span no area (all in one place or on one line) make a collider
    /// that touches next to nothing, and an error in the log.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let ramp = ponko::d2::Collider::polygon(&[vec2(-50.0, 10.0), vec2(50.0, 10.0), vec2(50.0, -10.0)]);
    /// assert_eq!(ramp.shape.points().len(), 3);
    /// ```
    ///
    /// # Panics
    ///
    /// With fewer than 3 or more than [`MAX_POLYGON_POINTS`](Shape::MAX_POLYGON_POINTS) points, or a
    /// point that isn't finite.
    #[must_use]
    #[track_caller]
    pub fn polygon(points: &[Vec2]) -> Self {
        assert!(
            (3..=MAX_POLYGON_POINTS).contains(&points.len()),
            "Collider::polygon: 3 to {MAX_POLYGON_POINTS} points, got {}",
            points.len()
        );
        assert!(
            points.iter().all(|p| p.is_finite()),
            "Collider::polygon: points must be finite"
        );
        let mut corners = [Vec2::ZERO; MAX_POLYGON_POINTS];
        corners[..points.len()].copy_from_slice(points);
        Self::of(Shape::Polygon {
            points: corners,
            count: points.len() as u8,
        })
    }
    /// This collider as large as it is on an entity with this `scale`, which
    /// is what the physics uses. A side of a rectangle or a polygon takes the
    /// scale along it, and so does the offset. What can't be stretched takes
    /// the larger one: the radius of a circle. A capsule is as tall as the
    /// scale along Y and as wide as the one along X says. A negative scale
    /// mirrors.
    ///
    /// For a query with an entity's own shape
    /// ([`penetrations`](Physics::penetrations)).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::{Collider, Shape};
    /// let plank = Collider::rect(vec2(128.0, 128.0)).at_scale(vec2(3.0, 0.25));
    /// assert_eq!(plank.shape, Shape::Rect { size: vec2(384.0, 32.0) });
    /// let ball = Collider::circle(8.0).at_scale(vec2(1.0, 2.0));
    /// assert_eq!(ball.shape, Shape::Circle { radius: 16.0 });
    /// ```
    #[must_use]
    pub fn at_scale(self, scale: Vec2) -> Self {
        if scale == Vec2::ONE || !scale.is_finite() {
            return self;
        }
        let by = scale.abs();
        let shape = match self.shape {
            Shape::Circle { radius } => Shape::Circle {
                radius: radius * by.max_element(),
            },
            Shape::Rect { size } => Shape::Rect { size: size * by },
            Shape::Capsule { height, radius } => Shape::Capsule {
                height: height * by.y,
                radius: radius * by.x,
            },
            Shape::Polygon { points, count } => Shape::Polygon {
                points: points.map(|p| p * scale),
                count,
            },
        };
        Self {
            shape,
            offset: self.offset * scale,
            ..self
        }
    }
    /// With this density.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let lead = ponko::d2::Collider::circle(8.0).density(11.0);
    /// assert_eq!(lead.density, 11.0);
    /// ```
    #[must_use]
    pub fn density(self, density: f32) -> Self {
        Self { density, ..self }
    }
    /// With this friction.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let ice = ponko::d2::Collider::rect(vec2(64.0, 8.0)).friction(0.02);
    /// assert_eq!(ice.friction, 0.02);
    /// ```
    #[must_use]
    pub fn friction(self, friction: f32) -> Self {
        Self { friction, ..self }
    }
    /// With this bounciness.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let rubber = ponko::d2::Collider::circle(8.0).restitution(0.9);
    /// assert_eq!(rubber.restitution, 0.9);
    /// ```
    #[must_use]
    pub fn restitution(self, restitution: f32) -> Self {
        Self { restitution, ..self }
    }
    /// As a sensor: reports overlaps, doesn't collide.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let trigger = ponko::d2::Collider::rect(vec2(64.0, 64.0)).sensor();
    /// assert!(trigger.sensor);
    /// ```
    #[must_use]
    pub fn sensor(self) -> Self {
        Self { sensor: true, ..self }
    }
    /// Shifted from the entity's position.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let head = ponko::d2::Collider::circle(4.0).offset(vec2(0.0, -12.0));
    /// assert_eq!(head.offset, vec2(0.0, -12.0));
    /// ```
    #[must_use]
    pub fn offset(self, offset: Vec2) -> Self {
        Self { offset, ..self }
    }
    /// On the layer with this name: it touches the colliders on the layers
    /// [`Game::collision_layers`](crate::game::Game::collision_layers) lets
    /// it, and queries look for it by the name.
    ///
    /// ```
    /// use ponko::d2::Collider;
    /// let shot = Collider::circle(4.0).layer("bullet");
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
    /// Solid only from the side `up` points to (y is down, so
    /// `Vec2::NEG_Y` is a floor): a platform you jump up through and then
    /// stand on. A body that is partly inside keeps passing until it is out.
    /// The direction turns with the entity; a zero one is solid all round.
    ///
    /// [`Physics::drop_through`] lets a body fall down through it again.
    /// Queries (rays, casts, overlaps) see it from every side.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let ledge = ponko::d2::Collider::rect(vec2(96.0, 8.0)).one_way(Vec2::NEG_Y);
    /// assert_eq!(ledge.one_way, Some(Vec2::NEG_Y));
    /// ```
    #[must_use]
    pub fn one_way(self, up: Vec2) -> Self {
        Self {
            one_way: Some(up),
            ..self
        }
    }
}

/// A body's speed, in pixels and radians per second. Read it after a step;
/// write it to set the speed (a jump, a thrown crate, a moving platform).
///
/// ```
/// use ponko::prelude::*;
/// let v = ponko::d2::Velocity::linear(vec2(0.0, -300.0)); // a jump, y is down
/// assert_eq!(v.angular, 0.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
#[repr(C)] // C sees it as PonkoVelocity.
pub struct Velocity {
    /// Pixels per second.
    #[field(unit = "px/s")]
    pub linear: Vec2,
    /// Radians per second, clockwise on screen.
    #[field(unit = "rad/s")]
    pub angular: f32,
}

impl Velocity {
    /// Moving at `linear`, not spinning.
    #[must_use]
    pub const fn linear(linear: Vec2) -> Self {
        Self { linear, angular: 0.0 }
    }
}

/// What the world last knew of one body, to notice your changes.
#[derive(Clone, Copy)]
struct Link {
    body: rp::RigidBodyHandle,
    /// Its (one) collider.
    collider: rp::ColliderHandle,
    rigid: RigidBody,
    /// As large as its entity's scale makes it.
    shape: Collider,
    /// A [`Character2D`] moves it.
    character: bool,
    transform: Transform2D,
    /// The position and rotation after the step before the last one:
    /// frames draw between it and `transform`.
    prev: (Vec2, f32),
    velocity: Velocity,
    /// The speed impulses gave the body since the last step: added to a
    /// [`Velocity`] written in the same tick, so both count.
    pushed: Velocity,
    /// Its entity is disabled: the body keeps its place and speed, out of
    /// the simulation.
    off: bool,
    seen: u64,
}

/// The physics world: `ctx.physics`. Add it to a game with
/// [`Game::physics`](crate::game::Game::physics); then entities with
/// [`RigidBody`], [`Collider`] and [`d2::Transform`](crate::d2::Transform) are simulated.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::{Collider, QueryFilter, RigidBody, Transform};
///
/// Game::new("ray", 1, 1).physics(vec2(0.0, 900.0)).run_headless_with(1, |ctx| {
///     let wall = (Transform::at(vec2(100.0, 0.0)), RigidBody::fixed(), Collider::rect(vec2(20.0, 20.0)));
///     ctx.world.spawn(wall);
/// });
///
/// // What the crab sees, 500 pixels to the right:
/// fn look(ctx: &mut Ctx) {
///     if let Some(hit) = ctx.physics.cast_ray(Vec2::ZERO, Vec2::X, 500.0, QueryFilter::default()) {
///         println!("{:?}, {} away", hit.entity, hit.distance);
///     }
/// }
/// ```
///
/// It also answers questions about the world as of the last step: rays
/// ([`cast_ray`](Self::cast_ray), [`cast_ray_all`](Self::cast_ray_all)),
/// swept shapes ([`cast_circle`](Self::cast_circle), [`cast_box`](Self::cast_box),
/// [`cast_capsule`](Self::cast_capsule)), overlaps ([`overlap_point`](Self::overlap_point),
/// [`overlap_circle`](Self::overlap_circle), [`overlap_box`](Self::overlap_box),
/// [`overlap_capsule`](Self::overlap_capsule)), the nearest collider
/// ([`closest_point`](Self::closest_point)) and how deep a shape sinks in
/// ([`penetrations`](Self::penetrations)).
///
/// # Query rules
///
/// The 2D and 3D queries follow the same rules:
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
///   ordered by entity id ([`Entity::to_bits`], lowest first). Overlap lists
///   come in no particular order. A single-hit query with two hits at
///   exactly the same distance returns either one.
/// - **Sizes.** A radius or size below `f32::EPSILON` (or NaN) counts as
///   that tiny shape.
/// - **Filter.** Every query takes a [`QueryFilter`]: solid colliders on
///   every layer by default, no sensors. `.exclude(e)` looks through one
///   entity, `.layers(["wall"])` sees only what is on these layers,
///   `.with_sensors()` sees sensors too.
/// - **Timing.** Queries see the world as the last physics step left it: a
///   body spawned or moved this tick is seen after the next step.
pub struct Physics {
    world: rp::PhysicsWorld,
    /// By entity, packed: its memory follows the live bodies, not the
    /// highest entity index ever used.
    links: LinkTable<Link>,
    joints: Vec<joints::Link>,
    /// Entity indices to remove, sorted (reused).
    gone: Vec<u32>,
    /// The kinematic bodies whose transform the game set, and where they are
    /// after this step (reused; empty between steps).
    moves: Vec<(Entity, Vec2, f32)>,
    /// The colliders this step took out and whose they were: rapier reports
    /// the collisions they end during the step, by collider. Empty between
    /// steps.
    dropped: Vec<(rp::ColliderHandle, Entity)>,
    /// The bodies on their way down through a one-way collider.
    dropping: Vec<one_way::Dropping>,
    /// What characters shove this step (reused; empty between steps).
    pushes: Vec<character::Push>,
    /// The game's table as of the last step.
    layers: CollisionLayers,
    gravity: Vec2,
    /// Goes up whenever a fixed collider comes, goes or changes.
    fixed_changes: u64,
    step: u64,
    /// From `pause`: the built-in step does nothing while set.
    paused: bool,
    /// Paused since the last step: bodies are drawn where it left them until
    /// the next, also in the frames between `resume` and that step.
    rested: bool,
    /// The world's load count when `links` were made (see `forget_bodies`).
    world_loads: u64,
    kin: Kin,
    collisions: mpsc::Receiver<rp::CollisionEvent>,
    collector: rp::ChannelEventCollector,
    _forces: mpsc::Receiver<rp::ContactForceEvent>,
    _tears: mpsc::Receiver<rp::SoftBodyTearEvent>,
}

impl Default for Physics {
    fn default() -> Self {
        Self::new(Vec2::ZERO)
    }
}

fn groups_to_rp(groups: CollisionGroups) -> rp::InteractionGroups {
    rp::InteractionGroups::new(
        rp::Group::from_bits_retain(groups.memberships),
        rp::Group::from_bits_retain(groups.filter),
        rp::InteractionTestMode::And,
    )
}

fn to_rp(v: Vec2) -> rp::Vector {
    rp::Vector::new(v.x, v.y)
}
fn from_rp(v: rp::Vector) -> Vec2 {
    Vec2::new(v.x, v.y)
}

impl Physics {
    /// Physics pulling everything by `gravity` (pixels/s²; y is down, so
    /// `vec2(0.0, 980.0)` falls).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let physics = ponko::d2::Physics::new(vec2(0.0, 980.0));
    /// assert_eq!(physics.gravity(), vec2(0.0, 980.0));
    /// assert_eq!(physics.body_count(), 0);
    /// ```
    #[must_use]
    pub fn new(gravity: Vec2) -> Self {
        let (collision_tx, collisions) = mpsc::channel();
        let (force_tx, forces) = mpsc::channel();
        let (tear_tx, tears) = mpsc::channel();
        let mut world = rp::PhysicsWorld::new();
        // Objects are tens of pixels, not about a meter: tells rapier's
        // tolerances what "small" means.
        world.integration_parameters.length_unit = 50.0;
        Self {
            world,
            links: LinkTable::default(),
            joints: Vec::new(),
            gone: Vec::new(),
            moves: Vec::new(),
            dropped: Vec::new(),
            dropping: Vec::new(),
            pushes: Vec::new(),
            layers: CollisionLayers::default(),
            gravity,
            fixed_changes: 0,
            step: 0,
            paused: false,
            rested: false,
            world_loads: 0,
            kin: Kin::default(),
            collisions,
            collector: rp::ChannelEventCollector::new(collision_tx, force_tx, tear_tx),
            _forces: forces,
            _tears: tears,
        }
    }

    /// The pull on every dynamic body.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let physics = ponko::d2::Physics::new(Vec2::ZERO);
    /// assert_eq!(physics.gravity(), Vec2::ZERO);
    /// ```
    pub fn gravity(&self) -> Vec2 {
        self.gravity
    }
    /// Changes the pull on every dynamic body.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d2::Physics::new(Vec2::ZERO);
    /// physics.set_gravity(vec2(0.0, 500.0)); // the moon
    /// assert_eq!(physics.gravity().y, 500.0);
    /// ```
    pub fn set_gravity(&mut self, gravity: Vec2) {
        self.gravity = gravity;
    }

    /// Holds the physics step until [`resume`](Self::resume), while every
    /// other simulation system keeps running: a pause screen whose own sim
    /// systems read the "resume" press. Unlike
    /// [`Time::pause`](crate::time::Time::pause), the tick counter goes on.
    ///
    /// While paused, [`step_physics`] does nothing: bodies keep their
    /// [`d2::Transform`](crate::d2::Transform) and [`Velocity`], no [`CollisionStarted`] or
    /// [`CollisionStopped`] events are sent, and ray and overlap queries
    /// see the bodies where the last step left them. Bodies spawned,
    /// changed or despawned meanwhile are picked up by the first step
    /// after the pause. Headless runs honour it like windowed ones. The
    /// flag belongs to this service, not the world: saves don't keep it and
    /// loading one doesn't clear it.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// fn pause_menu(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::Escape) {
    ///         if ctx.physics.is_paused() {
    ///             ctx.physics.resume();
    ///         } else {
    ///             ctx.physics.pause();
    ///         }
    ///     }
    /// }
    ///
    /// let game = Game::new("Pause", 800, 600)
    ///     .physics(vec2(0.0, 980.0))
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
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut physics = ponko::d2::Physics::default();
    /// assert!(!physics.is_paused());
    /// physics.pause();
    /// assert!(physics.is_paused());
    /// ```
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// How many bodies are simulated.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Bodies(usize);
    /// fn count(ctx: &mut Ctx) {
    ///     let n = ctx.physics.body_count();
    ///     ctx.world.insert_resource(Bodies(n));
    /// }
    /// let world = Game::new("t", 1, 1).physics(Vec2::ZERO).sim_system(count).run_headless_with(3, |ctx| {
    ///     ctx.world.spawn((ponko::d2::Transform::default(), ponko::d2::RigidBody::dynamic(), ponko::d2::Collider::circle(5.0)));
    /// });
    /// assert_eq!(world.resource::<Bodies>().0, 1);
    /// ```
    pub fn body_count(&self) -> usize {
        self.world.bodies.len()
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

    /// Pushes a dynamic body once (an explosion, a kick), in mass ×
    /// pixels/s. Returns false if nothing was pushed: `e` isn't a physics
    /// body (yet: bodies join at the next physics step), or is a fixed or
    /// kinematic one, which nothing pushes.
    ///
    /// A push and a [`Velocity`] written in the same tick both count, in
    /// either order: the body gets the speed you wrote plus the push.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Ball(Entity);
    /// struct Kicked(bool);
    /// fn kick(ctx: &mut Ctx) {
    ///     let ball = ctx.world.resource::<Ball>().0;
    ///     let kicked = ctx.physics.apply_impulse(ball, vec2(500.0, 0.0));
    ///     ctx.world.insert_resource(Kicked(kicked));
    /// }
    /// let world = Game::new("t", 1, 1).physics(Vec2::ZERO).sim_system(kick).run_headless_with(3, |ctx| {
    ///     let ball = ctx.world.spawn((ponko::d2::Transform::default(), ponko::d2::RigidBody::dynamic(), ponko::d2::Collider::circle(5.0)));
    ///     ctx.world.insert_resource(Ball(ball));
    /// });
    /// assert!(world.resource::<Kicked>().0);
    /// ```
    pub fn apply_impulse(&mut self, e: Entity, impulse: Vec2) -> bool {
        self.push(e, |body| body.apply_impulse(to_rp(impulse), true))
    }

    /// Pushes a dynamic body once at a point in the world (a bullet's hit, a
    /// kick at the edge of a crate), so it spins too. Otherwise as
    /// [`apply_impulse`](Self::apply_impulse).
    pub fn apply_impulse_at(&mut self, e: Entity, impulse: Vec2, point: Vec2) -> bool {
        self.push(e, |body| {
            body.apply_impulse_at_point(to_rp(impulse), to_rp(point), true)
        })
    }

    /// Pushes `e`'s body with `impulse` if it is a dynamic one, and notes the
    /// speed that gave it.
    fn push(&mut self, e: Entity, impulse: impl FnOnce(&mut rp::RigidBody)) -> bool {
        let Some(link) = self.links.get_mut(e).filter(|l| l.rigid.kind == BodyKind::Dynamic) else {
            return false;
        };
        let Some(body) = self.world.bodies.get_mut(link.body) else {
            return false;
        };
        let (linear, angular) = (body.linvel(), body.angvel());
        impulse(body);
        link.pushed.linear += from_rp(body.linvel() - linear);
        link.pushed.angular += body.angvel() - angular;
        true
    }

    /// How fast a body's point at `point` (in the world) moves, as of the
    /// last physics step: its velocity plus its spin around its center of
    /// mass. `None` if `e` isn't a physics body.
    pub fn velocity_at(&self, e: Entity, point: Vec2) -> Option<Vec2> {
        let body = self.world.bodies.get(self.links.get(e)?.body)?;
        Some(from_rp(body.velocity_at_point(to_rp(point))))
    }

    /// The world-space box around `e`'s collider, as of the last step.
    pub(crate) fn box_of(&self, e: Entity) -> Option<(Vec2, Vec2)> {
        let aabb = self.world.colliders.get(self.links.get(e)?.collider)?.compute_aabb();
        Some((from_rp(aabb.mins), from_rp(aabb.maxs)))
    }

    /// The mass of a body (from its collider's density and area, or
    /// [`RigidBody::mass`]).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Ball(Entity);
    /// struct Weight(Option<f32>);
    /// fn weigh(ctx: &mut Ctx) {
    ///     let ball = ctx.world.resource::<Ball>().0;
    ///     let mass = ctx.physics.mass(ball);
    ///     ctx.world.insert_resource(Weight(mass));
    /// }
    /// let world = Game::new("t", 1, 1).physics(Vec2::ZERO).sim_system(weigh).run_headless_with(3, |ctx| {
    ///     let ball = ctx.world.spawn((ponko::d2::Transform::default(), ponko::d2::RigidBody::dynamic(), ponko::d2::Collider::circle(5.0)));
    ///     ctx.world.insert_resource(Ball(ball));
    /// });
    /// assert!(world.resource::<Weight>().0.unwrap() > 0.0);
    /// ```
    pub fn mass(&self, e: Entity) -> Option<f32> {
        let link = self.link(e)?;
        self.world.bodies.get(link.body).map(|b| b.mass())
    }

    fn link(&self, e: Entity) -> Option<&Link> {
        self.links.get(e)
    }

    /// How often the world has stepped.
    pub(crate) fn steps(&self) -> u64 {
        self.step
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
        let distance = rapier2d::parry::query::distance(ca.position(), ca.shape(), cb.position(), cb.shape());
        Some(Pair {
            sides: [self.side(one, ca), self.side(two, cb)],
            distance: distance.map_or(0.0, |d| d.distance),
            touching: contact.is_some_and(|pair| pair.has_any_active_contact())
                || narrow.intersection_pair(one.collider, two.collider) == Some(true),
        })
    }

    fn side(&self, link: &Link, collider: &rp::Collider) -> Side {
        let (kind, character, layer) = (link.rigid.kind, link.character, link.shape.layer);
        let size = from_rp(collider.compute_aabb().extents());
        let body = self.world.bodies.get(link.body);
        let groups = collider.collision_groups();
        Side {
            kind,
            character,
            sensor: collider.is_sensor(),
            one_way: link.shape.one_way.is_some(),
            ccd: body.is_some_and(|b| b.is_ccd_enabled()),
            layer,
            groups: CollisionGroups::new(groups.memberships.bits(), groups.filter.bits()),
            empty: size.max_element() < 1e-4,
            streamed_out: false,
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
            let groups = groups_to_rp(self.layers.groups(link.shape.layer));
            if let Some(collider) = self.world.colliders.get_mut(link.collider)
                && collider.collision_groups() != groups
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

    fn insert(
        &mut self,
        e: Entity,
        t: &Transform2D,
        rigid: RigidBody,
        shape: Collider,
        character: bool,
        velocity: Velocity,
    ) {
        self.fixed_changes += u64::from(rigid.kind == BodyKind::Fixed);
        let body = self.world.insert_body(body_of(t, rigid, velocity));
        let groups = self.layers.groups(shape.layer);
        let mut collider = collider_of(shape, groups, character, e);
        set_mass(&mut collider, rigid);
        let collider = self.world.insert_collider(collider, Some(body));
        // Any link with `e`'s index was taken out (its body removed) first.
        self.links.insert(
            e,
            Link {
                body,
                collider,
                rigid,
                shape,
                character,
                transform: *t,
                prev: (t.position, t.rotation),
                velocity,
                pushed: Velocity::default(),
                off: false,
                seen: self.step,
            },
        );
    }

    /// Takes the body of a removed link out.
    fn drop_body(&mut self, link: &Link) {
        self.fixed_changes += u64::from(link.rigid.kind == BodyKind::Fixed);
        if let Some(e) = self.entity_of(link.collider) {
            self.dropped.push((link.collider, e));
        }
        self.world.remove_body(link.body);
    }

    /// Removes the links `pick` accepts, and their bodies, in entity-index
    /// order so runs stay deterministic.
    fn remove_where(&mut self, pick: impl FnMut(&Link) -> bool) {
        let mut gone = std::mem::take(&mut self.gone);
        self.links.sorted_indices(&mut gone, pick);
        for &index in &gone {
            if let Some(link) = self.links.remove_index(index) {
                self.drop_body(&link);
            }
        }
        self.gone = gone;
    }

    /// Bytes the links table holds on the heap.
    #[cfg(test)]
    pub(crate) fn links_heap_bytes(&self) -> usize {
        self.links.heap_bytes()
    }

    /// Removes every body, keeping gravity and the step count: the world's
    /// entities were replaced (a scene or save was loaded), so ids may now
    /// name different entities and nothing of the old bodies (speed, sleep,
    /// contacts) may carry over. The next step builds bodies afresh from
    /// the components; until then queries find nothing.
    pub(crate) fn forget_bodies(&mut self) {
        self.remove_where(|_| true);
        self.joints.clear();
        // Their ids mean nothing now: nobody hears of the collisions they were in.
        self.dropped.clear();
        self.dropping.clear();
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
}

/// The body's own mass and center of mass, if it has them, on its collider
/// (a collider's mass properties are in its own frame, shifted by its offset).
/// Returns whether it has any. The collider isn't in the physics world yet.
fn set_mass(collider: &mut rp::Collider, rigid: RigidBody) -> bool {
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
            props = rp::MassProperties::new(props.local_com, mass, mass * 0.1);
        }
    }
    if let Some(center) = center {
        props.local_com = to_rp(center) - collider.position().translation;
    }
    collider.set_mass_properties(props);
    true
}

fn body_of(t: &Transform2D, rigid: RigidBody, velocity: Velocity) -> rp::RigidBody {
    let mut body = rp::RigidBodyBuilder::new(body_type(rigid.kind))
        .pose(rp::Pose::new(to_rp(t.position), t.rotation))
        .linvel(to_rp(velocity.linear))
        .angvel(velocity.angular)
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

/// Gives a new or a simulated body the settings of `rigid`.
fn set_body(body: &mut rp::RigidBody, rigid: RigidBody) {
    body.set_body_type(body_type(rigid.kind), true);
    body.set_gravity_scale(rigid.gravity_scale, true);
    body.set_linear_damping(rigid.linear_damping);
    body.set_angular_damping(rigid.angular_damping);
    body.enable_ccd(rigid.ccd);
    body.lock_rotations(rigid.lock_rotation, true);
}

/// Gives a simulated collider the settings of `new`, which isn't in the
/// physics world. It stays the same collider, so what touches it goes on
/// touching it.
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
    collider.set_active_hooks(new.active_hooks());
    // Has the broad phase look around again too, for the pairs a sensor
    // meets and a solid collider doesn't.
    collider.set_translation_wrt_parent(new.translation());
}

fn velocity_of(body: &rp::RigidBody) -> Velocity {
    Velocity {
        linear: from_rp(body.linvel()),
        angular: body.angvel(),
    }
}

fn set_velocity(body: &mut rp::RigidBody, v: Velocity) {
    body.set_linvel(to_rp(v.linear), true);
    body.set_angvel(v.angular, true);
}

/// Whether a polygon's corners can have a hull. A scene, prefab or save can
/// hold any corners, and rapier asserts that they are finite and not all in
/// one place. (Corners on one line pass; rapier's hull is `None` then.)
fn has_hull(corners: &[Vec2]) -> bool {
    /// Far past any game's pixels, and small enough to square.
    const FAR: f32 = 1e9;
    const TINY: f32 = 1e-3;
    if corners.len() < 3 || !corners.iter().all(|p| p.is_finite() && p.abs().max_element() <= FAR) {
        return false;
    }
    let min = corners.iter().fold(Vec2::MAX, |a, &p| a.min(p));
    let max = corners.iter().fold(Vec2::MIN, |a, &p| a.max(p));
    (max - min).max_element() >= TINY
}

fn collider_of(c: Collider, groups: CollisionGroups, character: bool, e: Entity) -> rp::Collider {
    let builder = match c.shape {
        Shape::Circle { radius } => rp::ColliderBuilder::ball(radius.max(f32::EPSILON)),
        Shape::Rect { size } => {
            rp::ColliderBuilder::cuboid((size.x * 0.5).max(f32::EPSILON), (size.y * 0.5).max(f32::EPSILON))
        }
        Shape::Capsule { height, radius } => {
            rp::ColliderBuilder::capsule_y(capsule_half_line(height, radius), radius.max(f32::EPSILON))
        }
        Shape::Polygon { .. } => {
            // No area: a sliver of a ball instead.
            let corners = c.shape.points();
            let hull = has_hull(corners).then(|| {
                let points: Vec<rp::Vector> = corners.iter().map(|&p| to_rp(p)).collect();
                rp::ColliderBuilder::convex_hull(&points)
            });
            hull.flatten().unwrap_or_else(|| {
                ponko_base::say!(
                    Warn,
                    "the polygon collider of entity {e:?} has no area, so it hardly touches anything; \
                     give it 3 to {MAX_POLYGON_POINTS} finite corners that aren't on one line"
                );
                rp::ColliderBuilder::ball(f32::EPSILON)
            })
        }
    };
    // Only contacts with a one-way collider ask the hook.
    let hooks = if one_way::side(&c).is_some() {
        rp::ActiveHooks::MODIFY_SOLVER_CONTACTS | rp::ActiveHooks::FILTER_CONTACT_PAIRS
    } else {
        rp::ActiveHooks::empty()
    };
    let mut types = rp::ActiveCollisionTypes::default();
    if c.sensor || character {
        // rapier leaves out pairs without a dynamic body: let a hero moved
        // as a kinematic body pick up coins and open doors.
        types |= rp::ActiveCollisionTypes::KINEMATIC_FIXED | rp::ActiveCollisionTypes::KINEMATIC_KINEMATIC;
    }
    builder
        .active_hooks(hooks)
        .density(c.density)
        .friction(c.friction)
        .restitution(c.restitution)
        .sensor(c.sensor)
        .translation(to_rp(c.offset))
        .collision_groups(groups_to_rp(groups))
        .active_collision_types(types)
        .active_events(rp::ActiveEvents::COLLISION_EVENTS)
        .user_data(u128::from(e.to_bits()))
        .build()
}

/// Makes the components visible to the inspector, saves and agents, also in
/// a game that doesn't turn physics on: its levels load all the same.
pub(crate) fn reflect(world: &mut World) {
    use crate::reflect::WorldReflect;
    world.reflect::<RigidBody>();
    world.reflect::<Collider>();
    world.reflect::<Surface>();
    world.reflect::<Velocity>();
    world.reflect::<Character2D>();
    world.reflect::<Joint2D>();
}

/// Sets up `ctx.physics` for a game that uses physics.
pub(crate) fn start(ctx: &mut Ctx, gravity: Vec2) {
    ctx.physics = Physics::new(gravity);
    ctx.physics.sync_layers(&ctx.world);
    Drawn2D::install(&mut ctx.world);
}

/// Says so, once, if the level just loaded from `path` has 2D bodies and nothing
/// moves them: the game never called [`Game::physics`](crate::game::Game::physics).
pub(crate) fn warn_if_off(ctx: &mut Ctx, path: &str) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if ctx.world.get_resource::<Drawn2D>().is_none() && !ctx.world.query::<&RigidBody>().is_empty() {
        SAID.call_once(|| {
            ponko_base::say!(
                Warn,
                "warning: {path} has 2D bodies, but the game doesn't turn physics on, so they stay where they \
                 are: add `.physics(vec2(0.0, 980.0))` after `Game::new(..)`"
            )
        });
    }
}

/// Steps the physics world one simulation tick: picks up new, changed and
/// removed bodies, simulates, writes positions and velocities back, and
/// sends [`CollisionStarted`] / [`CollisionStopped`] events. Added by
/// [`Game::physics`](crate::game::Game::physics); remove or reorder it like any
/// other system. Does nothing while
/// [`ctx.physics.pause()`](Physics::pause) holds it.
pub fn step_physics(ctx: &mut Ctx) {
    ctx.physics.rested = ctx.physics.paused;
    if ctx.physics.paused {
        return;
    }
    let dt = ctx.time.dt();
    step(&mut ctx.physics, &mut ctx.world, &mut ctx.events, dt);
}

/// What [`step_physics`] uses, as a declaration: it writes the 2D physics
/// service ([`Service::Physics`](crate::access::Service::Physics)), reads
/// the timestep ([`Service::Time`](crate::access::Service::Time)), reads
/// [`RigidBody`], [`Collider`] and the count of world loads (a load drops
/// every body), writes [`d2::Transform`](crate::d2::Transform), [`Velocity`], [`Character2D`]
/// and [`Joint2D`] (where a new joint holds), and sends
/// [`CollisionStarted`] and [`CollisionStopped`]. Nothing else: no other
/// resources, commands, drawing or input.
///
/// [`Game::physics`](crate::game::Game::physics) registers the step with this
/// declaration, so [`Game::access_report`](crate::game::Game::access_report) lists
/// what the step touches and debug builds check that it stays inside it.
/// Declare it ([`IntoSystem::access`](crate::game::IntoSystem::access)) when you
/// place the step yourself. The step keeps `&mut Ctx` and its place in
/// the order; see [`access`](crate::access).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::{systems, prelude::Systems};
///
/// let game = Game::new("Order", 800, 600)
///     .physics(vec2(0.0, 980.0))
///     .remove(Systems::PHYSICS)
///     .add(Phase::BeforePhysics, systems::step_physics.access(systems::step_physics_access()));
/// # let _ = game;
/// ```
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn step_physics_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    let access = SystemAccess::new();
    // Who carries whom, for `exclude_tree`.
    #[cfg(feature = "3d")]
    let access = access.read::<crate::attach::Attached3D>();
    access
        .write_service(Service::Physics)
        .read_service(Service::Time)
        .write::<Transform2D>()
        .read::<RigidBody>()
        .read::<Collider>()
        .read::<Surface>()
        .read::<crate::attach::Attached>()
        .read_resource::<CollisionLayers>()
        .write::<Character2D>()
        .write::<Joint2D>()
        .write::<Velocity>()
        .read::<Disabled>()
        .read_resource::<crate::reflect::WorldLoads>()
        .send_events::<CollisionStarted>()
        .send_events::<CollisionStopped>()
}

/// The step itself, with only what it touches: the physics state, the world
/// whose [`d2::Transform`](crate::d2::Transform) / [`RigidBody`] / [`Collider`] / [`Velocity`]
/// components it reads and writes, the event queue that gets the collision
/// events, and the timestep. No `Ctx`, window or device is needed, so tests
/// (and a future scheduler) can see and supply exactly these inputs.
fn step(physics: &mut Physics, world: &mut World, events: &mut Events, dt: f32) {
    physics.step += 1;
    physics.world.integration_parameters.dt = dt;
    sync_into(physics, world);
    joints::sync(physics, world);
    character::move_characters(physics, world, dt);
    physics.world.gravity = to_rp(physics.gravity);
    let hooks = one_way::Hooks {
        links: &physics.links,
        dropping: &physics.dropping,
    };
    physics.world.step_with_events(&hooks, &physics.collector);
    physics.end_drops();
    physics.end_moves();
    write_back(physics, world);
    physics.dropped.sort_unstable_by_key(|(c, _)| c.into_raw_parts());
    while let Ok(event) = physics.collisions.try_recv() {
        let (a, b, flags, started) = match event {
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
    physics.dropped.clear();
}

/// What the last frame drew at a blend of two steps.
type Drawn2D = hierarchy::DrawnPoses<Transform2D>;

/// Draws moving 2D bodies smoothly: from here to the next simulation tick,
/// the [`d2::Transform`](crate::d2::Transform) of each moving body is a blend
/// of its last two poses, by how far the frame is between them
/// ([`Time::fixed_alpha`](crate::time::Time::fixed_alpha)), and what is
/// attached to it ([`Attached`](crate::attach::Attached)) goes with it. Added
/// as the first frame system by [`Game::physics`](crate::game::Game::physics),
/// so sprites, camera code and your frame systems all see the drawn pose.
///
/// The blend is only for frames: before each tick every transform is back at
/// the pose of the last step, so simulation systems see exact steps, and so
/// do world saves, also one made in a frame system. A position you set (a
/// teleport) isn't blended, but that of a kinematic body is: it moves there
/// ([`BodyKind::Kinematic`]). A rotation you set is drawn as you set it, and the body
/// still moves smoothly. While [`pause`](Physics::pause) holds the
/// step, bodies are drawn where the last step left them. Does nothing in
/// headless runs, where frames and ticks line up, but for those with a
/// [`headless_frame_rate`](crate::game::Game::headless_frame_rate).
///
/// To draw 2D bodies at their last step instead, take it out:
///
/// ```
/// use ponko::prelude::*;
/// let game = Game::new("Steps", 320, 180)
///     .physics(vec2(0.0, 980.0))
///     .remove(Systems::INTERPOLATE_PHYSICS);
/// # let _ = game;
/// ```
pub fn interpolate_physics(ctx: &mut Ctx) {
    if !ctx.draws_between_ticks() {
        return;
    }
    let world = &mut ctx.world;
    let alpha = ctx.time.fixed_alpha();
    ctx.physics.rested |= ctx.physics.paused;
    if ctx.physics.rested || !(0.0..1.0).contains(&alpha) || ctx.physics.links.is_empty() {
        return;
    }
    if world.get_resource::<Drawn2D>().is_none() {
        // The world was replaced since the game started.
        Drawn2D::install(world);
    }
    let links = &ctx.physics.links;
    world.resource_scope::<Drawn2D, _>(|world, hierarchy::DrawnPoses(drawn)| {
        for (entity, link) in links.pairs() {
            let (stepped, (position, rotation)) = (link.transform, link.prev);
            if link.rigid.kind == BodyKind::Fixed {
                continue;
            }
            if (position, rotation) == (stepped.position, stepped.rotation) {
                // It stands still. What hangs off it still follows a turn
                // you gave it since.
                if let Some(&t) = world.get::<Transform2D>(entity)
                    && t.position == stepped.position
                    && t.rotation != stepped.rotation
                {
                    hierarchy::draw_children_at(world, entity, t, drawn);
                }
                continue;
            }
            let Some(t) = world.get_mut::<Transform2D>(entity) else {
                continue;
            };
            if t.position != stepped.position {
                continue; // you moved it since: a teleport at the next step
            }
            let was = *t;
            t.position = position.lerp(stepped.position, alpha);
            // A rotation you wrote since is drawn as it is.
            if t.rotation == stepped.rotation {
                // The short way round.
                let turn = stepped.rotation - rotation;
                let turn = turn - TAU * (turn / TAU).round();
                t.rotation = rotation + turn * alpha;
            }
            let now = *t;
            drawn.push(Drawn {
                entity,
                stepped: was,
                drawn: now,
            });
            hierarchy::draw_children_at(world, entity, now, drawn);
        }
    });
}

/// What [`interpolate_physics`] uses, as a declaration: it reads the 2D
/// physics service ([`Service::Physics`](crate::access::Service::Physics)),
/// the frame's place between two steps
/// ([`Service::Time`](crate::access::Service::Time)) and what is attached to
/// the bodies, and writes [`d2::Transform`](crate::d2::Transform) and its own
/// notes. [`Game::physics`](crate::game::Game::physics) registers the blend
/// with it.
#[must_use]
pub fn interpolate_physics_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .read_service(Service::Physics)
        .read_service(Service::Time)
        .write::<Transform2D>()
        .read::<hierarchy::Children>()
        .read::<crate::attach::Attached>()
        .write_resource::<Drawn2D>()
}

/// A kinematic body whose transform the game set further than this away, in
/// pixels, is put there instead of moved.
pub(crate) const FARTHEST_MOVE: f32 = 64.0;

/// Gives a kinematic body the speed that takes it in one step to where the
/// game put it, and as far as its `own` velocity takes it from there: so it
/// carries and pushes. Gives where that is, or `None` if it is too far to be
/// a move.
fn start_move(body: &mut rp::RigidBody, to: &Transform2D, own: Velocity, dt: f32) -> Option<(Vec2, f32)> {
    let from = *body.position();
    let turn = to.rotation - from.rotation.angle();
    let turn = turn - TAU * (turn / TAU).round();
    let far = to.position.distance(from_rp(from.translation));
    if !(dt > 0.0 && far <= FARTHEST_MOVE && turn.abs() <= std::f32::consts::FRAC_PI_2) {
        return None;
    }
    // Bodies move by their center of mass, and turn around it.
    let center = body.local_center_of_mass();
    let put = rp::Pose::new(to_rp(to.position), to.rotation);
    let rotation = to.rotation + own.angular * dt;
    let reached = put.transform_point(center) + to_rp(own.linear * dt);
    let linear = from_rp(reached - from.transform_point(center)) / dt;
    let angular = turn / dt + own.angular;
    set_velocity(body, Velocity { linear, angular });
    let at = if own == Velocity::default() {
        to.position
    } else {
        from_rp(reached - rp::Pose::new(rp::Vector::ZERO, rotation).transform_point(center))
    };
    Some((at, rotation))
}

/// New bodies in, your changes applied, gone ones out.
fn sync_into(physics: &mut Physics, world: &mut World) {
    let step = physics.step;
    let dt = physics.world.integration_parameters.dt;
    let loads = crate::reflect::world_loads(world);
    if loads != physics.world_loads {
        physics.world_loads = loads;
        physics.forget_bodies();
    }
    physics.sync_layers(world);
    physics.kin.sync(world);
    world
        .query::<(
            Entity,
            &Transform2D,
            &RigidBody,
            &Collider,
            Option<&Velocity>,
            Option<&Character2D>,
            Option<&Surface>,
        )>()
        .for_each(|(e, t, rigid, shape, velocity, character, surface)| {
            let character = character.is_some();
            let rigid = &if character { character::body(*rigid) } else { *rigid };
            // The character says how it moves; its `Velocity` only reports.
            let velocity = velocity.filter(|_| !character);
            let shape = &match surface {
                Some(surface) => Collider {
                    friction: surface.friction.unwrap_or(shape.friction),
                    restitution: surface.restitution.unwrap_or(shape.restitution),
                    ..shape.at_scale(t.scale)
                },
                None => shape.at_scale(t.scale),
            };
            let Some(link) = physics.links.get_mut(e) else {
                if let Some(old) = physics.links.remove_index(e.index()) {
                    // A recycled index: the old entity's body goes first.
                    physics.drop_body(&old);
                }
                physics.insert(e, t, *rigid, *shape, character, velocity.copied().unwrap_or_default());
                return;
            };
            link.seen = step;
            if link.off {
                link.off = false;
                physics.fixed_changes += 1;
                if let Some(body) = physics.world.bodies.get_mut(link.body) {
                    body.set_enabled(true);
                    body.wake_up(true);
                }
            }
            if link.rigid != *rigid || link.shape != *shape || link.character != character {
                // Rare (a door that becomes dynamic, a resized collider).
                // The body stays: it keeps its speed and what it touches.
                let fixed = [link.rigid.kind, rigid.kind].contains(&BodyKind::Fixed);
                physics.fixed_changes += u64::from(fixed);
                if let Some(body) = physics.world.bodies.get_mut(link.body) {
                    set_body(body, *rigid);
                    if link.rigid.kind != rigid.kind {
                        link.velocity = velocity.copied().unwrap_or(link.velocity);
                        link.pushed = Velocity::default();
                        set_velocity(body, link.velocity);
                    }
                }
                if let Some(collider) = physics.world.colliders.get_mut(link.collider) {
                    let groups = physics.layers.groups(shape.layer);
                    let mut new = collider_of(*shape, groups, character, e);
                    let density = (!set_mass(&mut new, *rigid)).then_some(shape.density);
                    set_collider(collider, &new, density);
                }
                link.rigid = *rigid;
                link.shape = *shape;
                link.character = character;
            }
            // `bodies.get_mut` marks a body as changed (rapier then redoes its
            // broad phase and wakes it), so only touch bodies you changed.
            if let Some(&v) = velocity
                && link.velocity != v
                && let Some(body) = physics.world.bodies.get_mut(link.body)
            {
                let (linear, angular) = (v.linear + link.pushed.linear, v.angular + link.pushed.angular);
                set_velocity(body, Velocity { linear, angular });
                link.velocity = v;
            }
            link.pushed = Velocity::default();
            if link.transform != *t
                && let Some(body) = physics.world.bodies.get_mut(link.body)
            {
                let moves = link.rigid.kind == BodyKind::Kinematic && !character;
                if moves && let Some((at, turn)) = start_move(body, t, link.velocity, dt) {
                    physics.moves.push((e, at, turn));
                    link.transform.scale = t.scale;
                } else {
                    body.set_position(rp::Pose::new(to_rp(t.position), t.rotation), true);
                    link.transform = *t;
                }
                physics.fixed_changes += u64::from(link.rigid.kind == BodyKind::Fixed);
            }
        });
    // Disabled entities (the query above skips them) keep their bodies,
    // switched off, so they go on as they were.
    world
        .query::<Entity>()
        .filter::<(With<Disabled>, With<Transform2D>, With<RigidBody>, With<Collider>)>()
        .for_each(|e| {
            let Some(link) = physics.links.get_mut(e) else { return };
            link.seen = step;
            if !link.off {
                link.off = true;
                physics.fixed_changes += 1;
                link.pushed = Velocity::default();
                link.prev = (link.transform.position, link.transform.rotation);
                if let Some(body) = physics.world.bodies.get_mut(link.body) {
                    body.set_enabled(false);
                }
            }
        });
    // Despawned entities and ones that lost a physics component, in index
    // order so runs stay deterministic.
    physics.remove_where(|l| l.seen != step);
}

impl Physics {
    /// The bodies of `moves` are exactly where they were told to be, and only
    /// have their own velocity left.
    fn end_moves(&mut self) {
        for &(e, at, rotation) in &self.moves {
            if let Some(link) = self.links.get(e)
                && let Some(body) = self.world.bodies.get_mut(link.body)
            {
                body.set_position(rp::Pose::new(to_rp(at), rotation), true);
                set_velocity(body, link.velocity);
            }
        }
    }
}

fn write_back(physics: &mut Physics, world: &mut World) {
    world
        .query::<(Entity, &mut Transform2D, Option<&mut Velocity>)>()
        .filter::<With<RigidBody>>()
        .filter::<With<Collider>>()
        .for_each(|(e, t, velocity)| {
            let Some(link) = physics.links.get_mut(e) else {
                return;
            };
            // Where the step began: after a teleport that is its target, so the
            // jump isn't blended.
            link.prev = (link.transform.position, link.transform.rotation);
            if link.rigid.kind == BodyKind::Fixed {
                return;
            }
            let Some(body) = physics.world.bodies.get(link.body) else {
                return;
            };
            // A sleeping body hasn't moved since it fell asleep: it only
            // needs its speed cleared, once.
            if body.is_sleeping() {
                if link.velocity != Velocity::default() {
                    link.velocity = Velocity::default();
                    if let Some(velocity) = velocity {
                        *velocity = link.velocity;
                    }
                }
                return;
            }
            t.position = from_rp(body.translation());
            t.rotation = body.rotation().angle();
            link.transform = *t;
            let v = velocity_of(body);
            link.velocity = v;
            if let Some(velocity) = velocity {
                *velocity = v;
            }
        });
    // To the bit what the game wrote, so that it finds what it put there.
    let mut moves = std::mem::take(&mut physics.moves);
    for (e, at, rotation) in moves.drain(..) {
        if let Some(link) = physics.links.get_mut(e)
            && let Some(t) = world.get_mut::<Transform2D>(e)
        {
            t.position = at;
            t.rotation = rotation;
            link.transform = *t;
        }
    }
    physics.moves = moves;
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    const DT: f32 = 1.0 / 60.0;
    const GRAVITY: Vec2 = vec2(0.0, 980.0);

    #[test]
    fn a_polygon_with_any_corners_makes_a_collider() {
        const ODD: [f32; 9] = [0.0, -0.0, 1.0, -7.5, 1e-30, 1e9, f32::MAX, f32::INFINITY, f32::NAN];
        let mut world = World::new();
        let e = world.spawn((Transform2D::at(Vec2::ZERO),));
        let mut n = 1u32;
        let mut odd = || {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ODD[(n >> 16) as usize % ODD.len()]
        };
        for i in 0..20_000 {
            let mut points = [Vec2::ZERO; MAX_POLYGON_POINTS];
            points.iter_mut().for_each(|p| *p = vec2(odd(), odd()));
            let mut c = Collider::circle(1.0);
            c.shape = Shape::Polygon {
                points,
                count: (i % 12) as u8,
            };
            let _ = collider_of(c, CollisionGroups::ALL, false, e);
            let _ = query::with_shape(&c.shape, |_| ());
        }
    }

    /// A floor and a column of balls that fall, roll and touch.
    fn pile(world: &mut World) -> Vec<Entity> {
        let mut entities = vec![world.spawn((
            Transform2D::at(vec2(0.0, 200.0)),
            RigidBody::fixed(),
            Collider::rect(vec2(400.0, 20.0)),
        ))];
        for i in 0..24 {
            let at = vec2((i % 5) as f32 * 9.0 - 20.0, -(i as f32) * 11.0);
            entities.push(world.spawn((Transform2D::at(at), RigidBody::dynamic(), Collider::circle(5.0))));
        }
        entities
    }

    /// Every body's pose and velocity, bit for bit.
    fn fingerprint(world: &World, entities: &[Entity]) -> Vec<[u32; 6]> {
        entities
            .iter()
            .map(|&e| {
                let t = world.get::<Transform2D>(e).copied().unwrap_or_default();
                let v = world.get::<Velocity>(e).copied().unwrap_or_default();
                [
                    t.position.x.to_bits(),
                    t.position.y.to_bits(),
                    t.rotation.to_bits(),
                    v.linear.x.to_bits(),
                    v.linear.y.to_bits(),
                    v.angular.to_bits(),
                ]
            })
            .collect()
    }

    /// A body too slow to see falls asleep, and then its speed reads zero;
    /// a new one wakes it.
    #[test]
    fn a_sleeping_body_has_no_velocity_and_setting_one_wakes_it() {
        let mut world = World::new();
        let mut physics = Physics::new(Vec2::ZERO);
        let ball = world.spawn((
            Transform2D::default(),
            Velocity::linear(vec2(0.1, 0.0)),
            RigidBody::dynamic(),
            Collider::circle(5.0),
        ));
        let mut events = Events::default();
        for _ in 0..180 {
            step(&mut physics, &mut world, &mut events, DT);
        }
        let asleep = |physics: &Physics| {
            let body = physics.links.get(ball).unwrap().body;
            physics.world.bodies[body].is_sleeping()
        };
        assert!(asleep(&physics));
        assert_eq!(world.get::<Velocity>(ball), Some(&Velocity::default()));
        let at = world.get::<Transform2D>(ball).unwrap().position.x;
        world.get_mut::<Velocity>(ball).unwrap().linear.x = 60.0;
        step(&mut physics, &mut world, &mut events, DT);
        assert!(!asleep(&physics));
        assert!(world.get::<Transform2D>(ball).unwrap().position.x > at + 0.5);
    }

    /// Frames between two steps draw a body, what hangs off it and the camera
    /// that follows it at the blend; ticks and saves have the exact steps.
    #[test]
    fn frames_draw_a_blend_that_neither_ticks_nor_saves_see() {
        use crate::hierarchy::WorldHierarchy;
        use crate::reflect::WorldReflect;
        let mut ctx = Ctx::new(0.02, Vec2::new(200.0, 100.0));
        start(&mut ctx, Vec2::ZERO);
        ctx.world.reflect::<Transform2D>();
        ctx.world.insert_resource(crate::d2::FollowCamera::default());
        let ball = ctx.world.spawn((
            Transform2D::default(),
            RigidBody::dynamic(),
            Collider::circle(5.0),
            Velocity::linear(Vec2::new(500.0, 0.0)),
            crate::camera::CameraTarget,
        ));
        let hat = crate::attach::Attached::to(ball).offset(Vec2::NEG_Y);
        let hat = ctx.world.spawn((Transform2D::default(), hat));
        let tick = |ctx: &mut Ctx| {
            Drawn2D::undraw(&mut ctx.world);
            ctx.set_in_sim(true);
            step_physics(ctx);
            ctx.set_in_sim(false);
            ctx.world.update_hierarchy();
        };
        let frame = |ctx: &mut Ctx, alpha| {
            ctx.begin_frame(crate::time::FrameTiming {
                dt: 0.01,
                seconds: 0.01,
                fixed_steps: 0,
                alpha,
                game: 0.01,
            });
            Drawn2D::undraw(&mut ctx.world);
            interpolate_physics(ctx);
        };
        let x = |ctx: &Ctx, e| ctx.world.get::<Transform2D>(e).unwrap().position.x;
        tick(&mut ctx);
        tick(&mut ctx);
        let (exact, save) = (x(&ctx, ball), ctx.world.save());
        for alpha in [0.5, 0.25] {
            frame(&mut ctx, alpha);
            let drawn = exact - 10.0 * (1.0 - alpha);
            assert!((x(&ctx, ball) - drawn).abs() < 1e-3);
            assert_eq!(x(&ctx, hat), x(&ctx, ball));
            assert_eq!(ctx.world.save(), save, "a save has the step");
        }
        // Paused it is drawn where the step left it, and after the pause too
        // until the next step: no hop back between the two poses.
        ctx.physics.pause();
        frame(&mut ctx, 0.5);
        assert_eq!(x(&ctx, ball), exact);
        ctx.physics.resume();
        frame(&mut ctx, 0.6);
        assert_eq!(x(&ctx, ball), exact);
        tick(&mut ctx);
        let exact = x(&ctx, ball);
        frame(&mut ctx, 0.25);
        assert!((x(&ctx, ball) - (exact - 7.5)).abs() < 1e-3);
        crate::systems::update_camera_rigs(&mut ctx);
        let on_screen = ctx.camera.visible_rect().center().x;
        assert!((on_screen - x(&ctx, ball)).abs() < 1e-3, "followed where it is drawn");
        Drawn2D::undraw(&mut ctx.world);
        assert_eq!((x(&ctx, ball), x(&ctx, hat)), (exact, exact));
        // Turned by the game each frame, it still moves smoothly.
        for (alpha, angle) in [(0.5, 1.0), (0.75, 2.0)] {
            ctx.world.get_mut::<Transform2D>(ball).unwrap().rotation = angle;
            frame(&mut ctx, alpha);
            assert!((x(&ctx, ball) - (exact - 10.0 * (1.0 - alpha))).abs() < 1e-3);
            assert_eq!(ctx.world.get::<Transform2D>(ball).unwrap().rotation, angle);
        }
        // A teleport is where you put it, at once.
        ctx.world.get_mut::<Transform2D>(ball).unwrap().position.x = 900.0;
        ctx.world.insert(ball, Velocity::default());
        tick(&mut ctx);
        frame(&mut ctx, 0.5);
        assert_eq!(x(&ctx, ball), 900.0);
    }

    #[test]
    fn the_core_step_needs_only_its_inputs_and_matches_the_ctx_system() {
        // The core, on a bare world: no Ctx, window or device.
        let mut physics = Physics::new(GRAVITY);
        let mut world = World::new();
        let mut events = Events::default();
        let bare = pile(&mut world);
        for _ in 0..120 {
            step(&mut physics, &mut world, &mut events, DT);
        }

        // The public system, through a Ctx.
        let mut ctx = Ctx::new(f64::from(DT), Vec2::ZERO);
        start(&mut ctx, GRAVITY);
        let wrapped = pile(&mut ctx.world);
        for _ in 0..120 {
            ctx.set_in_sim(true);
            step_physics(&mut ctx);
            ctx.set_in_sim(false);
        }

        assert_eq!(physics.step, 120);
        assert_eq!(fingerprint(&world, &bare), fingerprint(&ctx.world, &wrapped));
        let started = events.peek::<CollisionStarted>();
        assert!(!started.is_empty(), "the balls land");
        assert_eq!(started, ctx.events.peek::<CollisionStarted>());
        assert_eq!(events.peek::<CollisionStopped>(), ctx.events.peek::<CollisionStopped>());
    }

    #[test]
    fn the_core_step_reports_contacts_on_the_step_they_begin_and_handles_teleports_and_removals() {
        let mut physics = Physics::new(Vec2::ZERO);
        let mut world = World::new();
        let mut events = Events::default();
        let sensor = world.spawn((
            Transform2D::at(vec2(0.0, 0.0)),
            RigidBody::fixed(),
            Collider::circle(10.0).sensor(),
        ));
        let ball = world.spawn((
            Transform2D::at(vec2(100.0, 0.0)),
            RigidBody::dynamic(),
            Collider::circle(5.0),
        ));

        step(&mut physics, &mut world, &mut events, DT);
        assert!(events.peek::<CollisionStarted>().is_empty(), "apart");
        assert_eq!(physics.body_count(), 2);

        // A teleport into the sensor: picked up, and reported the same step.
        world.get_mut::<Transform2D>(ball).unwrap().position = vec2(2.0, 0.0);
        step(&mut physics, &mut world, &mut events, DT);
        assert_eq!(world.get::<Transform2D>(ball).unwrap().position, vec2(2.0, 0.0));
        let started = events.read::<CollisionStarted>();
        assert_eq!(started.len(), 1);
        let pair = [started[0].a, started[0].b];
        assert!(started[0].sensor && pair.contains(&ball) && pair.contains(&sensor));

        // A removed entity's body goes on the next step.
        world.despawn(ball);
        step(&mut physics, &mut world, &mut events, DT);
        assert_eq!(physics.body_count(), 1);
        assert!(events.read::<CollisionStarted>().is_empty());
    }

    /// Waves of short-lived bodies among scenery that keeps growing, so
    /// entity indices climb: the links table follows the live bodies.
    #[test]
    fn links_table_stays_bounded_by_the_live_bodies_under_churn() {
        const LIVE: usize = 100;
        let mut physics = Physics::new(Vec2::ZERO);
        let mut world = World::new();
        let mut events = Events::default();
        let (mut bodies, mut highest) = (Vec::new(), 0);
        for wave in 0..40 {
            for e in bodies.drain(..) {
                world.despawn(e);
            }
            for i in 0..LIVE {
                for _ in 0..20 {
                    world.spawn((Transform2D::default(),));
                }
                let at = vec2(i as f32 * 20.0, wave as f32);
                let e = world.spawn((Transform2D::at(at), RigidBody::dynamic(), Collider::circle(5.0)));
                highest = highest.max(e.index() as usize);
                bodies.push(e);
            }
            step(&mut physics, &mut world, &mut events, DT);
            assert_eq!(physics.body_count(), LIVE);
            for &e in &bodies {
                assert!(physics.mass(e).is_some());
            }
        }
        let bytes = physics.links_heap_bytes();
        let bound = (LIVE * 4) * (size_of::<Link>() + size_of::<Entity>() + 9);
        assert!(bytes <= bound, "{bytes} bytes for {LIVE} bodies (bound {bound})");
        // Negative control: the old table held one slot per index up to the
        // highest one ever used.
        let old = (highest + 1) * size_of::<Option<Link>>();
        assert!(old > 10 * bytes, "old {old} vs {bytes} bytes");

        // Everything leaves: the table gives its memory back.
        for e in bodies.drain(..) {
            world.despawn(e);
        }
        step(&mut physics, &mut world, &mut events, DT);
        assert_eq!(physics.body_count(), 0);
        // At most the small floor the table keeps (64 slots, its map rounded up).
        let left = physics.links_heap_bytes();
        assert!(
            left <= 2 * 64 * (size_of::<Link>() + size_of::<Entity>() + 9),
            "{left} bytes"
        );
    }
}
