//! 2D physics from C (the `physics` feature, on by default): bodies and
//! colliders as components, a game setting, ray and overlap queries, impulses
//! and collision events. Without the feature every call here fails with an
//! error naming it.
use crate::types::{PonkoEntity, PonkoVec2};
#[cfg(feature = "physics")]
use crate::{CMirror, Kind, Mirror, invalid, mirror};
use crate::{Failure, PonkoGame, PonkoStatus, PonkoWorld};

/// How a body moves (`PonkoRigidBody::kind`).
/// ```
/// assert_eq!(ponko_ffi::PonkoBodyKind::PONKO_BODY_FIXED as u32, 1);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoBodyKind {
    /// Moved by gravity, forces and collisions.
    PONKO_BODY_DYNAMIC,
    /// Never moves (walls, ground).
    PONKO_BODY_FIXED,
    /// Moved only by you, through its transform or velocity.
    PONKO_BODY_KINEMATIC,
}

/// A collider's shape (`PonkoCollider::shape`).
/// ```
/// assert_eq!(ponko_ffi::PonkoShapeKind::PONKO_SHAPE_RECT as u32, 1);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoShapeKind {
    /// Uses `radius`.
    PONKO_SHAPE_CIRCLE,
    /// Uses `size` (width, height).
    PONKO_SHAPE_RECT,
    /// A vertical capsule: `height` from end to end, and `radius`.
    PONKO_SHAPE_CAPSULE,
    /// A convex polygon, set with `ponko_set_polygon_collider`; its corners
    /// come from `ponko_collider_points`. Reading one gives its bounding
    /// box size in `size`.
    PONKO_SHAPE_POLYGON,
}

/// The built-in `RigidBody` component: makes an entity a physics body (it
/// also needs a `PonkoCollider` and a `PonkoTransform2D`). Start from
/// `ponko_rigid_body(kind)`. Checked on spawn/set: an unknown kind or
/// negative damping is `PONKO_INVALID_ARGUMENT`. Not a query column.
/// ```
/// let b = ponko_ffi::ponko_rigid_body(ponko_ffi::PonkoBodyKind::PONKO_BODY_DYNAMIC as u32);
/// assert_eq!(b.gravity_scale, 1.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoRigidBody {
    /// A `PonkoBodyKind`.
    pub kind: u32,
    /// 1 normal, 0 floats, negative falls up.
    pub gravity_scale: f32,
    /// Slows movement down over time (air drag); 0 none.
    pub linear_damping: f32,
    /// Slows spinning down over time; 0 none.
    pub angular_damping: f32,
    /// Never rotates (characters).
    pub lock_rotation: bool,
    /// Continuous collision detection, so fast bodies don't pass through thin walls.
    pub ccd: bool,
    /// Its mass, instead of its collider's density × area; 0 (the default):
    /// from the density.
    pub mass: f32,
    /// Use `center_of_mass` instead of the collider's center.
    pub has_center_of_mass: bool,
    /// Its center of mass in its own frame, when `has_center_of_mass`.
    pub center_of_mass: PonkoVec2,
}

/// The built-in `Collider` component: the solid shape of a body, in pixels,
/// centered on the entity plus `offset`. Start from `ponko_collider_circle`,
/// `_rect` or `_capsule`. Checked on spawn/set: sizes must be positive,
/// density, friction and restitution not negative. Not a query column.
/// ```
/// let c = ponko_ffi::ponko_collider_circle(8.0);
/// assert_eq!((c.radius, c.density, c.friction), (8.0, 1.0, 0.5));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoCollider {
    /// A `PonkoShapeKind`.
    pub shape: u32,
    /// Circle and capsule radius.
    pub radius: f32,
    /// Capsule height, from end to end.
    pub height: f32,
    /// Rectangle width and height.
    pub size: PonkoVec2,
    /// Where the shape sits relative to the entity's position.
    pub offset: PonkoVec2,
    /// Mass per square pixel (mass = density × area).
    pub density: f32,
    /// 0 ice, 1 rubber.
    pub friction: f32,
    /// Bounciness: 0 none, 1 keeps all its speed.
    pub restitution: f32,
    /// Detects overlaps (collision events) but doesn't push.
    pub sensor: bool,
}

