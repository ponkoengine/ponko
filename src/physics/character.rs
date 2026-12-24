//! The 2D character controller: walks, climbs slopes and steps, follows the
//! ground, rides moving platforms, and jumps when the player meant it.
//!
//! It moves by casting its own collider through the world and stopping
//! [`SKIN`] short of what it hits, so it never touches the floor it walks
//! on: the seams between a floor's colliders can't catch it.

use rapier2d::parry::query::{ShapeCastOptions, contact as shape_contact};
use rapier2d::prelude as rp;
use serde::{Deserialize, Serialize};

use super::one_way::{self, Dropping};
use super::query::scratch::contact;
use super::{FARTHEST_MOVE, Link, Physics, RigidBody, from_rp, to_rp};
use crate::collision::{BodyKind, SurfaceId};
use crate::physics_links::LinkTable;
use glam::Vec2;
use ponko_ecs::{Component, Entity, World};

/// A character that runs and jumps: the hero of a platformer, a walking
/// enemy. Put it next to a [`Collider`](super::Collider), which is its shape
/// (a rectangle or a capsule), and set its [`velocity`](Self::velocity):
///
/// ```
/// use ponko::d2;
/// use ponko::prelude::*;
///
/// fn setup(ctx: &mut Ctx) {
///     ctx.world.spawn((d2::Transform::at(vec2(0.0, 0.0)), d2::Collider::rect(vec2(12.0, 20.0)), d2::Character::default()));
/// }
///
/// fn hero(ctx: &mut Ctx) {
///     let run = ctx.input.key_down(Key::Right) as i32 - ctx.input.key_down(Key::Left) as i32;
///     let jump = ctx.input.key_pressed(Key::Space);
///     ctx.world.query::<&mut d2::Character>().for_each(|hero| {
///         hero.velocity.x = run as f32 * 120.0;
///         if jump {
///             hero.jump(320.0);
///         }
///     });
/// }
/// # Game::new("t", 1, 1).physics(vec2(0.0, 980.0)).sim_system(hero).run_headless_with(2, setup);
/// ```
///
/// The physics step adds gravity and moves it: it slides along walls, walks
/// up slopes to [`max_slope`](Self::max_slope) and steps to
/// [`step_height`](Self::step_height), stays on the ground going downhill,
/// rides what it stands on, lands on
/// [one-way platforms](super::Collider::one_way) and pushes dynamic bodies.
/// [`grounded`](Self::grounded), [`ground`](Self::ground) and
/// [`wall`](Self::wall) say what it touches.
///
/// [`jump`](Self::jump) forgives the player's timing: it also works just
/// after running off a ledge ([`coyote_time`](Self::coyote_time)) and just
/// before landing ([`jump_buffer`](Self::jump_buffer)).
///
/// In a world without gravity (or with [`gravity_scale`](Self::gravity_scale)
/// 0) it moves freely in both directions and slides along everything: a
/// character seen from above. Its [`RigidBody`](super::RigidBody) is moved by
/// the character alone, whatever its kind, and its
/// [`Velocity`](super::Velocity) says how fast it really went.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct Character2D {
    /// Pixels per second, relative to what it stands on. Set `x` to walk;
    /// the step adds gravity to `y` and takes away what a wall, a floor or a
    /// ceiling stops.
    #[field(unit = "px/s")]
    pub velocity: Vec2,
    /// 1 falls by the world's gravity, 0 floats, negative falls up (and
    /// walks on ceilings).
    #[field(range = -1.0..=4.0)]
    pub gravity_scale: f32,
    /// The fastest it falls, in pixels per second (default 900).
    #[field(range = 0.0..=2000.0, unit = "px/s")]
    pub max_fall_speed: f32,
    /// The steepest ground it walks on, in radians (default 50°). It slides
    /// down anything steeper.
    #[field(angle, range = 0.0..=std::f32::consts::FRAC_PI_2)]
    pub max_slope: f32,
    /// The highest step it walks up without jumping, in pixels (default 4);
    /// 0 for none.
    #[field(range = 0.0..=64.0, unit = "px")]
    pub step_height: f32,
    /// How far down it follows the ground, on slopes and steps, instead of
    /// flying off it, in pixels (default 6); 0 for never.
    #[field(range = 0.0..=64.0, unit = "px")]
    pub snap_distance: f32,
    /// How hard it pushes dynamic bodies it walks into, as a mass (default
    /// 400, what a 20 by 20 pixel body weighs); 0 for not at all.
    #[field(range = 0.0..=5000.0)]
    pub push_mass: f32,
    /// How long after leaving the ground a [`jump`](Self::jump) still works,
    /// in seconds (default 0.1).
    #[field(range = 0.0..=0.5, unit = "s")]
    pub coyote_time: f32,
    /// How long before landing a [`jump`](Self::jump) counts, in seconds
    /// (default 0.1).
    #[field(range = 0.0..=0.5, unit = "s")]
    pub jump_buffer: f32,
    /// It stands on something, as of the last step.
    #[field(read_only)]
    pub grounded: bool,
    /// It landed in the last step.
    #[field(read_only)]
    pub landed: bool,
    /// It jumped in the last step ([`jump`](Self::jump) may start later than
    /// it was called): the moment for the sound.
    #[field(read_only)]
    pub jumped: bool,
    /// The side it pressed against a wall on in the last step: -1 left, 1
    /// right, 0 none.
    #[field(read_only)]
    pub wall: f32,
    /// What it stands on, and what that is made of.
    #[serde(skip)]
    pub ground: Option<Ground2D>,
    /// How fast what it stands on moves.
    #[field(read_only, unit = "px/s")]
    pub ground_velocity: Vec2,
    /// Seconds left to jump after leaving the ground. The step counts it.
    #[field(read_only, unit = "s")]
    pub coyote_left: f32,
    /// How fast the jump asked for is ([`jump`](Self::jump) sets it).
    #[field(read_only, unit = "px/s")]
    pub jump_speed: f32,
    /// Seconds the jump asked for still counts; negative: none is.
    #[field(read_only, unit = "s")]
    pub jump_left: f32,
}

