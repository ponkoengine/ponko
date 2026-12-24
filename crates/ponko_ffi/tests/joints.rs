//! 3D joints from C (one body pair per joint kind), the capsule cast and box
//! and capsule overlap queries, and heightfields for finding the ground on
//! the CPU. Headless, with 3D physics stepping.
#![cfg(feature = "physics3d")]
#[path = "common/short.rs"]
mod short;
use ponko_ffi::*;
use short::query_filter;
use std::ffi::c_void;
use std::ptr::null_mut;

use PonkoJointMotionKind::*;
use PonkoStatus::*;

const OK: PonkoStatus = PONKO_OK;
const BAD: PonkoStatus = PONKO_INVALID_ARGUMENT;

fn v3(x: f32, y: f32, z: f32) -> PonkoVec3 {
    PonkoVec3 { x, y, z }
}

fn value<T>(component: u32, v: &T) -> PonkoValue {
    PonkoValue {
        component,
        data: (v as *const T).cast(),
        size: size_of::<T>(),
    }
}

fn kinds(j: &PonkoJoint3D) -> [PonkoJointMotionKind; 6] {
    j.axes.map(|a| a.kind)
}

#[test]
fn each_joint_kind_locks_the_axes_it_should() {
    let (a, b) = (3, 4);
    let fixed = ponko_joint3d_fixed(a, b);
    assert_eq!((fixed.body_a, fixed.body_b), (a, b));
    assert_eq!(kinds(&fixed), [PONKO_JOINT_LOCKED; 6]);
    assert_eq!(
        kinds(&ponko_joint3d_ball(a, b)),
        [
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_FREE,
            PONKO_JOINT_FREE,
            PONKO_JOINT_FREE
        ]
    );
    assert_eq!(
        kinds(&ponko_joint3d_hinge(a, b)),
        [
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_FREE,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED
        ]
    );
    assert_eq!(
        kinds(&ponko_joint3d_slider(a, b)),
        [
            PONKO_JOINT_FREE,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED,
            PONKO_JOINT_LOCKED
        ]
    );
    let generic = ponko_joint3d_generic(a, b);
    assert_eq!(kinds(&generic), [PONKO_JOINT_FREE; 6]);
    // Every kind starts without motors, without contact between its bodies,
    // with no swing cone, and with its frames left to work out.
    for j in [fixed, generic, ponko_joint3d_hinge(a, b)] {
        assert!(j.drives.iter().all(|d| !d.enabled));
        assert!(!j.contacts_enabled);
        assert_eq!(j.swing_cone, -1.0);
        assert!(!j.has_frame_a && !j.has_frame_b);
        assert_eq!(j.frame_b.rotation.w, 1.0);
    }
    let all = ponko_collision_groups_all();
    assert_eq!((all.memberships, all.filter), (u32::MAX, u32::MAX));
}

#[test]
fn joints_in_2d_have_the_same_kinds_and_read_back() {
    let (free, locked) = (PONKO_JOINT_FREE, PONKO_JOINT_LOCKED);
    let kinds = |j: PonkoJoint2D| (j.axes.map(|a| a.kind), j.distance.kind);
    assert_eq!(kinds(ponko_joint2d_fixed(3, 4)), ([locked; 3], free));
    assert_eq!(kinds(ponko_joint2d_hinge(3, 4)), ([locked, locked, free], free));
    assert_eq!(kinds(ponko_joint2d_slider(3, 4)), ([free, locked, locked], free));
    assert_eq!(kinds(ponko_joint2d_generic(3, 4)), ([free; 3], free));
    assert_eq!(kinds(ponko_joint2d_distance(3, 4)), ([free; 3], locked));
    assert_eq!(ponko_joint3d_distance(3, 4).distance.kind, locked);
    let rope = ponko_joint3d_rope(3, 4, 2.0).distance;
    assert_eq!((rope.kind, rope.min, rope.max), (PONKO_JOINT_LIMITED, 0.0, 2.0));

    let mut written = ponko_joint2d_rope(3, 4, 80.0);
    written.has_frame_b = true;
    written.frame_b.position = PonkoVec2 { x: 5.0, y: 6.0 };
    written.axis = PonkoVec2 { x: 0.0, y: 1.0 };
    written.drives[2] = PonkoJointDrive {
        enabled: true,
        target_position: 0.0,
        target_velocity: 3.0,
        stiffness: 0.0,
        damping: 10.0,
        max_force: f32::INFINITY,
    };
    unsafe {
        let w = ponko_world_new();
        let mut joint = 0u32;
        assert_eq!(ponko_joint2d_component(w, &mut joint), OK);
        let mut e = 0u64;
        assert_eq!(ponko_spawn(w, &value(joint, &written), 1, &mut e), OK);
        let mut back = ponko_joint2d_fixed(0, 0);
        let size = size_of::<PonkoJoint2D>();
        assert_eq!(ponko_get(w, e, joint, (&raw mut back).cast(), size), OK);
        assert_eq!(back, written);
        written.distance.min = 90.0;
        assert_eq!(ponko_set(w, e, joint, (&raw const written).cast(), size), BAD);
        assert_eq!(ponko_world_free(w), OK);
    }
}