/// The built-in `Character2D` component: a hero or an enemy that runs and
/// jumps, shaped by the `PonkoCollider` next to it. Set `velocity.x` to walk
/// and call `ponko_character2d_jump`; read the rest after the step. Start from
/// `ponko_character2d()`. Not a query column.
/// ```
/// assert_eq!(ponko_ffi::ponko_character2d().gravity_scale, 1.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoCharacter2D {
    /// Pixels per second, relative to what it stands on: yours to set; the
    /// step adds gravity to `y`.
    pub velocity: PonkoVec2,
    /// 1 falls by gravity, 0 floats.
    pub gravity_scale: f32,
    /// The fastest it falls, pixels per second.
    pub max_fall_speed: f32,
    /// The steepest ground it walks on, radians.
    pub max_slope: f32,
    /// The highest step it walks up, pixels; 0 none.
    pub step_height: f32,
    /// How far down it follows the ground, pixels; 0 never.
    pub snap_distance: f32,
    /// How hard it pushes dynamic bodies, as a mass; 0 not at all.
    pub push_mass: f32,
    /// How long after leaving the ground a jump still works, seconds.
    pub coyote_time: f32,
    /// How long before landing a jump counts, seconds.
    pub jump_buffer: f32,
    /// Stands on something, as of the last step.
    pub grounded: bool,
    /// Landed in the last step.
    pub landed: bool,
    /// Jumped in the last step.
    pub jumped: bool,
    /// `ground` holds an entity.
    pub on_ground: bool,
    /// The side it pressed against a wall on: -1 left, 1 right, 0 none.
    pub wall: f32,
    /// What it stands on, if `on_ground`.
    pub ground: u64,
    /// The direction the ground faces there, if `on_ground`.
    pub ground_normal: PonkoVec2,
    /// What the ground is made of there (`ponko_surface_name`), 0 if nobody
    /// said.
    pub ground_surface: u32,
    /// How fast what it stands on moves.
    pub ground_velocity: PonkoVec2,
    /// Seconds left to jump after leaving the ground; the step counts it.
    pub coyote_left: f32,
    /// How fast the jump asked for is.
    pub jump_speed: f32,
    /// Seconds the jump asked for still counts; negative: none is.
    pub jump_left: f32,
}

/// The built-in `Velocity` component, in pixels and radians per second:
/// read it after a step, write it to set the speed. A plain value (same
/// layout as Rust's), so it works as a query column.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoVelocity>(), 12);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoVelocity {
    /// Pixels per second.
    pub linear: PonkoVec2,
    /// Radians per second.
    pub angular: f32,
}

/// What a ray hit (`ponko_ctx_cast_ray`).
/// ```
/// let h = ponko_ffi::PonkoRayHit::default();
/// assert_eq!(h.distance, 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoRayHit {
    /// Whose collider.
    pub entity: PonkoEntity,
    /// Where.
    pub point: PonkoVec2,
    /// The surface's outward direction at `point`.
    pub normal: PonkoVec2,
    /// From the ray's start to `point`.
    pub distance: f32,
}

/// Two colliders that started or stopped touching (`ponko_ctx_collisions`).
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoCollision>(), 20);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PonkoCollision {
    /// One entity.
    pub a: PonkoEntity,
    /// The other.
    pub b: PonkoEntity,
    /// One of them is a sensor (an overlap, not a contact).
    pub sensor: bool,
}

/// A body of this kind with default settings (gravity scale 1, no damping).
/// Unknown kinds give a dynamic body.
/// ```
/// let b = ponko_ffi::ponko_rigid_body(ponko_ffi::PonkoBodyKind::PONKO_BODY_FIXED as u32);
/// assert_eq!(b.kind, 1);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_rigid_body(kind: u32) -> PonkoRigidBody {
    PonkoRigidBody {
        kind: if kind <= PonkoBodyKind::PONKO_BODY_KINEMATIC as u32 {
            kind
        } else {
            0
        },
        gravity_scale: 1.0,
        linear_damping: 0.0,
        angular_damping: 0.0,
        lock_rotation: false,
        ccd: false,
        mass: 0.0,
        has_center_of_mass: false,
        center_of_mass: PonkoVec2 { x: 0.0, y: 0.0 },
    }
}

fn collider(shape: PonkoShapeKind) -> PonkoCollider {
    PonkoCollider {
        shape: shape as u32,
        radius: 0.0,
        height: 0.0,
        size: PonkoVec2::default(),
        offset: PonkoVec2::default(),
        density: 1.0,
        friction: 0.5,
        restitution: 0.0,
        sensor: false,
    }
}

/// A circle collider (density 1, friction 0.5, no bounce).
/// ```
/// assert_eq!(ponko_ffi::ponko_collider_circle(4.0).shape, 0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_collider_circle(radius: f32) -> PonkoCollider {
    PonkoCollider {
        radius,
        ..collider(PonkoShapeKind::PONKO_SHAPE_CIRCLE)
    }
}

/// A rectangle collider `size` wide and high.
/// ```
/// let c = ponko_ffi::ponko_collider_rect(ponko_ffi::PonkoVec2 { x: 4.0, y: 2.0 });
/// assert_eq!(c.size.y, 2.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_collider_rect(size: PonkoVec2) -> PonkoCollider {
    PonkoCollider {
        size,
        ..collider(PonkoShapeKind::PONKO_SHAPE_RECT)
    }
}

/// A vertical capsule collider (good for characters), `height` tall from
/// end to end.
/// ```
/// assert_eq!(ponko_ffi::ponko_collider_capsule(20.0, 5.0).height, 20.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_collider_capsule(height: f32, radius: f32) -> PonkoCollider {
    PonkoCollider {
        height,
        radius,
        ..collider(PonkoShapeKind::PONKO_SHAPE_CAPSULE)
    }
}