/// What a character stands on ([`Character2D::ground`]; `d2::Ground`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground2D {
    /// The entity whose collider is under its feet.
    pub entity: Entity,
    /// The direction the ground faces there.
    pub normal: Vec2,
    /// What it is made of, as [`Ctx::surface`](crate::ctx::Ctx::surface) tells
    /// it: of a level's tiles, their class.
    pub surface: SurfaceId,
}

impl Default for Character2D {
    fn default() -> Self {
        Self {
            velocity: Vec2::ZERO,
            gravity_scale: 1.0,
            max_fall_speed: 900.0,
            max_slope: 50f32.to_radians(),
            step_height: 4.0,
            snap_distance: 6.0,
            push_mass: 400.0,
            coyote_time: 0.1,
            jump_buffer: 0.1,
            grounded: false,
            landed: false,
            jumped: false,
            wall: 0.0,
            ground: None,
            ground_velocity: Vec2::ZERO,
            coyote_left: 0.0,
            jump_speed: 0.0,
            jump_left: -1.0,
        }
    }
}

impl Character2D {
    /// Jumps at `speed` pixels per second in the next step, if it stands on
    /// something or did a moment ago ([`coyote_time`](Self::coyote_time));
    /// otherwise as soon as it lands, if that is soon
    /// ([`jump_buffer`](Self::jump_buffer)). Call it when the button is
    /// pressed. [`jumped`](Self::jumped) says when it happened.
    ///
    /// For a jump in the air (a double jump, off a wall), set
    /// `velocity.y` yourself.
    ///
    /// ```
    /// # fn f(hero: &mut ponko::d2::Character, pressed: bool, held: bool) {
    /// if pressed {
    ///     hero.jump(320.0);
    /// }
    /// if !held && hero.velocity.y < 0.0 {
    ///     hero.velocity.y *= 0.8; // let go early: a short hop
    /// }
    /// # }
    /// ```
    pub fn jump(&mut self, speed: f32) {
        self.jump_speed = speed;
        self.jump_left = self.jump_buffer.max(0.0);
    }
}

/// The gap kept to floors and walls, in pixels.
const SKIN: f32 = 0.05;
/// How far a cast looks past its end, to stop [`SKIN`] short of a surface it
/// meets at a flat angle.
const LOOK: f32 = SKIN * 10.0;
/// How deep it may be in a one-way platform and still stand on it.
const LEEWAY: f32 = 0.5;
/// What a cast ran into.
#[derive(Clone, Copy)]
struct Hit {
    /// How far it got, [`SKIN`] short.
    travel: f32,
    /// The surface's outward direction.
    normal: Vec2,
    point: Vec2,
    collider: rp::ColliderHandle,
}