#[derive(Default)]
struct Joints {
    transform: u32,
    body: u32,
    collider: u32,
    velocity: u32,
    joint: u32,
    /// The jointed body of each pair, in the order of `NAMES`.
    bodies: [u64; 5],
    pivots: [PonkoVec3; 5],
    /// The entity of the generic joint, despawned during the run.
    generic_joint: u64,
    counts: Vec<usize>,
}

const NAMES: [&str; 5] = ["fixed", "hinge", "slider", "ball", "generic"];

unsafe fn ids(w: *mut PonkoWorld, j: &mut Joints) {
    unsafe {
        assert_eq!(ponko_transform3d_component(w, &mut j.transform), OK);
        assert_eq!(ponko_rigid_body3d_component(w, &mut j.body), OK);
        assert_eq!(ponko_collider3d_component(w, &mut j.collider), OK);
        assert_eq!(ponko_velocity3d_component(w, &mut j.velocity), OK);
        assert_eq!(ponko_joint3d_component(w, &mut j.joint), OK);
    }
}

/// A pair: an anchor held in place at `anchor`, and a ball at `ball` with this velocity.
unsafe fn pair(ctx: *mut PonkoCtx, j: &Joints, anchor: PonkoVec3, ball: PonkoVec3, velocity: PonkoVec3) -> (u64, u64) {
    unsafe {
        let w = ponko_ctx_world(ctx);
        let shape = ponko_collider3d_sphere(0.2);
        let at = ponko_transform3d_at(anchor);
        let fixed = ponko_rigid_body3d(PonkoBodyKind::PONKO_BODY_FIXED as u32);
        let parts = [
            value(j.transform, &at),
            value(j.body, &fixed),
            value(j.collider, &shape),
        ];
        let mut a = 0u64;
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, &mut a), OK);

        let at = ponko_transform3d_at(ball);
        let dynamic = ponko_rigid_body3d(PonkoBodyKind::PONKO_BODY_DYNAMIC as u32);
        let moving = PonkoVelocity3D {
            linear: velocity,
            angular: v3(0.0, 0.0, 0.0),
        };
        let parts = [
            value(j.transform, &at),
            value(j.body, &dynamic),
            value(j.collider, &shape),
            value(j.velocity, &moving),
        ];
        let mut b = 0u64;
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 4, &mut b), OK);
        (a, b)
    }
}

unsafe fn join(ctx: *mut PonkoCtx, j: &Joints, joint: PonkoJoint3D) -> u64 {
    unsafe {
        let part = value(j.joint, &joint);
        let mut e = 0u64;
        assert_eq!(ponko_spawn(ponko_ctx_world(ctx), &part, 1, &mut e), OK);
        e
    }
}