/// A 2D character with the default settings: slopes to 50 degrees, steps to
/// 4 pixels, 0.1 s of coyote time and jump buffer. Spawn it next to a
/// `PonkoCollider`, which is its shape.
/// ```
/// let c = ponko_ffi::ponko_character2d();
/// assert_eq!((c.step_height, c.grounded), (4.0, false));
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_character2d() -> PonkoCharacter2D {
    imp::default_character()
}

/// Asks `character` to jump at `speed` pixels per second in the next step: it
/// does if it stands on something or did a moment ago (`coyote_time`), else as
/// soon as it lands if that is soon (`jump_buffer`). Write the component back
/// afterwards. Null does nothing.
/// # Safety
/// `character` must be null or writable.
/// ```
/// let mut c = ponko_ffi::ponko_character2d();
/// unsafe { ponko_ffi::ponko_character2d_jump(&mut c, 320.0) };
/// assert_eq!(c.jump_speed, 320.0);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_character2d_jump(character: *mut PonkoCharacter2D, speed: f32) {
    // SAFETY: forwarded caller contract.
    if let Some(c) = unsafe { character.as_mut() } {
        c.jump_speed = speed;
        c.jump_left = c.jump_buffer.max(0.0);
    }
}

/// Gives `entity` a convex polygon collider: the convex hull of `count`
/// corners (3 to 8) at `points`, around the entity's position. `settings`
/// gives density, friction, restitution, sensor and offset (its shape is
/// ignored), e.g. `ponko_collider_circle(1)` for the defaults.
/// # Safety
/// Live world; `points` readable for `count` values.
/// ```
/// use ponko_ffi::*;
/// let tri = [PonkoVec2 { x: 0.0, y: 0.0 }, PonkoVec2 { x: 10.0, y: 0.0 }, PonkoVec2 { x: 0.0, y: 10.0 }];
/// let status = unsafe { ponko_set_polygon_collider(std::ptr::null_mut(), 0, tri.as_ptr(), 3, ponko_collider_circle(1.0)) };
/// assert_eq!(status, PonkoStatus::PONKO_INVALID_ARGUMENT); // no world
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_set_polygon_collider(
    world: *mut PonkoWorld,
    entity: u64,
    points: *const PonkoVec2,
    count: u32,
    settings: PonkoCollider,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::set_polygon(world, entity, points, count, settings) }
}

/// `entity`'s polygon corners: writes up to 8 into `out_points` and how
/// many into `*out_count` (0 if its collider isn't a polygon).
/// # Safety
/// Live world; `out_points` writable for 8 values; writable `out_count`.
/// ```
/// use ponko_ffi::*;
/// let mut points = [PonkoVec2 { x: 0.0, y: 0.0 }; 8];
/// let mut n = 0;
/// let status = unsafe { ponko_collider_points(std::ptr::null_mut(), 0, points.as_mut_ptr(), &mut n) };
/// assert_eq!(status, PonkoStatus::PONKO_INVALID_ARGUMENT); // no world
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_collider_points(
    world: *mut PonkoWorld,
    entity: u64,
    out_points: *mut PonkoVec2,
    out_count: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::polygon_points(world, entity, out_points, out_count) }
}

/// The id of the built-in `RigidBody` component (`PonkoRigidBody` in
/// spawn/get/set), registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_rigid_body_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_rigid_body_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::component(world, out_id, 0) }
}

/// The id of the built-in `Collider` component (`PonkoCollider` in
/// spawn/get/set), registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_collider_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_collider_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::component(world, out_id, 1) }
}

/// The id of the built-in `Character2D` component (`PonkoCharacter2D` in
/// spawn/get/set), registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_character2d_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_character2d_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::component(world, out_id, 3) }
}

/// The id of the built-in `Joint2D` component (`PonkoJoint2D` in
/// spawn/get/set), registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_joint2d_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_joint2d_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::component(world, out_id, 4) }
}

/// The id of the built-in `Velocity` component (`PonkoVelocity`, also as a
/// query column), registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_velocity_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_velocity_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::component(world, out_id, 2) }
}

/// Turns on 2D physics, pulling dynamic bodies by `gravity` (pixels/s²; y
/// is down). Adds the physics step as a simulation system at this point in
/// the order: add it after the systems that move things. Then entities with
/// a rigid body, a collider and a transform are simulated.
/// # Safety
/// `game` must be null or a live game.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_game_physics(std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_game_physics(game: *mut PonkoGame, gravity: PonkoVec2) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::game_physics(game, gravity) }
}

/// Changes gravity for every dynamic body.
/// # Safety
/// Live ctx, outside query callbacks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_gravity(std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_gravity(ctx: *mut crate::PonkoCtx, gravity: PonkoVec2) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::set_gravity(ctx, gravity) }
}