/// A shove for a dynamic body, given once every character has moved.
pub(super) struct Push {
    body: rp::RigidBodyHandle,
    impulse: Vec2,
    point: Vec2,
}

/// One character on its way through the world as the last step left it.
struct Walker<'a> {
    queries: rp::QueryPipeline<'a>,
    bodies: &'a rp::RigidBodySet,
    colliders: &'a rp::ColliderSet,
    shape: &'a dyn rp::Shape,
    rotation: rp::Rotation,
    /// Where its collider is.
    at: Vec2,
    /// Away from gravity; zero without any.
    up: Vec2,
    /// Cosine of the steepest floor.
    steepest: f32,
    step_height: f32,
}

impl Walker<'_> {
    fn pose(&self, at: Vec2) -> rp::Pose {
        rp::Pose::from_parts(to_rp(at), self.rotation)
    }

    /// The first thing in the way of `motion` from `at`.
    fn cast(&self, at: Vec2, motion: Vec2) -> Option<Hit> {
        let length = motion.length();
        if length < 1e-6 {
            return None;
        }
        let direction = motion / length;
        let options = ShapeCastOptions {
            max_time_of_impact: length + LOOK,
            target_distance: 0.0,
            stop_at_penetration: false,
            compute_impact_geometry_on_penetration: true,
        };
        let (collider, hit) = self
            .queries
            .cast_shape(&self.pose(at), to_rp(direction), self.shape, options)?;
        let normal = from_rp(hit.normal1);
        let into = -direction.dot(normal);
        if into <= 1e-4 {
            return None;
        }
        let travel = (hit.time_of_impact - SKIN / into.max(SKIN / LOOK)).max(0.0);
        (travel < length).then_some(Hit {
            travel,
            normal,
            point: from_rp(hit.witness1),
            collider,
        })
    }

    /// The way up from the ground, if it can stand on what it hit from `at`:
    /// the surface isn't too steep, or it is the corner of a ledge that isn't
    /// (under a round character, or between two tiles), no higher than a step.
    fn floor(&self, at: Vec2, hit: &Hit) -> Option<Vec2> {
        let level = hit.normal.dot(self.up);
        if level >= self.steepest {
            return Some(hit.normal);
        }
        if level <= 0.05 {
            return None;
        }
        let feet = self.shape.compute_aabb(&self.pose(at));
        let feet = from_rp(feet.center()).dot(self.up) - feet.half_extents().y;
        if hit.point.dot(self.up) - feet > self.step_height + SKIN {
            return None;
        }
        // The top of a ledge is behind its corner; behind the face of a slope
        // the ray starts inside it.
        let above = hit.point + self.up - Vec2::new(hit.normal.x.signum() * 0.5, 0.0);
        let ray = rp::Ray::new(to_rp(above), to_rp(-self.up));
        let (_, top) = self.queries.cast_ray_and_get_normal(&ray, 2.0, true)?;
        let normal = from_rp(top.normal);
        (top.time_of_impact > 0.0 && normal.dot(self.up) >= self.steepest).then_some(normal)
    }

    /// Out of what it overlaps: a wall that moved into it, a level that
    /// changed.
    fn free(&mut self) {
        for _ in 0..4 {
            let pose = self.pose(self.at);
            let mut out = None::<(f32, Vec2)>;
            for (_, c) in self.queries.intersect_shape(pose, self.shape) {
                if let Some(c) = contact(&pose, self.shape, c.position(), c.shape())
                    && c.dist < -1e-3
                    && out.is_none_or(|(deepest, _)| -c.dist > deepest)
                {
                    out = Some((-c.dist, from_rp(c.normal2)));
                }
            }
            let Some((depth, normal)) = out else { return };
            self.at += normal * (depth + SKIN);
        }
    }

    /// Up the step `hit` is the side of and `ahead` onto it; what it then
    /// stands on.
    fn step_up(&self, ahead: f32, hit: &Hit) -> Option<(Vec2, Hit)> {
        let dynamic = self.body_of(hit.collider).is_some_and(|(_, b)| b.is_dynamic());
        if self.step_height <= 0.0 || ahead.abs() < 1e-4 || dynamic {
            return None;
        }
        let lift = self
            .cast(self.at, self.up * self.step_height)
            .map_or(self.step_height, |h| h.travel);
        let raised = self.at + self.up * lift;
        // Far enough that its foot finds the step.
        let ahead = Vec2::new(ahead.signum() * ahead.abs().max(1.0), 0.0);
        let forward = self.cast(raised, ahead).map_or(ahead.length(), |h| h.travel);
        if forward < 0.5 {
            return None;
        }
        let over = raised + ahead.normalize() * forward;
        let tread = self.cast(over, -self.up * lift)?;
        let gained = lift - tread.travel;
        let on = over - self.up * tread.travel;
        (gained > SKIN && self.floor(on, &tread).is_some()).then_some((on, tread))
    }

    fn body_of(&self, collider: rp::ColliderHandle) -> Option<(rp::RigidBodyHandle, &rp::RigidBody)> {
        let handle = self.colliders.get(collider)?.parent()?;
        Some((handle, self.bodies.get(handle)?))
    }

    /// How far the collider it stands on takes `point` along in this step:
    /// by the velocity of its body, or because the game put the body
    /// somewhere else.
    fn ride(&self, collider: rp::ColliderHandle, point: Vec2, dt: f32) -> Vec2 {
        let Some((_, body)) = self.body_of(collider) else {
            return Vec2::ZERO;
        };
        let own = &self.colliders[collider];
        let local = own.position_wrt_parent().copied().unwrap_or_default();
        let was = own.position().inverse_transform_point(to_rp(point));
        let now = (*body.position() * local).transform_point(was);
        let put = from_rp(now) - point;
        let ride = put + from_rp(body.velocity_at_point(now)) * dt;
        if ride.length() <= FARTHEST_MOVE {
            ride
        } else {
            Vec2::ZERO
        }
    }
}