unsafe extern "C" fn setup(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let j = &mut *user.cast::<Joints>();
        ids(ponko_ctx_world(ctx), j);
        let rest = v3(0.0, 0.0, 0.0);

        // Fixed: the ball hangs 1 m below its anchor and stays there, though
        // gravity pulls it.
        let (a, b) = pair(ctx, j, v3(0.0, 20.0, 0.0), v3(0.0, 19.0, 0.0), rest);
        join(ctx, j, ponko_joint3d_fixed(a, b));
        (j.bodies[0], j.pivots[0]) = (b, v3(0.0, 20.0, 0.0));

        // A hinge around x. The ball starts level with its pivot,
        // 1 m out along z, and swings down in the y-z plane.
        let (a, b) = pair(ctx, j, v3(10.0, 20.0, 0.0), v3(10.0, 20.0, 1.0), rest);
        let mut joint = ponko_joint3d_hinge(a, b);
        joint.frame_b = ponko_transform3d_at(v3(0.0, 0.0, -1.0));
        joint.has_frame_b = true; // the other one is worked out from it
        join(ctx, j, joint);
        (j.bodies[1], j.pivots[1]) = (b, v3(10.0, 20.0, 0.0));

        // A slider along x. Thrown along x it slides; gravity can't pull it down.
        let (a, b) = pair(ctx, j, v3(20.0, 20.0, 0.0), v3(20.0, 20.0, 0.0), v3(2.0, 0.0, 0.0));
        join(ctx, j, ponko_joint3d_slider(a, b));
        (j.bodies[2], j.pivots[2]) = (b, v3(20.0, 20.0, 0.0));

        // A ball joint: a ball on a 1 m rod, thrown sideways, swings on a sphere around its anchor.
        let (a, b) = pair(ctx, j, v3(30.0, 20.0, 0.0), v3(30.0, 19.0, 0.0), v3(3.0, 0.0, 0.0));
        let mut joint = ponko_joint3d_ball(a, b);
        joint.frame_b = ponko_transform3d_at(v3(0.0, 1.0, 0.0));
        joint.has_frame_b = true;
        join(ctx, j, joint);
        (j.bodies[3], j.pivots[3]) = (b, v3(30.0, 20.0, 0.0));

        // Generic with every axis free: no constraint at all, so the ball falls.
        let (a, b) = pair(ctx, j, v3(40.0, 20.0, 0.0), v3(40.0, 19.0, 0.0), rest);
        j.generic_joint = join(ctx, j, ponko_joint3d_generic(a, b));
        (j.bodies[4], j.pivots[4]) = (b, v3(40.0, 20.0, 0.0));
    }
}

unsafe extern "C" fn count(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let j = &mut *user.cast::<Joints>();
        let mut n = 99;
        assert_eq!(ponko_ctx_physics3d_joint_count(ctx, &mut n), OK);
        j.counts.push(n);
        // Despawning a joint removes it from the physics world at the next step.
        if ponko_ctx_sim_tick(ctx) == 5 {
            assert_eq!(ponko_despawn(ponko_ctx_world(ctx), j.generic_joint), OK);
        }
    }
}

fn position(world: *mut PonkoWorld, j: &Joints, e: u64) -> PonkoVec3 {
    unsafe {
        let mut t = ponko_transform3d_at(v3(0.0, 0.0, 0.0));
        let size = size_of::<PonkoTransform3D>();
        assert_eq!(ponko_get(world, e, j.transform, (&raw mut t).cast(), size), OK);
        t.position
    }
}

fn distance(a: PonkoVec3, b: PonkoVec3) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