/// The first collider a ray from `origin` towards `direction` hits within
/// `max_distance`, as of the last physics step. `*out_found` says whether
/// anything was hit; `*out_hit` is written only then.
/// # Safety
/// Live ctx (inside a `ponko_query` callback too, not `ponko_query_par`); writable outputs.
/// ```
/// use ponko_ffi::*;
/// let (mut found, mut hit) = (false, PonkoRayHit::default());
/// let s = unsafe { ponko_ctx_cast_ray(std::ptr::null_mut(), Default::default(), Default::default(), 1.0, &mut found, &mut hit) };
/// assert_eq!(s, PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_cast_ray(
    ctx: *mut crate::PonkoCtx,
    origin: PonkoVec2,
    direction: PonkoVec2,
    max_distance: f32,
    out_found: *mut bool,
    out_hit: *mut PonkoRayHit,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::cast_ray(ctx, origin, direction, max_distance, out_found, out_hit) }
}

/// Entities whose collider contains `point`. Writes up to `capacity` of
/// them and sets `*out_count` to how many there are in total, so a
/// too-small buffer can be grown and the call repeated.
/// # Safety
/// Live ctx (inside a `ponko_query` callback too, not `ponko_query_par`); `out_entities` writable for `capacity`
/// entities (may be null if 0); writable count.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_physics_at(std::ptr::null_mut(), Default::default(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_physics_at(
    ctx: *mut crate::PonkoCtx,
    point: PonkoVec2,
    out_entities: *mut PonkoEntity,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::overlaps(ctx, point, None, out_entities, capacity, out_count) }
}

/// Like `ponko_ctx_physics_at`, for colliders overlapping a circle.
/// # Safety
/// As `ponko_ctx_physics_at`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_physics_in_circle(std::ptr::null_mut(), Default::default(), 1.0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_physics_in_circle(
    ctx: *mut crate::PonkoCtx,
    center: PonkoVec2,
    radius: f32,
    out_entities: *mut PonkoEntity,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::overlaps(ctx, center, Some(radius), out_entities, capacity, out_count) }
}

/// Pushes a dynamic body once (an explosion, a kick), in mass × pixels/s.
/// A velocity written in the same tick, before or after, is added to it.
/// `PONKO_NOT_FOUND` if nothing was pushed: `entity` isn't a physics body
/// (yet: bodies join at the next physics step), or is a fixed or kinematic
/// one.
/// # Safety
/// Live ctx, outside query callbacks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_apply_impulse(std::ptr::null_mut(), 0, Default::default()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_apply_impulse(
    ctx: *mut crate::PonkoCtx,
    entity: u64,
    impulse: PonkoVec2,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::apply_impulse(ctx, entity, impulse) }
}

/// The mass of a body (density × area). `PONKO_NOT_FOUND` if `entity`
/// isn't a physics body.
/// # Safety
/// Live ctx, outside query callbacks; writable output.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_body_mass(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_body_mass(
    ctx: *mut crate::PonkoCtx,
    entity: u64,
    out_mass: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::mass(ctx, entity, out_mass) }
}

/// Collisions this system hasn't seen yet, oldest first: `started` true for
/// pairs that started touching, false for pairs that stopped. `*out_count`
/// values at `*out_data`, valid until the system returns. Each system that
/// runs every tick sees each collision once. The 2D and the 3D physics step
/// both send them, so it works with either feature. It works inside
/// `ponko_query` callbacks (not `ponko_query_par`): read the array once in
/// the loop (a second read in the same system returns only newer pairs) and
/// check each entity the loop visits against it, with no call per pair.
///
/// Ownership: `out_data` receives a view of an array the engine owns, valid
/// until the system returns; never free it.
///
/// # Safety
/// Live ctx; writable outputs.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_collisions(std::ptr::null_mut(), true, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_collisions(
    ctx: *mut crate::PonkoCtx,
    started: bool,
    out_data: *mut *const PonkoCollision,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { collision_events::collisions(ctx, started, out_data, out_count) }
}

/// Collision events, sent by the 2D and the 3D physics step alike: read
/// with either feature (gl#122), inside `ponko_query` callbacks too.
#[cfg(any(feature = "physics", feature = "physics3d"))]
mod collision_events {
    use ponko::prelude::{CollisionStarted, CollisionStopped};

    use super::*;
    use crate::boundary;
    use crate::ctx::{events, out};

    const _: () = {
        // Collision events are handed to C in place.
        assert!(size_of::<PonkoCollision>() == size_of::<CollisionStarted>());
        assert!(align_of::<PonkoCollision>() == align_of::<CollisionStarted>());
        assert!(std::mem::offset_of!(PonkoCollision, a) == std::mem::offset_of!(CollisionStarted, a));
        assert!(std::mem::offset_of!(PonkoCollision, b) == std::mem::offset_of!(CollisionStarted, b));
        assert!(std::mem::offset_of!(PonkoCollision, sensor) == std::mem::offset_of!(CollisionStarted, sensor));
        assert!(size_of::<PonkoCollision>() == size_of::<CollisionStopped>());
        assert!(align_of::<PonkoCollision>() == align_of::<CollisionStopped>());
        assert!(std::mem::offset_of!(PonkoCollision, a) == std::mem::offset_of!(CollisionStopped, a));
        assert!(std::mem::offset_of!(PonkoCollision, b) == std::mem::offset_of!(CollisionStopped, b));
        assert!(std::mem::offset_of!(PonkoCollision, sensor) == std::mem::offset_of!(CollisionStopped, sensor));
    };