/// `x` pixels along a surface with `normal`, uphill or down.
fn along(normal: Vec2, x: f32) -> Vec2 {
    if normal.y.abs() < 0.1 {
        return Vec2::ZERO;
    }
    Vec2::new(x, -x * normal.x / normal.y)
}

/// Who walks: a character of the world, or one that is only asked where it
/// would get to.
pub(super) struct Who<'a> {
    pub entity: Entity,
    /// Its own body, which it doesn't bump into.
    pub body: Option<rp::RigidBodyHandle>,
    pub groups: rp::InteractionGroups,
    pub shape: &'a dyn rp::Shape,
    /// Where its collider is when the step begins.
    pub start: rp::Pose,
    /// One-way colliders don't hold it.
    pub falls: bool,
}

/// Whether `who` meets `other`: always, unless it is one-way and the
/// character isn't on its solid side.
fn meets(
    links: &LinkTable<Link>,
    dropping: &[Dropping],
    bodies: &rp::RigidBodySet,
    who: &Who,
    other: &rp::Collider,
    dt: f32,
) -> bool {
    let (pose, shape) = (&who.start, who.shape);
    let platform = Entity::from_bits(other.user_data as u64);
    let Some(up) = links.get(platform).and_then(|l| one_way::side(&l.shape)) else {
        return true;
    };
    if who.falls || dropping.contains(&(who.entity, platform)) {
        return false;
    }
    let up = from_rp(other.position().rotation * to_rp(up));
    let reach = |shape: &dyn rp::Shape, pose: &rp::Pose, way: Vec2| {
        let point = shape.as_support_map()?.support_point(pose, to_rp(way));
        Some(from_rp(point).dot(up))
    };
    let (Some(feet), Some(top)) = (reach(shape, pose, -up), reach(other.shape(), other.position(), up)) else {
        return true;
    };
    // A platform rising into the feet since the last step still holds them.
    let speed = other
        .parent()
        .and_then(|b| bodies.get(b))
        .map_or(Vec2::ZERO, |b| from_rp(b.linvel()));
    let leeway = LEEWAY + speed.dot(up).abs() * dt;
    if feet >= top - leeway {
        return true;
    }
    // Over the lower part of a slope: above it, though not above its top.
    other.shape().as_convex_polygon().is_some()
        && shape_contact(pose, shape, other.position(), other.shape(), FARTHEST_MOVE)
            .ok()
            .flatten()
            .is_some_and(|c| c.dist >= -leeway && from_rp(c.normal2).dot(up) >= one_way::LEAN)
}

/// The body of a character: it alone moves it, and nothing turns it.
pub(super) fn body(rigid: RigidBody) -> RigidBody {
    RigidBody {
        kind: BodyKind::Kinematic,
        lock_rotation: true,
        ..rigid
    }
}