#[test]
fn a_joint_reads_back_from_the_world_as_it_was_written() {
    unsafe {
        let w = ponko_world_new();
        let mut joint = 0u32;
        assert_eq!(ponko_joint3d_component(w, &mut joint), OK);

        // Every motion kind, a drive on two axes, contacts on and a swing
        // cone: everything the C struct can say.
        let mut written = ponko_joint3d_generic(7, 9);
        written.frame_a = ponko_transform3d_at(v3(1.0, 2.0, 3.0));
        written.frame_b = ponko_transform3d_at(v3(0.0, -1.0, 0.5));
        (written.has_frame_a, written.has_frame_b) = (true, true);
        written.axis = v3(0.0, 1.0, 0.0);
        written.distance = PonkoJointMotion {
            kind: PONKO_JOINT_LIMITED,
            min: 0.5,
            max: 2.0,
        };
        written.axes[0].kind = PONKO_JOINT_LOCKED;
        written.axes[1] = PonkoJointMotion {
            kind: PONKO_JOINT_LIMITED,
            min: -0.5,
            max: 0.75,
        };
        written.axes[3] = PonkoJointMotion {
            kind: PONKO_JOINT_LIMITED,
            min: -1.0,
            max: 1.0,
        };
        written.drives[1] = PonkoJointDrive {
            enabled: true,
            target_position: 0.25,
            target_velocity: 1.5,
            stiffness: 40.0,
            damping: 2.0,
            max_force: 100.0,
        };
        written.drives[5] = PonkoJointDrive {
            enabled: true,
            target_position: 0.0,
            target_velocity: -3.0,
            stiffness: 0.0,
            damping: 5.0,
            max_force: 0.0,
        };
        written.contacts_enabled = true;
        written.swing_cone = 0.6;

        let mut e = 0u64;
        assert_eq!(ponko_spawn(w, &value(joint, &written), 1, &mut e), OK);
        let mut back = ponko_joint3d_fixed(0, 0);
        let n = size_of::<PonkoJoint3D>();
        assert_eq!(ponko_get(w, e, joint, (&raw mut back).cast(), n), OK);
        assert_eq!(back, written);

        // No swing cone reads back as a negative cone, and free and locked
        // axes as their kind only: a free axis' leftover limits are dropped.
        let mut plain = ponko_joint3d_ball(7, 9);
        plain.swing_cone = -1.0;
        plain.axes[4].min = -2.0;
        plain.axes[4].max = 2.0;
        let mut e = 0u64;
        assert_eq!(ponko_spawn(w, &value(joint, &plain), 1, &mut e), OK);
        assert_eq!(ponko_get(w, e, joint, (&raw mut back).cast(), n), OK);
        assert_eq!(back.swing_cone, -1.0);
        assert_eq!(kinds(&back), kinds(&plain));
        assert_eq!((back.axes[4].min, back.axes[4].max), (0.0, 0.0));
        assert!(back.drives.iter().all(|d| !d.enabled));

        // A size that isn't the struct's is refused, and nothing is written.
        let before = back;
        assert_eq!(ponko_get(w, e, joint, (&raw mut back).cast(), n - 4), BAD);
        assert_eq!(back, before);
        assert_eq!(ponko_world_free(w), OK);
    }
}

#[test]
fn bodies_move_as_their_joint_allows() {
    let mut j = Joints::default();
    let user = (&raw mut j).cast::<c_void>();
    let mut world = null_mut();
    unsafe {
        let g = ponko_game_new(c"joints".as_ptr(), 1, 1);
        assert_eq!(ponko_game_fixed_hz(g, 60), OK);
        assert_eq!(ponko_game_physics3d(g, v3(0.0, -9.81, 0.0)), OK);
        assert_eq!(ponko_game_sim_system(g, c"count".as_ptr(), 1, Some(count), user), OK);
        assert_eq!(ponko_game_run_headless(g, 60, Some(setup), user, &mut world), OK);
    }
    let at: Vec<PonkoVec3> = j.bodies.iter().map(|&b| position(world, &j, b)).collect();
    let name = |i: usize| NAMES[i];
    let free_fall = 0.5 * 9.81 * 1.0;
    // Fixed: the ball is where it hung (a free ball would be 4.9 m lower).
    assert!(
        distance(at[0], v3(0.0, 19.0, 0.0)) < 0.1,
        "{}: {:?}",
        name(0),
        (at[0].x, at[0].y, at[0].z)
    );
    // Revolute: stayed in the plane of the hinge, on its circle, and swung down.
    let p = j.pivots[1];
    assert!((at[1].x - p.x).abs() < 0.05, "{}: x {}", name(1), at[1].x);
    assert!(
        (distance(at[1], p) - 1.0).abs() < 0.1,
        "{}: {} from its pivot",
        name(1),
        distance(at[1], p)
    );
    assert!(at[1].y < p.y - 0.05, "{}: y {}", name(1), at[1].y);
    // Prismatic: slid along x, and neither fell nor drifted sideways.
    let p = j.pivots[2];
    assert!(at[2].x > p.x + 1.0, "{}: x {}", name(2), at[2].x);
    assert!(
        (at[2].y - p.y).abs() < 0.05 && (at[2].z - p.z).abs() < 0.05,
        "{}: {:?}",
        name(2),
        (at[2].x, at[2].y, at[2].z)
    );
    // Spherical: swung off its hanging spot (a free throw would be 3 m away by now), and still 1 m from the anchor.
    let p = j.pivots[3];
    assert!(
        (distance(at[3], p) - 1.0).abs() < 0.1,
        "{}: {} from its anchor",
        name(3),
        distance(at[3], p)
    );
    assert!((at[3].x - p.x).abs() > 0.1, "{}: x {}", name(3), at[3].x);
    // Generic with nothing locked: free fall.
    assert!(
        (at[4].y - (19.0 - free_fall)).abs() < 0.3 && at[4].y < 15.0,
        "{}: y {}",
        name(4),
        at[4].y
    );
    // The world counted the five joints, then four after one was despawned.
    assert_eq!(*j.counts.last().unwrap(), 4, "{:?}", j.counts);
    assert!(j.counts[2..5].iter().all(|&n| n == 5), "{:?}", j.counts);
    unsafe {
        ponko_world_free(world);
    }
}