    pub(super) unsafe fn collisions(
        ctx: *mut crate::PonkoCtx,
        started: bool,
        out_data: *mut *const PonkoCollision,
        out_count: *mut usize,
    ) -> PonkoStatus {
        boundary(|| {
            if out_data.is_null() || out_count.is_null() {
                return Err(crate::invalid("output is null"));
            }
            // SAFETY: forwarded caller contract; both event types have
            // PonkoCollision's layout (asserted above), and the slice lives
            // in the events until the next send of its type, which only the
            // physics steps do, between systems.
            unsafe {
                let (ptr, len) = events(ctx, |ev| {
                    Ok(if started {
                        let s = ev.read::<CollisionStarted>();
                        (s.as_ptr().cast::<PonkoCollision>(), s.len())
                    } else {
                        let s = ev.read::<CollisionStopped>();
                        (s.as_ptr().cast::<PonkoCollision>(), s.len())
                    })
                })?;
                out(out_data, ptr)?;
                out(out_count, len)
            }
        })
    }
}

#[cfg(not(any(feature = "physics", feature = "physics3d")))]
mod collision_events {
    use super::*;

    pub(super) unsafe fn collisions(
        _: *mut crate::PonkoCtx,
        _: bool,
        _: *mut *const PonkoCollision,
        _: *mut usize,
    ) -> PonkoStatus {
        crate::boundary(|| {
            Err(crate::invalid(
                "ponko_ffi was built without the `physics` and `physics3d` features",
            ))
        })
    }
}

#[cfg(feature = "physics")]
mod imp {
    use std::cell::RefCell;

    use ponko::d2::Character;
    use ponko::d2::Collider;
    use ponko::d2::RigidBody;
    use ponko::d2::Shape;
    use ponko::d2::Velocity;
    use ponko::prelude::{BodyKind, Vec2};
    use ponko_ecs::Entity;

    use super::*;
    use crate::ctx::{collect, ctx_access, out, physics_read};
    use crate::game::{build, ok};
    use crate::types::to_c;
    use crate::{PonkoCtx, boundary, builtin, error};

    const _: () = {
        assert!(size_of::<PonkoVelocity>() == size_of::<Velocity>());
        assert!(align_of::<PonkoVelocity>() == align_of::<Velocity>());
        assert!(std::mem::offset_of!(PonkoVelocity, linear) == std::mem::offset_of!(Velocity, linear));
        assert!(std::mem::offset_of!(PonkoVelocity, angular) == std::mem::offset_of!(Velocity, angular));
    };

    fn non_negative(x: f32, what: &'static str) -> Result<f32, Failure> {
        if x >= 0.0 && x.is_finite() {
            Ok(x)
        } else {
            Err(invalid(what))
        }
    }
    fn positive(x: f32, what: &'static str) -> Result<f32, Failure> {
        if x > 0.0 && x.is_finite() {
            Ok(x)
        } else {
            Err(invalid(what))
        }
    }
    fn finite(v: PonkoVec2, what: &'static str) -> Result<Vec2, Failure> {
        if v.x.is_finite() && v.y.is_finite() {
            Ok(to_c(v))
        } else {
            Err(invalid(what))
        }
    }

    impl CMirror for RigidBody {
        type C = PonkoRigidBody;
        fn from_c(c: &PonkoRigidBody) -> Result<Self, Failure> {
            let kind = match c.kind {
                0 => BodyKind::Dynamic,
                1 => BodyKind::Fixed,
                2 => BodyKind::Kinematic,
                _ => return Err(invalid("unknown rigid body kind")),
            };
            if !c.gravity_scale.is_finite() {
                return Err(invalid("gravity scale must be finite"));
            }
            Ok(RigidBody {
                kind,
                gravity_scale: c.gravity_scale,
                linear_damping: non_negative(c.linear_damping, "damping must not be negative")?,
                angular_damping: non_negative(c.angular_damping, "damping must not be negative")?,
                lock_rotation: c.lock_rotation,
                ccd: c.ccd,
                mass: (non_negative(c.mass, "mass must not be negative")? > 0.0).then_some(c.mass),
                center_of_mass: match c.has_center_of_mass {
                    true => Some(finite(c.center_of_mass, "center of mass must be finite")?),
                    false => None,
                },
            })
        }
        fn to_c(&self) -> PonkoRigidBody {
            PonkoRigidBody {
                kind: match self.kind {
                    BodyKind::Dynamic => 0,
                    BodyKind::Fixed => 1,
                    BodyKind::Kinematic => 2,
                    _ => unreachable!("a new BodyKind needs a PonkoBodyKind"),
                },
                gravity_scale: self.gravity_scale,
                linear_damping: self.linear_damping,
                angular_damping: self.angular_damping,
                lock_rotation: self.lock_rotation,
                ccd: self.ccd,
                mass: self.mass.unwrap_or(0.0),
                has_center_of_mass: self.center_of_mass.is_some(),
                center_of_mass: to_c(self.center_of_mass.unwrap_or(Vec2::ZERO)),
            }
        }
    }