/// Moves every character: works out where it gets to this step against the
/// world as the last one left it, and gives its body the speed to go there.
pub(super) fn move_characters(physics: &mut Physics, world: &mut World, dt: f32) {
    if dt <= 0.0 {
        return;
    }
    let mut pushes = std::mem::take(&mut physics.pushes);
    world.query::<(Entity, &mut Character2D)>().for_each(|(e, c)| {
        let Some((body, moved)) = move_character(physics, e, c, dt, &mut pushes) else {
            return;
        };
        if let Some(body) = physics.world.bodies.get_mut(body) {
            // Below a ten-thousandth of a pixel it stands still, and sleeps.
            let moved = if moved.length() < 1e-4 { Vec2::ZERO } else { moved };
            let speed = to_rp(moved / dt);
            if body.linvel() != speed {
                body.set_linvel(speed, true);
            }
        }
    });
    for push in pushes.drain(..) {
        if let Some(body) = physics.world.bodies.get_mut(push.body) {
            body.apply_impulse_at_point(to_rp(push.impulse), to_rp(push.point), true);
        }
    }
    physics.pushes = pushes;
}

/// One character's step; its body and how far that moves.
fn move_character(
    physics: &Physics,
    e: Entity,
    c: &mut Character2D,
    dt: f32,
    pushes: &mut Vec<Push>,
) -> Option<(rp::RigidBodyHandle, Vec2)> {
    let link = physics.links.get(e)?;
    let body = physics.world.bodies.get(link.body)?;
    let own = physics.world.colliders.get(link.collider)?;
    let who = Who {
        entity: e,
        body: Some(link.body),
        groups: own.collision_groups(),
        shape: own.shape(),
        start: *body.position() * own.position_wrt_parent().copied().unwrap_or_default(),
        falls: false,
    };
    Some((link.body, walk(physics, &who, c, dt, pushes)))
}