#[test]
fn the_joint_count_is_an_error_without_a_context_or_a_place_to_write() {
    unsafe {
        let mut n = 0;
        assert_eq!(ponko_ctx_physics3d_joint_count(null_mut(), &mut n), BAD);
    }
}

// ---- shape queries ----------------------------------------------------------------

#[derive(Default)]
struct Queries {
    transform: u32,
    body: u32,
    collider: u32,
    wall: u64,
    post: u64,
    sensor: u64,
    cast_hit: Option<PonkoHit3D>,
    cast_miss: bool,
    box_hits: Vec<u64>,
    box_total: usize,
    box_turned: Vec<u64>,
    capsule_hits: Vec<u64>,
    capsule_miss: usize,
    asked: bool,
}

unsafe fn solid(ctx: *mut PonkoCtx, q: &Queries, at: PonkoVec3, shape: PonkoCollider3D) -> u64 {
    unsafe {
        let t = ponko_transform3d_at(at);
        let fixed = ponko_rigid_body3d(PonkoBodyKind::PONKO_BODY_FIXED as u32);
        let parts = [value(q.transform, &t), value(q.body, &fixed), value(q.collider, &shape)];
        let mut e = 0u64;
        assert_eq!(ponko_spawn(ponko_ctx_world(ctx), parts.as_ptr(), 3, &mut e), OK);
        e
    }
}

unsafe extern "C" fn build(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let q = &mut *user.cast::<Queries>();
        let w = ponko_ctx_world(ctx);
        assert_eq!(ponko_transform3d_component(w, &mut q.transform), OK);
        assert_eq!(ponko_rigid_body3d_component(w, &mut q.body), OK);
        assert_eq!(ponko_collider3d_component(w, &mut q.collider), OK);
        // A wall 1 m thick at x = 10, 10 m tall and wide; a thin post at x = -6.
        q.wall = solid(ctx, q, v3(10.0, 0.0, 0.0), ponko_collider3d_box(v3(1.0, 10.0, 10.0)));
        q.post = solid(ctx, q, v3(-6.0, 0.0, 0.0), ponko_collider3d_box(v3(0.5, 4.0, 0.5)));
        // A sensor at the origin: seen only when the filter asks for sensors.
        let mut sensor = ponko_collider3d_sphere(1.0);
        sensor.sensor = true;
        q.sensor = solid(ctx, q, v3(0.0, 0.0, 0.0), sensor);
    }
}