    impl CMirror for Character {
        type C = PonkoCharacter2D;
        fn from_c(c: &PonkoCharacter2D) -> Result<Self, Failure> {
            const AMOUNT: &str = "a character's settings must not be negative";
            if !c.gravity_scale.is_finite() {
                return Err(invalid("gravity scale must be finite"));
            }
            Ok(Character {
                velocity: finite(c.velocity, "velocity must be finite")?,
                gravity_scale: c.gravity_scale,
                max_fall_speed: non_negative(c.max_fall_speed, AMOUNT)?,
                max_slope: non_negative(c.max_slope, AMOUNT)?,
                step_height: non_negative(c.step_height, AMOUNT)?,
                snap_distance: non_negative(c.snap_distance, AMOUNT)?,
                push_mass: non_negative(c.push_mass, AMOUNT)?,
                coyote_time: non_negative(c.coyote_time, AMOUNT)?,
                jump_buffer: non_negative(c.jump_buffer, AMOUNT)?,
                grounded: c.grounded,
                landed: c.landed,
                jumped: c.jumped,
                wall: c.wall,
                ground: c.on_ground.then(|| ponko::d2::Ground {
                    entity: Entity::from_bits(c.ground),
                    normal: Vec2::new(c.ground_normal.x, c.ground_normal.y),
                    surface: ponko::collision::SurfaceId::from_raw(c.ground_surface),
                }),
                ground_velocity: Vec2::new(c.ground_velocity.x, c.ground_velocity.y),
                coyote_left: c.coyote_left,
                jump_speed: c.jump_speed,
                jump_left: c.jump_left,
            })
        }
        fn to_c(&self) -> PonkoCharacter2D {
            PonkoCharacter2D {
                velocity: to_c(self.velocity),
                gravity_scale: self.gravity_scale,
                max_fall_speed: self.max_fall_speed,
                max_slope: self.max_slope,
                step_height: self.step_height,
                snap_distance: self.snap_distance,
                push_mass: self.push_mass,
                coyote_time: self.coyote_time,
                jump_buffer: self.jump_buffer,
                grounded: self.grounded,
                landed: self.landed,
                jumped: self.jumped,
                on_ground: self.ground.is_some(),
                wall: self.wall,
                ground: self.ground.map_or(0, |g| g.entity.to_bits()),
                ground_normal: to_c(self.ground.map_or(Vec2::ZERO, |g| g.normal)),
                ground_surface: self.ground.map_or(0, |g| g.surface.to_raw()),
                ground_velocity: to_c(self.ground_velocity),
                coyote_left: self.coyote_left,
                jump_speed: self.jump_speed,
                jump_left: self.jump_left,
            }
        }
    }

    impl CMirror for Collider {
        type C = PonkoCollider;
        fn from_c(c: &PonkoCollider) -> Result<Self, Failure> {
            const SIZE: &str = "collider sizes must be positive";
            let shape = match c.shape {
                0 => Shape::Circle {
                    radius: positive(c.radius, SIZE)?,
                },
                1 => Shape::Rect {
                    size: Vec2::new(positive(c.size.x, SIZE)?, positive(c.size.y, SIZE)?),
                },
                2 => Shape::Capsule {
                    height: non_negative(c.height, SIZE)?,
                    radius: positive(c.radius, SIZE)?,
                },
                3 => return Err(invalid("polygon colliders are set with ponko_set_polygon_collider")),
                _ => return Err(invalid("unknown collider shape")),
            };
            const AMOUNT: &str = "density, friction and restitution must not be negative";
            Ok(Collider {
                shape,
                density: non_negative(c.density, AMOUNT)?,
                friction: non_negative(c.friction, AMOUNT)?,
                restitution: non_negative(c.restitution, AMOUNT)?,
                sensor: c.sensor,
                offset: finite(c.offset, "collider offset must be finite")?,
                // PonkoCollider has no groups: ponko_set_collider_groups sets them.
                layer: Default::default(),
                one_way: None,
            })
        }
        fn to_c(&self) -> PonkoCollider {
            let base = match self.shape {
                Shape::Circle { radius } => ponko_collider_circle(radius),
                Shape::Rect { size } => ponko_collider_rect(to_c(size)),
                Shape::Capsule { height, radius } => ponko_collider_capsule(height, radius),
                Shape::Polygon { .. } => {
                    let points = self.shape.points();
                    let lo = points.iter().fold(Vec2::splat(f32::INFINITY), |a, &p| a.min(p));
                    let hi = points.iter().fold(Vec2::splat(f32::NEG_INFINITY), |a, &p| a.max(p));
                    PonkoCollider {
                        size: to_c(hi - lo),
                        ..collider(PonkoShapeKind::PONKO_SHAPE_POLYGON)
                    }
                }
                _ => unreachable!("a new Shape needs a PonkoShapeKind"),
            };
            PonkoCollider {
                density: self.density,
                friction: self.friction,
                restitution: self.restitution,
                sensor: self.sensor,
                offset: to_c(self.offset),
                ..base
            }
        }
    }