/// One step of `who`; how far it gets.
pub(super) fn walk(physics: &Physics, who: &Who, c: &mut Character2D, dt: f32, pushes: &mut Vec<Push>) -> Vec2 {
    let world = &physics.world;
    let start = who.start;
    let solid = |_: rp::ColliderHandle, other: &rp::Collider| {
        meets(&physics.links, &physics.dropping, &world.bodies, who, other, dt)
    };
    let mut filter = rp::QueryFilter::default()
        .exclude_sensors()
        .groups(who.groups)
        .predicate(&solid);
    filter.exclude_rigid_body = who.body;
    let gravity = physics.gravity.y * c.gravity_scale;
    let mut walker = Walker {
        queries: world.query_pipeline_with_filter(filter),
        bodies: &world.bodies,
        colliders: &world.colliders,
        shape: who.shape,
        rotation: start.rotation,
        at: from_rp(start.translation),
        up: Vec2::new(0.0, if gravity == 0.0 { 0.0 } else { -gravity.signum() }),
        steepest: ponko_base::same_maths::cos(c.max_slope.min(std::f32::consts::FRAC_PI_2)),
        step_height: c.step_height,
    };
    let up = walker.up;
    crate::collision::check_max_slope(c.max_slope);
    if !c.velocity.is_finite() {
        c.velocity = Vec2::ZERO;
    }

    // What it wants: a jump, the fall, a walk along the ground.
    let stood = c.grounded && up != Vec2::ZERO;
    c.jumped = false;
    c.landed = false;
    c.wall = 0.0;
    let mut leaves = false;
    if c.jump_left >= 0.0 {
        if stood || c.coyote_left > 0.0 {
            c.velocity.y = up.y * c.jump_speed;
            c.jumped = true;
            leaves = stood;
            c.jump_left = -1.0;
            c.coyote_left = 0.0;
        } else {
            c.jump_left -= dt;
        }
    }
    let walks = stood && c.velocity.dot(up) <= 0.0;
    walker.free();
    let mut ground = None;
    let mut motion;
    if walks {
        c.velocity.y = 0.0;
        // Along the ground under it, so that it neither hops downhill nor
        // slows uphill.
        let under = walker.cast(walker.at, -up * (LOOK + SKIN));
        let normal = under.and_then(|h| walker.floor(walker.at, &h)).unwrap_or(up);
        motion = along(normal, c.velocity.x * dt);
    } else {
        let before = c.velocity;
        c.velocity.y += gravity * dt;
        let fall = -c.velocity.dot(up);
        if up != Vec2::ZERO && fall > c.max_fall_speed {
            c.velocity.y = -up.y * c.max_fall_speed;
        }
        // The way between the two speeds: a jump is as high at any tick rate.
        motion = (before + c.velocity) * 0.5 * dt;
    }

    // Move, and slide along what is in the way.
    let wanted = motion;
    for _ in 0..5 {
        let Some(hit) = walker.cast(walker.at, motion) else {
            walker.at += motion;
            break;
        };
        let length = motion.length();
        let rest = motion * (1.0 - hit.travel / length);
        walker.at += motion - rest;
        if up != Vec2::ZERO
            && c.velocity.dot(up) <= 0.0
            && let Some(normal) = walker.floor(walker.at, &hit)
        {
            ground = Some(hit);
            motion = along(normal, rest.x);
            continue;
        }
        if walks && let Some((on, tread)) = walker.step_up(rest.x, &hit) {
            motion = Vec2::new(rest.x - (on.x - walker.at.x), 0.0);
            walker.at = on;
            ground = Some(tread);
            if motion.x * rest.x <= 0.0 {
                break;
            }
            continue;
        }
        // A wall, a ceiling or a slope too steep to stand on.
        if hit.normal.x.abs() > 0.9 {
            c.wall = -hit.normal.x.signum();
        }
        let into = -c.velocity.dot(hit.normal);
        if c.push_mass > 0.0
            && into > 0.0
            && let Some((body, b)) = walker.body_of(hit.collider)
            && b.is_dynamic()
        {
            let missing = into + from_rp(b.velocity_at_point(to_rp(hit.point))).dot(hit.normal);
            if missing > 0.0 {
                let mass = b.mass() * c.push_mass / (b.mass() + c.push_mass);
                pushes.push(Push {
                    body,
                    impulse: -hit.normal * missing * mass,
                    point: hit.point,
                });
            }
        }
        let climbs = |v: Vec2| up != Vec2::ZERO && v.dot(up) > 0.0;
        let slid = rest - hit.normal * rest.dot(hit.normal);
        motion = if climbs(slid) && !climbs(rest) {
            Vec2::new(0.0, rest.y) // no way up a slope this steep
        } else {
            slid
        };
        if into > 0.0 {
            let slid = c.velocity + hit.normal * into;
            c.velocity = if climbs(slid) && !climbs(c.velocity) {
                Vec2::new(0.0, c.velocity.y)
            } else {
                slid
            };
        }
        if motion.dot(wanted) <= 0.0 {
            break; // in a corner
        }
    }

    // What it stands on now.
    if up != Vec2::ZERO && c.velocity.dot(up) <= 0.0 {
        let reach = if walks { c.snap_distance.max(SKIN) } else { SKIN };
        if let Some(hit) = walker.cast(walker.at, -up * (reach + SKIN))
            && walker.floor(walker.at, &hit).is_some()
        {
            walker.at -= up * hit.travel;
            ground = Some(hit);
        }
    } else {
        ground = None;
    }
    let before = std::mem::take(&mut c.ground_velocity);
    if let Some(hit) = ground {
        let normal = walker.floor(walker.at, &hit).unwrap_or(hit.normal);
        // Take it along with what it stands on.
        let ride = walker.ride(hit.collider, hit.point, dt);
        let under = world.colliders.get(hit.collider).and_then(|c| c.parent());
        let mut aside = filter;
        aside.predicate = None;
        let not_under = |h: rp::ColliderHandle, other: &rp::Collider| other.parent() != under && solid(h, other);
        let beside = Walker {
            queries: world.query_pipeline_with_filter(aside.predicate(&not_under)),
            ..walker
        };
        let blocked = beside.cast(walker.at, ride);
        walker.at += blocked.map_or(ride, |h| ride.normalize() * h.travel);
        c.ground_velocity = ride / dt;
        c.velocity.y = 0.0;
        if !stood {
            c.landed = true;
            c.velocity.x -= c.ground_velocity.x;
        }
        c.coyote_left = c.coyote_time;
        c.ground = world.colliders.get(hit.collider).map(|c| {
            let entity = Entity::from_bits(c.user_data as u64);
            Ground2D {
                entity,
                normal,
                surface: physics.surface(entity),
            }
        });
    } else {
        if stood {
            // It keeps the speed of what it leaves; a platform going down
            // doesn't weaken a jump.
            c.velocity.x += before.x;
            c.velocity += up * before.dot(up).max(0.0);
        }
        c.coyote_left = if leaves { 0.0 } else { (c.coyote_left - dt).max(0.0) };
        c.ground = None;
    }
    c.grounded = ground.is_some();
    walker.at - from_rp(start.translation)
}