unsafe extern "C" fn ask(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let q = &mut *user.cast::<Queries>();
        if ponko_ctx_sim_tick(ctx) != 1 {
            return;
        }
        let filter = query_filter();
        let bits = |list: &[PonkoEntity], n: usize| -> Vec<u64> {
            let mut v: Vec<u64> = list[..n.min(list.len())]
                .iter()
                .map(|e| ponko_entity_bits(*e))
                .collect();
            v.sort();
            v
        };

        // A capsule 3 m tall and 0.5 m wide
        // flies along +x from the origin and hits the wall's face at x = 9.5.
        let (mut found, mut hit) = (false, PonkoHit3D::default());
        assert_eq!(
            ponko_ctx_cast_capsule3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                v3(1.0, 0.0, 0.0),
                30.0,
                &filter,
                &mut found,
                &mut hit
            ),
            OK
        );
        q.cast_hit = found.then_some(hit);
        // Aimed away from the wall and the post, it finds nothing.
        let mut missed = true;
        assert_eq!(
            ponko_ctx_cast_capsule3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                v3(0.0, 1.0, 0.0),
                30.0,
                &filter,
                &mut missed,
                &mut hit
            ),
            OK
        );
        q.cast_miss = !missed;
        // Too short a reach for the wall.
        let mut short = true;
        assert_eq!(
            ponko_ctx_cast_capsule3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                v3(1.0, 0.0, 0.0),
                5.0,
                &filter,
                &mut short,
                &mut hit
            ),
            OK
        );
        assert!(!short);
        // The sensor at the origin is in the way of a cast that starts inside it, only if asked for.
        let mut with_sensors = filter;
        with_sensors.sensors = true;
        let mut inside = false;
        assert_eq!(
            ponko_ctx_cast_capsule3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                v3(0.0, 1.0, 0.0),
                30.0,
                &with_sensors,
                &mut inside,
                &mut hit
            ),
            OK
        );
        assert!(inside, "sensors count when the filter says so");
        // The wall can be looked through.
        let mut skip_wall = filter;
        skip_wall.exclude = true;
        skip_wall.exclude_entity = q.wall;
        let mut through = true;
        assert_eq!(
            ponko_ctx_cast_capsule3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                v3(1.0, 0.0, 0.0),
                30.0,
                &skip_wall,
                &mut through,
                &mut hit
            ),
            OK
        );
        assert!(!through);
        let (mut f, mut h) = (true, PonkoHit3D::default());
        let cast_bad = |origin, height, radius, dir, max, out_found: *mut bool, out_hit| {
            ponko_ctx_cast_capsule3d_ex(ctx, origin, height, radius, dir, max, &filter, out_found, out_hit)
        };
        // A cast with no direction goes nowhere; a radius of 0 is a hair's width, not an error.
        assert_eq!(
            cast_bad(v3(0.0, 0.0, 0.0), 2.0, 0.5, v3(0.0, 0.0, 0.0), 5.0, &mut f, &mut h),
            OK
        );
        assert!(!f);
        assert_eq!(
            cast_bad(v3(0.0, 0.0, 0.0), 2.0, 0.0, v3(1.0, 0.0, 0.0), 5.0, &mut f, &mut h),
            OK
        );
        assert_eq!(
            cast_bad(v3(0.0, 0.0, 0.0), 2.0, 0.5, v3(1.0, 0.0, 0.0), 5.0, null_mut(), &mut h),
            BAD
        );
        assert_eq!(
            cast_bad(v3(0.0, 0.0, 0.0), 2.0, 0.5, v3(1.0, 0.0, 0.0), 5.0, &mut f, null_mut()),
            BAD
        );
        assert_eq!(
            ponko_ctx_cast_capsule3d_ex(
                null_mut(),
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                v3(1.0, 0.0, 0.0),
                5.0,
                &filter,
                &mut f,
                &mut h
            ),
            BAD
        );

        // A box 2 m across at x = 9 reaches into the wall (its face is at 9.5); at x = 7 it doesn't.
        let still = ponko_quat_identity();
        let mut list = [PonkoEntity::default(); 8];
        let mut n = 0;
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(9.0, 0.0, 0.0),
                v3(2.0, 2.0, 2.0),
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK
        );
        q.box_hits = bits(&list, n);
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(7.0, 0.0, 0.0),
                v3(2.0, 2.0, 2.0),
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK
        );
        q.box_total = n;
        // A long thin box along x (12 m by 0.2 m), turned a quarter around y so it points along z
        // instead: it no longer reaches the wall from x = 4.
        let long = v3(12.0, 0.2, 0.2);
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(4.0, 0.0, 0.0),
                long,
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK
        );
        assert_eq!(bits(&list, n), [q.wall], "the long box reaches the wall");
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let quarter = PonkoQuat {
            x: 0.0,
            y: half,
            z: 0.0,
            w: half,
        };
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(4.0, 0.0, 0.0),
                long,
                quarter,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK
        );
        q.box_turned = bits(&list, n);
        // The sensor is only listed when asked for; the capacity only limits what is written.
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                v3(1.0, 1.0, 1.0),
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK
        );
        assert_eq!(n, 0, "sensors are skipped by default");
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                v3(1.0, 1.0, 1.0),
                still,
                &with_sensors,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK
        );
        assert_eq!(bits(&list, n), [q.sensor]);
        // Counting only: no list, no room.
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                v3(100.0, 100.0, 100.0),
                still,
                &with_sensors,
                null_mut(),
                0,
                &mut n
            ),
            OK
        );
        assert_eq!(n, 3, "the wall, the post and the sensor");
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                v3(100.0, 100.0, 100.0),
                still,
                &with_sensors,
                list.as_mut_ptr(),
                1,
                &mut n
            ),
            OK
        );
        assert_eq!(n, 3, "the total, though one fits");
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(50.0, 0.0, 0.0),
                v3(0.0, 1.0, 1.0),
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            OK,
            "a flat box is a hair's width, not an error"
        );
        assert_eq!(n, 0);
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                v3(1.0, 1.0, 1.0),
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                null_mut()
            ),
            BAD
        );
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                v3(1.0, 1.0, 1.0),
                still,
                &filter,
                null_mut(),
                8,
                &mut n
            ),
            BAD,
            "room claimed but no list"
        );
        assert_eq!(
            ponko_ctx_overlap_box3d_ex(
                null_mut(),
                v3(0.0, 0.0, 0.0),
                v3(1.0, 1.0, 1.0),
                still,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            BAD
        );

        // An upright capsule 3 m tall and 0.5 m wide standing at x = -5.5 touches the post's side
        // (the post spans x -6.25 to -5.75); one at x = -4 doesn't.
        assert_eq!(
            ponko_ctx_overlap_capsule3d_ex(ctx, v3(-5.5, 0.0, 0.0), 3.0, 0.5, &filter, list.as_mut_ptr(), 8, &mut n),
            OK
        );
        q.capsule_hits = bits(&list, n);
        assert_eq!(
            ponko_ctx_overlap_capsule3d_ex(ctx, v3(-4.0, 0.0, 0.0), 3.0, 0.5, &filter, list.as_mut_ptr(), 8, &mut n),
            OK
        );
        q.capsule_miss = n;
        assert_eq!(
            ponko_ctx_overlap_capsule3d_ex(ctx, v3(50.0, 0.0, 0.0), 2.0, 0.0, &filter, list.as_mut_ptr(), 8, &mut n),
            OK,
            "no radius is a hair's width, not an error"
        );
        assert_eq!(n, 0);
        assert_eq!(
            ponko_ctx_overlap_capsule3d_ex(
                ctx,
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                &filter,
                list.as_mut_ptr(),
                8,
                null_mut()
            ),
            BAD
        );
        assert_eq!(
            ponko_ctx_overlap_capsule3d_ex(
                null_mut(),
                v3(0.0, 0.0, 0.0),
                3.0,
                0.5,
                &filter,
                list.as_mut_ptr(),
                8,
                &mut n
            ),
            BAD
        );
        q.asked = true;
    }
}