    pub(super) unsafe fn set_polygon(
        world: *mut PonkoWorld,
        entity: u64,
        points: *const PonkoVec2,
        count: u32,
        settings: PonkoCollider,
    ) -> PonkoStatus {
        boundary(|| {
            let count = count as usize;
            if !(3..=ponko::d2::Shape::MAX_POLYGON_POINTS).contains(&count) {
                return Err(invalid("a polygon has 3 to 8 points"));
            }
            if points.is_null() {
                return Err(invalid("points is null"));
            }
            // SAFETY: caller supplies `count` readable points.
            let corners: Vec<Vec2> = unsafe { std::slice::from_raw_parts(points, count) }
                .iter()
                .map(|p| Vec2::new(p.x, p.y))
                .collect();
            if !corners.iter().all(|p| p.is_finite()) {
                return Err(invalid("polygon points must be finite"));
            }
            // The other settings are checked like any collider's.
            let mut c = Collider::from_c(&PonkoCollider {
                shape: PonkoShapeKind::PONKO_SHAPE_CIRCLE as u32,
                radius: 1.0,
                ..settings
            })?;
            c.shape = Collider::polygon(&corners).shape;
            // SAFETY: forwarded caller contract.
            unsafe {
                crate::access(world, |w, _| {
                    if w.insert(Entity::from_bits(entity), c) {
                        Ok(())
                    } else {
                        Err(error(PonkoStatus::PONKO_NOT_FOUND, "no such entity"))
                    }
                })
            }
        })
    }

    pub(super) unsafe fn polygon_points(
        world: *mut PonkoWorld,
        entity: u64,
        out_points: *mut PonkoVec2,
        out_count: *mut u32,
    ) -> PonkoStatus {
        boundary(|| {
            if out_points.is_null() {
                return Err(invalid("output is null"));
            }
            // SAFETY: forwarded caller contract.
            unsafe {
                let corners = crate::access(world, |w, _| {
                    let c = w
                        .get::<Collider>(Entity::from_bits(entity))
                        .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity or collider not found"))?;
                    Ok(c.shape.points().to_vec())
                })?;
                for (i, p) in corners.iter().enumerate() {
                    out_points.add(i).write(to_c(*p));
                }
                out(out_count, corners.len() as u32)
            }
        })
    }

    static RIGID_BODY: Mirror = mirror::<RigidBody>();
    static COLLIDER: Mirror = mirror::<Collider>();
    static CHARACTER: Mirror = mirror::<Character>();
    static JOINT: Mirror = mirror::<ponko::d2::Joint>();

    pub(super) fn default_character() -> PonkoCharacter2D {
        Character::default().to_c()
    }

    pub(crate) fn kind(t: std::any::TypeId) -> Option<Kind> {
        use std::any::TypeId;
        if t == TypeId::of::<RigidBody>() {
            Some(Kind::Mirror(&RIGID_BODY))
        } else if t == TypeId::of::<Collider>() {
            Some(Kind::Mirror(&COLLIDER))
        } else if t == TypeId::of::<Character>() {
            Some(Kind::Mirror(&CHARACTER))
        } else if t == TypeId::of::<ponko::d2::Joint>() {
            Some(Kind::Mirror(&JOINT))
        } else if t == TypeId::of::<Velocity>() {
            // repr(C), layout checked against PonkoVelocity; any bits are valid.
            Some(Kind::Plain)
        } else {
            None
        }
    }