#[test]
fn capsule_casts_and_box_and_capsule_overlaps_find_what_they_touch() {
    let mut q = Queries::default();
    let user = (&raw mut q).cast::<c_void>();
    let mut world = null_mut();
    unsafe {
        let g = ponko_game_new(c"queries".as_ptr(), 1, 1);
        assert_eq!(ponko_game_physics3d(g, v3(0.0, -9.81, 0.0)), OK);
        assert_eq!(ponko_game_sim_system(g, c"ask".as_ptr(), 1, Some(ask), user), OK);
        assert_eq!(ponko_game_run_headless(g, 2, Some(build), user, &mut world), OK);
        ponko_world_free(world);
    }
    assert!(q.asked);
    let hit = q.cast_hit.expect("the wall is in the capsule's way");
    assert_eq!(ponko_entity_bits(hit.entity), q.wall);
    // The capsule's side is 0.5 m wide, so it stops 0.5 m from the face at x = 9.5.
    assert!((hit.distance - 9.0).abs() < 0.1, "{}", hit.distance);
    assert!(
        hit.normal.x < -0.9,
        "the face points back at the capsule: {:?}",
        (hit.normal.x, hit.normal.y)
    );
    assert!(q.cast_miss, "nothing above the origin");
    assert_eq!(q.box_hits, [q.wall]);
    assert_eq!(q.box_total, 0);
    assert!(!q.box_turned.contains(&q.wall), "{:?}", q.box_turned);
    assert_eq!(q.capsule_hits, [q.post]);
    assert_eq!(q.capsule_miss, 0);
}

// ---- heightfields ----------------------------------------------------------------