    pub(super) unsafe fn component(world: *mut PonkoWorld, out_id: *mut u32, which: u8) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        unsafe {
            match which {
                0 => builtin::<RigidBody>(world, out_id),
                1 => builtin::<Collider>(world, out_id),
                3 => builtin::<Character>(world, out_id),
                4 => builtin::<ponko::d2::Joint>(world, out_id),
                _ => builtin::<Velocity>(world, out_id),
            }
        }
    }

    pub(super) unsafe fn game_physics(game: *mut PonkoGame, gravity: PonkoVec2) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        unsafe {
            build(game, |g| match finite(gravity, "gravity must be finite") {
                Ok(gravity) => ok(g.physics(gravity)),
                Err(f) => (g, Err(f)),
            })
        }
    }

    pub(super) unsafe fn set_gravity(ctx: *mut PonkoCtx, gravity: PonkoVec2) -> PonkoStatus {
        boundary(|| {
            let gravity = finite(gravity, "gravity must be finite")?;
            // SAFETY: forwarded caller contract.
            unsafe {
                ctx_access(ctx, |c| {
                    c.physics.set_gravity(gravity);
                    Ok(())
                })
            }
        })
    }

    pub(super) unsafe fn cast_ray(
        ctx: *mut PonkoCtx,
        origin: PonkoVec2,
        direction: PonkoVec2,
        max_distance: f32,
        out_found: *mut bool,
        out_hit: *mut PonkoRayHit,
    ) -> PonkoStatus {
        boundary(|| {
            if out_found.is_null() || out_hit.is_null() {
                return Err(invalid("output is null"));
            }
            // SAFETY: forwarded caller contract.
            let hit = unsafe {
                physics_read(ctx, |p| {
                    // The C call has no filter: it sees sensors too.
                    let sensors = ponko::d2::QueryFilter::default().with_sensors();
                    Ok(p.cast_ray(to_c(origin), to_c(direction), max_distance, sensors))
                })?
            };
            // SAFETY: checked non-null; the caller supplies writable outputs.
            unsafe {
                if let Some(h) = hit {
                    out_hit.write(PonkoRayHit {
                        entity: to_c(h.entity),
                        point: to_c(h.point),
                        normal: to_c(h.normal),
                        distance: h.distance,
                    });
                }
                out(out_found, hit.is_some())
            }
        })
    }

    thread_local! {
        /// Reused between overlap queries, so they don't allocate each time.
        static FOUND: RefCell<Vec<Entity>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) unsafe fn overlaps(
        ctx: *mut PonkoCtx,
        at: PonkoVec2,
        radius: Option<f32>,
        out_entities: *mut PonkoEntity,
        capacity: usize,
        out_count: *mut usize,
    ) -> PonkoStatus {
        boundary(|| {
            FOUND.with_borrow_mut(|found| {
                // SAFETY: forwarded caller contract.
                unsafe {
                    physics_read(ctx, |p| {
                        // The C calls have no filter: they see sensors too.
                        let sensors = ponko::d2::QueryFilter::default().with_sensors();
                        match radius {
                            None => p.overlap_point(to_c(at), sensors, found),
                            Some(r) => p.overlap_circle(to_c(at), r, sensors, found),
                        }
                        Ok(())
                    })?;
                    let mut n = 0;
                    collect(out_entities, capacity, out_count, &mut n, |sink| {
                        for &e in found.iter() {
                            sink.push(to_c(e));
                        }
                    })
                }
            })
        })
    }

    pub(super) unsafe fn apply_impulse(ctx: *mut PonkoCtx, entity: u64, impulse: PonkoVec2) -> PonkoStatus {
        boundary(|| {
            let impulse = finite(impulse, "impulse must be finite")?;
            // SAFETY: forwarded caller contract.
            let applied =
                unsafe { ctx_access(ctx, |c| Ok(c.physics.apply_impulse(Entity::from_bits(entity), impulse)))? };
            if applied {
                Ok(())
            } else {
                Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity is not a physics body"))
            }
        })
    }

    pub(super) unsafe fn mass(ctx: *mut PonkoCtx, entity: u64, out_mass: *mut f32) -> PonkoStatus {
        boundary(|| {
            // SAFETY: forwarded caller contract.
            let mass = unsafe { ctx_access(ctx, |c| Ok(c.physics.mass(Entity::from_bits(entity))))? }
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity is not a physics body"))?;
            // SAFETY: forwarded caller contract.
            unsafe { out(out_mass, mass) }
        })
    }
}

#[cfg(not(feature = "physics"))]
mod imp {
    //! Without the feature: every call fails, saying why.
    use super::*;
    use crate::{Kind, PonkoCtx, boundary, invalid};

    fn off() -> Result<(), Failure> {
        Err(invalid("ponko_ffi was built without the `physics` feature"))
    }
    pub(crate) fn kind(_: std::any::TypeId) -> Option<Kind> {
        None
    }
    pub(super) unsafe fn component(_: *mut PonkoWorld, _: *mut u32, _: u8) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn game_physics(_: *mut PonkoGame, _: PonkoVec2) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn set_polygon(
        _: *mut PonkoWorld,
        _: u64,
        _: *const PonkoVec2,
        _: u32,
        _: PonkoCollider,
    ) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn polygon_points(_: *mut PonkoWorld, _: u64, _: *mut PonkoVec2, _: *mut u32) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn set_gravity(_: *mut PonkoCtx, _: PonkoVec2) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn cast_ray(
        _: *mut PonkoCtx,
        _: PonkoVec2,
        _: PonkoVec2,
        _: f32,
        _: *mut bool,
        _: *mut PonkoRayHit,
    ) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn overlaps(
        _: *mut PonkoCtx,
        _: PonkoVec2,
        _: Option<f32>,
        _: *mut PonkoEntity,
        _: usize,
        _: *mut usize,
    ) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn apply_impulse(_: *mut PonkoCtx, _: u64, _: PonkoVec2) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn mass(_: *mut PonkoCtx, _: u64, _: *mut f32) -> PonkoStatus {
        boundary(off)
    }
}

pub(crate) use imp::kind;