#[test]
fn heightfields_answer_height_and_slope_at_a_point() {
    unsafe {
        // 3 x 3 heights over 4 m, so the cells are 2 m: flat but for a 2 m hill in the middle.
        let heights = [0.0f32, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0];
        let ground = ponko_heightfield_new(heights.as_ptr(), 9, 4.0);
        assert!(!ground.is_null());
        let (mut found, mut y, mut n) = (false, -1.0f32, v3(0.0, 0.0, 0.0));
        let at =
            |x, z, found: &mut bool, y: &mut f32, n: *mut PonkoVec3| ponko_heightfield_at(ground, x, z, found, y, n);

        assert_eq!(at(2.0, 2.0, &mut found, &mut y, &mut n), OK);
        assert!(found);
        assert!((y - 2.0).abs() < 1e-5, "the top of the hill: {y}");
        // Halfway down the slope along a grid line the height is halfway.
        assert_eq!(at(1.0, 2.0, &mut found, &mut y, &mut n), OK);
        assert!(found && (y - 1.0).abs() < 1e-5, "{y}");
        assert_eq!(at(2.0, 3.0, &mut found, &mut y, &mut n), OK);
        assert!(found && (y - 1.0).abs() < 1e-5, "{y}");
        // The slope leans away from the hill: the normal tilts toward -x on the -x side.
        assert_eq!(at(1.0, 2.0, &mut found, &mut y, &mut n), OK);
        assert!(n.x < -0.1 && n.y > 0.1, "{:?}", (n.x, n.y, n.z));
        let length = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
        assert!((length - 1.0).abs() < 1e-4, "unit length: {length}");
        // The corners are flat.
        assert_eq!(at(0.0, 0.0, &mut found, &mut y, &mut n), OK);
        assert!(found && y.abs() < 1e-5);
        assert_eq!(at(4.0, 4.0, &mut found, &mut y, &mut n), OK);
        assert!(found && y.abs() < 1e-5);
        // Off the tile: not found, and the outputs are left alone.
        (y, n) = (-7.0, v3(7.0, 7.0, 7.0));
        for (x, z) in [(-0.5, 2.0), (4.5, 2.0), (2.0, -0.5), (2.0, 4.5)] {
            assert_eq!(at(x, z, &mut found, &mut y, &mut n), OK);
            assert!(!found, "({x}, {z}) is off the tile");
        }
        assert_eq!((y, n.x), (-7.0, 7.0));
        // The normal is optional.
        assert_eq!(at(2.0, 2.0, &mut found, &mut y, null_mut()), OK);
        assert!(found);
        // Errors.
        assert_eq!(
            ponko_heightfield_at(std::ptr::null(), 0.0, 0.0, &mut found, &mut y, &mut n),
            BAD
        );
        assert_eq!(ponko_heightfield_at(ground, 0.0, 0.0, null_mut(), &mut y, &mut n), BAD);
        assert_eq!(
            ponko_heightfield_at(ground, 0.0, 0.0, &mut found, null_mut(), &mut n),
            BAD
        );
        ponko_heightfield_free(ground);
        ponko_heightfield_free(null_mut());

        // A flat 2 x 2 tile faces straight up.
        let flat = [1.0f32; 4];
        let ground = ponko_heightfield_new(flat.as_ptr(), 4, 2.0);
        assert_eq!(ponko_heightfield_at(ground, 1.0, 1.0, &mut found, &mut y, &mut n), OK);
        assert!(found && (y - 1.0).abs() < 1e-5);
        assert!(
            n.x.abs() < 1e-5 && (n.y - 1.0).abs() < 1e-5 && n.z.abs() < 1e-5,
            "{:?}",
            (n.x, n.y, n.z)
        );
        ponko_heightfield_free(ground);

        // Bad input makes no heightfield.
        assert!(ponko_heightfield_new(null_mut(), 4, 2.0).is_null());
        assert!(
            ponko_heightfield_new(heights.as_ptr(), 8, 4.0).is_null(),
            "not a square"
        );
        assert!(
            ponko_heightfield_new(heights.as_ptr(), 1, 4.0).is_null(),
            "one point is not a tile"
        );
        assert!(ponko_heightfield_new(heights.as_ptr(), 9, 0.0).is_null());
        assert!(ponko_heightfield_new(heights.as_ptr(), 9, f32::NAN).is_null());
        assert!(ponko_heightfield_new(heights.as_ptr(), 9, -1.0).is_null());
    }
}
