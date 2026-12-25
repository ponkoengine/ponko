//! The 3D queries 2D also has, from C: oriented box casts, point overlaps,
//! closest points and penetrations, with the Rust rules. And what a shot says
//! about what it hit, and a car about how it goes.
#![cfg(feature = "physics3d")]
#[path = "common/short.rs"]
mod short;
use ponko_ffi::*;
use short::query_filter;
use std::ffi::c_void;
use std::ptr::null_mut;

use PonkoBodyKind::*;
use PonkoStatus::*;

const WALL: u32 = 1 << 1;
const TERRAIN: u32 = 1 << 2;

#[derive(Default)]
struct Scene {
    wall: u64,
    sensor: u64,
    terrain: u64,
    answers: Option<Answers>,
}

#[derive(Debug, Default)]
struct Answers {
    flat: Option<PonkoHit3D>,
    turned: Option<PonkoHit3D>,
    drum: Option<PonkoHit3D>,
    drum_in: Vec<u64>,
    terrain_only: Option<PonkoHit3D>,
    excluded: Option<PonkoHit3D>,
    nan_turn: bool,
    zero_direction: bool,
    at_point: Vec<u64>,
    at_point_sensors: Vec<u64>,
    at_point_total: usize,
    closest: Option<PonkoPointHit3D>,
    closest_inside: Option<PonkoPointHit3D>,
    pushes: Vec<PonkoPenetration3D>,
    mesh_pushes: Vec<PonkoPenetration3D>,
    bad_shape: Option<PonkoStatus>,
    null_output: Option<PonkoStatus>,
}

fn value<T>(component: u32, v: &T) -> PonkoValue {
    PonkoValue {
        component,
        data: (v as *const T).cast(),
        size: size_of::<T>(),
    }
}
fn v3(x: f32, y: f32, z: f32) -> PonkoVec3 {
    PonkoVec3 { x, y, z }
}
fn bits(e: PonkoEntity) -> u64 {
    ponko_entity_bits(e)
}

unsafe extern "C" fn setup(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let scene = &mut *user.cast::<Scene>();
        let w = ponko_ctx_world(ctx);
        let (mut transform, mut body, mut collider) = (0, 0, 0);
        assert_eq!(ponko_transform3d_component(w, &mut transform), PONKO_OK);
        assert_eq!(ponko_rigid_body3d_component(w, &mut body), PONKO_OK);
        assert_eq!(ponko_collider3d_component(w, &mut collider), PONKO_OK);
        let fixed = ponko_rigid_body3d(PONKO_BODY_FIXED as u32);
        let spawn = |at: PonkoVec3, shape: PonkoCollider3D, out: &mut u64| {
            let at = ponko_transform3d_at(at);
            let parts = [value(transform, &at), value(body, &fixed), value(collider, &shape)];
            assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, out), PONKO_OK);
        };
        // A wall whose -X face is at x = 9, in its own group so a
        // terrain-only query skips it.
        let mut wall = ponko_collider3d_box(v3(2.0, 20.0, 20.0));
        wall.groups = PonkoCollisionGroups {
            memberships: WALL,
            filter: u32::MAX,
        };
        spawn(v3(10.0, 0.0, 0.0), wall, &mut scene.wall);
        let mut trigger = ponko_collider3d_sphere(1.0);
        trigger.sensor = true;
        spawn(v3(0.0, 10.0, 0.0), trigger, &mut scene.sensor);
        // Behind the wall, in the terrain group only.
        let mut post = ponko_collider3d_sphere(1.0);
        post.groups = PonkoCollisionGroups {
            memberships: TERRAIN,
            filter: u32::MAX,
        };
        spawn(v3(30.0, 0.0, 0.0), post, &mut scene.terrain);
    }
}

unsafe fn one(call: impl FnOnce(*mut bool, *mut PonkoHit3D) -> PonkoStatus) -> Option<PonkoHit3D> {
    let (mut found, mut hit) = (false, PonkoHit3D::default());
    assert_eq!(call(&mut found, &mut hit), PONKO_OK);
    found.then_some(hit)
}

unsafe fn near(call: impl FnOnce(*mut bool, *mut PonkoPointHit3D) -> PonkoStatus) -> Option<PonkoPointHit3D> {
    let (mut found, mut hit) = (false, PonkoPointHit3D::default());
    assert_eq!(call(&mut found, &mut hit), PONKO_OK);
    found.then_some(hit)
}

unsafe fn pushes(
    call: impl FnOnce(*mut PonkoPenetration3D, usize, *mut usize) -> PonkoStatus,
) -> Vec<PonkoPenetration3D> {
    let mut buf = [PonkoPenetration3D::default(); 4];
    let mut n = 0;
    assert_eq!(call(buf.as_mut_ptr(), buf.len(), &mut n), PONKO_OK);
    buf[..n].to_vec()
}

unsafe extern "C" fn ask(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let scene = &mut *user.cast::<Scene>();
        if ponko_ctx_sim_tick(ctx) != 1 {
            return;
        }
        let solid = query_filter();
        let q = ponko_quat_identity();
        let origin = v3(0.0, 0.0, 0.0);
        let right = v3(5.0, 0.0, 0.0);
        let cube = v3(2.0, 2.0, 2.0);
        // 45° about Z: an edge leads, √2 from the center.
        let s = std::f32::consts::FRAC_PI_8.sin();
        let turned = PonkoQuat {
            x: 0.0,
            y: 0.0,
            z: s,
            w: std::f32::consts::FRAC_PI_8.cos(),
        };
        // A quarter turn about Z: along X.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let side = PonkoQuat {
            x: 0.0,
            y: 0.0,
            z: half,
            w: half,
        };
        let terrain_only = PonkoQueryFilterEx {
            groups: PonkoCollisionGroups {
                memberships: u32::MAX,
                filter: TERRAIN,
            },
            ..solid
        };
        let not_wall = PonkoQueryFilterEx {
            exclude: PonkoExcluded::one(scene.wall),
            ..solid
        };
        let nan_turn = PonkoQuat { x: f32::NAN, ..q };
        let mut a = Answers {
            flat: one(|f, h| ponko_ctx_cast_box3d_ex(ctx, origin, cube, q, right, 100.0, &solid, f, h)),
            turned: one(|f, h| ponko_ctx_cast_box3d_ex(ctx, origin, cube, turned, right, 100.0, &solid, f, h)),
            drum: one(|f, h| ponko_ctx_cast_cylinder3d_ex(ctx, origin, 4.0, 0.5, side, right, 100.0, &solid, f, h)),
            terrain_only: one(|f, h| ponko_ctx_cast_box3d_ex(ctx, origin, cube, q, right, 100.0, &terrain_only, f, h)),
            excluded: one(|f, h| ponko_ctx_cast_box3d_ex(ctx, origin, cube, q, right, 100.0, &not_wall, f, h)),
            nan_turn: one(|f, h| ponko_ctx_cast_box3d_ex(ctx, origin, cube, nan_turn, right, 100.0, &solid, f, h))
                .is_some(),
            zero_direction: one(|f, h| ponko_ctx_cast_box3d_ex(ctx, origin, cube, q, origin, 100.0, &solid, f, h))
                .is_some(),
            closest: near(|f, h| ponko_ctx_closest_point3d_ex(ctx, origin, 100.0, &solid, f, h)),
            closest_inside: near(|f, h| ponko_ctx_closest_point3d_ex(ctx, v3(10.0, 1.0, 0.0), 100.0, &solid, f, h)),
            ..Answers::default()
        };
        // A point inside the sensor: only seen with sensors on. A buffer of
        // zero still gets the count.
        let at = v3(0.0, 10.0, 0.0);
        let mut buf = [PonkoEntity::default(); 4];
        let mut n = 0;
        assert_eq!(
            ponko_ctx_overlap_point3d_ex(ctx, at, &solid, buf.as_mut_ptr(), 4, &mut n),
            PONKO_OK
        );
        a.at_point = buf[..n].iter().map(|e| bits(*e)).collect();
        let sensors = PonkoQueryFilterEx { sensors: true, ..solid };
        assert_eq!(
            ponko_ctx_overlap_point3d_ex(ctx, at, &sensors, null_mut(), 0, &mut a.at_point_total),
            PONKO_OK
        );
        assert_eq!(
            ponko_ctx_overlap_point3d_ex(ctx, at, &sensors, buf.as_mut_ptr(), 4, &mut n),
            PONKO_OK
        );
        a.at_point_sensors = buf[..n].iter().map(|e| bits(*e)).collect();
        // Lying along X its end is in the wall, standing it is beside it.
        for (turn, seen) in [(side, 1), (q, 0)] {
            let (at, o) = (v3(7.5, 0.0, 0.0), buf.as_mut_ptr());
            let status = ponko_ctx_overlap_cylinder3d_ex(ctx, at, 4.0, 0.5, turn, &solid, o, 4, &mut n);
            assert_eq!((status, n), (PONKO_OK, seen));
            a.drum_in.extend(buf[..n].iter().map(|e| bits(*e)));
        }
        // Radius 1 centered 0.6 left of the wall's face: 0.4 in.
        a.pushes = pushes(|o, c, n| {
            ponko_ctx_penetrations3d_ex(ctx, ponko_collider3d_sphere(1.0), v3(8.4, 0.0, 0.0), q, &solid, o, c, n)
        });
        // The same with a convex hull: a 2 m cube.
        let corners: Vec<PonkoVec3> = (0..8)
            .map(|i| {
                let c = |bit: i32| if i & bit != 0 { 1.0 } else { -1.0 };
                v3(c(1), c(2), c(4))
            })
            .collect();
        let mut hull = PonkoCollisionMesh::default();
        assert_eq!(
            ponko_ctx_physics3d_convex_hull(ctx, corners.as_ptr(), corners.len(), &mut hull),
            PONKO_OK
        );
        a.mesh_pushes = pushes(|o, c, n| {
            ponko_ctx_penetrations3d_ex(ctx, ponko_collider3d_mesh(hull), v3(8.4, 0.0, 0.0), q, &solid, o, c, n)
        });
        let mut bad = ponko_collider3d_sphere(1.0);
        bad.radius = -1.0;
        let mut out = [PonkoPenetration3D::default(); 1];
        a.bad_shape = Some(ponko_ctx_penetrations3d_ex(
            ctx,
            bad,
            origin,
            q,
            &solid,
            out.as_mut_ptr(),
            1,
            &mut n,
        ));
        let mut found = false;
        a.null_output = Some(ponko_ctx_cast_box3d_ex(
            ctx,
            origin,
            cube,
            q,
            right,
            100.0,
            &solid,
            &mut found,
            null_mut(),
        ));
        scene.answers = Some(a);
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn c_3d_queries_follow_the_rust_rules() {
    let mut scene = Scene::default();
    let user = (&raw mut scene).cast::<c_void>();
    let mut world = null_mut();
    unsafe {
        let g = ponko_game_new(c"queries".as_ptr(), 1, 1);
        assert_eq!(ponko_game_physics3d(g, v3(0.0, 0.0, 0.0)), PONKO_OK);
        assert_eq!(ponko_game_sim_system(g, c"ask".as_ptr(), 1, Some(ask), user), PONKO_OK);
        assert_eq!(ponko_game_run_headless(g, 2, Some(setup), user, &mut world), PONKO_OK);
        ponko_world_free(world);
    }
    let a = scene.answers.expect("asked");

    let flat = a.flat.expect("hits the wall");
    assert_eq!(bits(flat.entity), scene.wall);
    assert!(close(flat.distance, 8.0), "a long direction is normalized: {flat:?}");
    assert!(close(flat.normal.x, -1.0));
    let turned = a.turned.expect("hits the wall");
    assert!(
        (turned.distance - (9.0 - 2f32.sqrt())).abs() < 1e-3,
        "turned 45°: {turned:?}"
    );
    let drum = a.drum.expect("hits the wall");
    assert!(close(drum.distance, 7.0), "with its flat end: {drum:?}");
    assert_eq!(a.drum_in, [scene.wall]);
    assert_eq!(bits(a.terrain_only.unwrap().entity), scene.terrain);
    assert_eq!(bits(a.excluded.unwrap().entity), scene.terrain);
    assert!(!a.nan_turn && !a.zero_direction, "find nothing");

    assert!(a.at_point.is_empty(), "sensors only with the flag");
    assert_eq!(a.at_point_total, 1);
    assert_eq!(a.at_point_sensors, [scene.sensor]);

    let closest = a.closest.expect("the sensor is skipped: the wall is nearest");
    assert_eq!(bits(closest.entity), scene.wall);
    assert!(close(closest.distance, 9.0) && close(closest.point.x, 9.0) && !closest.inside);
    let inside = a.closest_inside.expect("inside the wall");
    assert!(inside.inside && inside.distance == 0.0 && close(inside.point.y, 1.0));

    for pushes in [&a.pushes, &a.mesh_pushes] {
        assert_eq!(pushes.len(), 1, "{pushes:?}");
        assert_eq!(bits(pushes[0].entity), scene.wall);
        assert!(close(pushes[0].depth, 0.4), "{pushes:?}");
        assert!(close(pushes[0].normal.x, -1.0));
    }
    assert_eq!(a.bad_shape, Some(PONKO_INVALID_ARGUMENT));
    assert_eq!(a.null_output, Some(PONKO_INVALID_ARGUMENT));
}

/// Two walls in a row in 3D, and one in 2D: what a shot finds.
#[cfg(feature = "physics")]
#[derive(Default)]
struct Walls {
    front: u64,
    first: u32,
    second: u32,
    flat: u32,
}

#[cfg(feature = "physics")]
unsafe extern "C" fn build_walls(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let walls = &mut *user.cast::<Walls>();
        let w = ponko_ctx_world(ctx);
        let (mut at3, mut body3, mut shape3) = (0, 0, 0);
        let (mut at2, mut body2, mut shape2, mut surface) = (0, 0, 0, 0);
        assert_eq!(ponko_transform3d_component(w, &mut at3), PONKO_OK);
        assert_eq!(ponko_rigid_body3d_component(w, &mut body3), PONKO_OK);
        assert_eq!(ponko_collider3d_component(w, &mut shape3), PONKO_OK);
        assert_eq!(ponko_transform_component(w, &mut at2), PONKO_OK);
        assert_eq!(ponko_rigid_body_component(w, &mut body2), PONKO_OK);
        assert_eq!(ponko_collider_component(w, &mut shape2), PONKO_OK);
        assert_eq!(ponko_surface_component(w, &mut surface), PONKO_OK);
        let (wood, stone) = (ponko_surface(c"wood".as_ptr()), ponko_surface(c"stone".as_ptr()));
        let cube = ponko_collider3d_box(v3(1.0, 1.0, 1.0));
        let fixed = ponko_rigid_body3d(PONKO_BODY_FIXED as u32);
        for (x, made_of) in [(9.0, stone), (5.0, wood)] {
            let at = ponko_transform3d_at(v3(x, 0.0, 0.0));
            let parts = [
                value(at3, &at),
                value(body3, &fixed),
                value(shape3, &cube),
                value(surface, &made_of),
            ];
            assert_eq!(ponko_spawn(w, parts.as_ptr(), 4, &mut walls.front), PONKO_OK);
        }
        let at = PonkoTransform2D {
            position: PonkoVec2 { x: 50.0, y: 0.0 },
            ..Default::default()
        };
        let square = ponko_collider_rect(PonkoVec2 { x: 10.0, y: 10.0 });
        let fixed = ponko_rigid_body(PONKO_BODY_FIXED as u32);
        let parts = [
            value(at2, &at),
            value(body2, &fixed),
            value(shape2, &square),
            value(surface, &stone),
        ];
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 4, &mut 0), PONKO_OK);
    }
}

#[cfg(feature = "physics")]
unsafe extern "C" fn shoot_at_walls(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let walls = &mut *user.cast::<Walls>();
        if ponko_ctx_sim_tick(ctx) != 1 {
            return;
        }
        let mut filter = query_filter();
        let ahead = v3(1.0, 0.0, 0.0);
        for found in [&raw mut walls.first, &raw mut walls.second] {
            let hit = one(|f, h| ponko_ctx_cast_ray3d_ex(ctx, v3(0.0, 0.0, 0.0), ahead, 20.0, &filter, f, h));
            assert_eq!(ponko_ctx_surface3d(ctx, &hit.expect("a wall"), found), PONKO_OK);
            assert_eq!(ponko_excluded_add(&mut filter.exclude, walls.front, true), PONKO_OK);
        }
        assert_eq!(
            ponko_ctx_surface3d(ctx, std::ptr::null(), &mut 0),
            PONKO_INVALID_ARGUMENT
        );
        let (mut found, mut hit) = (false, PonkoRayHit::default());
        let (from, right) = (PonkoVec2 { x: 0.0, y: 0.0 }, PonkoVec2 { x: 1.0, y: 0.0 });
        assert_eq!(
            ponko_ctx_cast_ray(ctx, from, right, 100.0, &mut found, &mut hit),
            PONKO_OK
        );
        assert!(found);
        assert_eq!(ponko_ctx_surface(ctx, &hit, &mut walls.flat), PONKO_OK);
    }
}

#[cfg(feature = "physics")]
#[test]
fn c_learns_what_a_hit_is_made_of() {
    let mut walls = Walls::default();
    let user = (&raw mut walls).cast::<c_void>();
    let mut world = null_mut();
    unsafe {
        let g = ponko_game_new(c"walls".as_ptr(), 1, 1);
        assert_eq!(ponko_game_physics(g, PonkoVec2 { x: 0.0, y: 0.0 }), PONKO_OK);
        assert_eq!(ponko_game_physics3d(g, v3(0.0, 0.0, 0.0)), PONKO_OK);
        assert_eq!(
            ponko_game_sim_system(g, c"shoot".as_ptr(), 1, Some(shoot_at_walls), user),
            PONKO_OK
        );
        assert_eq!(
            ponko_game_run_headless(g, 2, Some(build_walls), user, &mut world),
            PONKO_OK
        );
        ponko_world_free(world);
        let name = |id| std::ffi::CStr::from_ptr(ponko_surface_name(id));
        assert_eq!(name(walls.first), c"wood");
        assert_eq!(name(walls.second), c"stone", "the wall behind the one looked through");
        assert_eq!(name(walls.flat), c"stone");
        assert_eq!((walls.flat, name(0)), (ponko_surface_id(c"stone".as_ptr()), c""));
    }
}

#[derive(Default)]
struct Target {
    entity: u64,
    zones: Vec<String>,
}

/// Someone two meters tall, in one collider for the whole body, with the hips,
/// spine and head a human has and an eye of its own.
unsafe extern "C" fn build_target(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let target = &mut *user.cast::<Target>();
        let w = ponko_ctx_world(ctx);
        let (mut transform, mut body, mut collider) = (0, 0, 0);
        assert_eq!(ponko_transform3d_component(w, &mut transform), PONKO_OK);
        assert_eq!(ponko_rigid_body3d_component(w, &mut body), PONKO_OK);
        assert_eq!(ponko_collider3d_component(w, &mut collider), PONKO_OK);
        let at = ponko_transform3d_at(v3(5.0, 0.0, 0.0));
        let fixed = ponko_rigid_body3d(PONKO_BODY_FIXED as u32);
        let shape = ponko_collider3d_box(v3(1.0, 4.0, 1.0));
        let parts = [value(transform, &at), value(body, &fixed), value(collider, &shape)];
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, &mut target.entity), PONKO_OK);
        let joint = |name: &std::ffi::CStr, parent, y| PonkoJoint {
            name: name.as_ptr(),
            parent,
            rest: ponko_transform3d_at(v3(0.0, y, 0.0)),
        };
        let joints = [joint(c"hips", -1, 1.0), joint(c"spine", 0, 0.2), joint(c"head", 1, 0.5)];
        assert_eq!(ponko_ctx_set_skeleton(ctx, target.entity, joints.as_ptr(), 3), PONKO_OK);
        let mut eye = PonkoHitZone {
            name: c"eye".as_ptr(),
            joint: c"head".as_ptr(),
            shape: PonkoZoneShape::PONKO_ZONE_SPHERE as u32,
            radius: 0.1,
            size: v3(0.0, 0.0, 0.0),
            offset: v3(0.0, 1.0, 0.0),
        };
        let set = |e, zones, n| ponko_ctx_set_hit_zones(ctx, e, true, zones, n);
        eye.shape = PonkoZoneShape::PONKO_ZONE_CYLINDER as u32;
        eye.size.y = 0.2;
        assert_eq!(set(target.entity, &eye, 1), PONKO_OK);
        assert_eq!(set(12345, &eye, 1), PONKO_INVALID_ARGUMENT, "nobody");
        assert_eq!(set(target.entity, std::ptr::null(), 1), PONKO_INVALID_ARGUMENT);
        eye.shape = 9;
        assert_eq!(set(target.entity, &eye, 1), PONKO_INVALID_ARGUMENT, "no such shape");
    }
}

unsafe extern "C" fn shoot_at_target(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let target = &mut *user.cast::<Target>();
        if ponko_ctx_sim_tick(ctx) != 1 {
            return;
        }
        let mut filter = query_filter();
        for shots in [true, false] {
            filter.shots = shots;
            for y in [2.7, 1.3, 0.1] {
                let ahead = v3(1.0, 0.0, 0.0);
                let hit = one(|f, h| ponko_ctx_cast_ray3d_ex(ctx, v3(0.0, y, 0.0), ahead, 20.0, &filter, f, h));
                let Some(hit) = hit else {
                    target.zones.push("missed".into());
                    continue;
                };
                assert_eq!(bits(hit.entity), target.entity);
                let (mut name, mut n) = ([0; 16], 0);
                let read = |out: &mut [std::ffi::c_char], n: &mut usize| {
                    ponko_ctx_hit_zone(ctx, target.entity, hit.zone, out.as_mut_ptr(), out.len(), n)
                };
                assert_eq!(read(&mut name, &mut n), PONKO_OK);
                let name = std::ffi::CStr::from_ptr(name.as_ptr()).to_str().unwrap();
                assert_eq!(n, name.len());
                target.zones.push(name.into());
            }
        }
    }
}

#[test]
fn a_shot_from_c_learns_which_zone_it_hit() {
    let mut target = Target::default();
    let user = (&raw mut target).cast::<c_void>();
    let mut world = null_mut();
    unsafe {
        let g = ponko_game_new(c"target".as_ptr(), 1, 1);
        assert_eq!(ponko_game_physics3d(g, v3(0.0, 0.0, 0.0)), PONKO_OK);
        assert_eq!(
            ponko_game_sim_system(g, c"shoot".as_ptr(), 1, Some(shoot_at_target), user),
            PONKO_OK
        );
        assert_eq!(
            ponko_game_run_headless(g, 2, Some(build_target), user, &mut world),
            PONKO_OK
        );
        ponko_world_free(world);
    }
    // By zones, then by the collider around them, which reaches 2 m up.
    assert_eq!(target.zones, ["eye", "torso", "missed", "missed", "", ""]);
}

#[derive(Default)]
struct Drive {
    car: u64,
    wheel: u64,
    /// The components `Car` and `WheelModel`.
    ids: (u32, u32),
    speed: f32,
    ticks: u32,
    wheel_at: PonkoVec3,
}

unsafe extern "C" fn park(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let drive = &mut *user.cast::<Drive>();
        let w = ponko_ctx_world(ctx);
        let (mut transform, mut body, mut collider, mut attached) = (0, 0, 0, 0);
        assert_eq!(ponko_transform3d_component(w, &mut transform), PONKO_OK);
        assert_eq!(ponko_rigid_body3d_component(w, &mut body), PONKO_OK);
        assert_eq!(ponko_collider3d_component(w, &mut collider), PONKO_OK);
        assert_eq!(ponko_attached3d_component(w, &mut attached), PONKO_OK);
        assert_eq!(ponko_car_component(w, &mut drive.ids.0), PONKO_OK);
        assert_eq!(ponko_wheel_model_component(w, &mut drive.ids.1), PONKO_OK);
        let at = ponko_transform3d_at(v3(0.0, -5.0, 0.0));
        let fixed = ponko_rigid_body3d(PONKO_BODY_FIXED as u32);
        let road = ponko_collider3d_box(v3(500.0, 10.0, 500.0));
        let parts = [value(transform, &at), value(body, &fixed), value(collider, &road)];
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, &mut 0), PONKO_OK);
        let mut car = ponko_car_road(v3(1.8, 1.4, 4.2));
        car.input.throttle = 1.0;
        let at = ponko_transform3d_at(v3(0.0, 0.0, 0.0));
        let parts = [value(transform, &at), value(drive.ids.0, &car)];
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 2, &mut drive.car), PONKO_OK);
        let hangs = PonkoAttached3D {
            to: PonkoEntity {
                index: drive.car as u32,
                generation: (drive.car >> 32) as u32,
            },
            reserved: [0; 2],
            offset: at,
        };
        let draws = PonkoWheelModel {
            wheel: 1,
            turned: ponko_quat_identity(),
        };
        let parts = [
            value(transform, &at),
            value(attached, &hangs),
            value(drive.ids.1, &draws),
        ];
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, &mut drive.wheel), PONKO_OK);
        car.wheel_count = 9;
        let set = ponko_set(
            w,
            drive.car,
            drive.ids.0,
            (&raw const car).cast(),
            size_of::<PonkoCar>(),
        );
        assert_eq!(set, PONKO_INVALID_ARGUMENT, "nine wheels");
    }
}

unsafe extern "C" fn look_at_the_car(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let drive = &mut *user.cast::<Drive>();
        let w = ponko_ctx_world(ctx);
        let mut transform = 0;
        assert_eq!(ponko_transform3d_component(w, &mut transform), PONKO_OK);
        let mut car = ponko_car_kart(v3(1.0, 1.0, 1.0));
        let get = ponko_get(w, drive.car, drive.ids.0, (&raw mut car).cast(), size_of::<PonkoCar>());
        assert_eq!(get, PONKO_OK);
        drive.speed = car.speed;
        let mut at = ponko_transform3d_at(v3(0.0, 0.0, 0.0));
        let get = |e, at: &mut PonkoTransform3D| {
            ponko_get(
                w,
                e,
                transform,
                (at as *mut PonkoTransform3D).cast(),
                size_of::<PonkoTransform3D>(),
            )
        };
        assert_eq!(get(drive.car, &mut at), PONKO_OK);
        let car_at = at.position;
        assert_eq!(get(drive.wheel, &mut at), PONKO_OK);
        drive.wheel_at = v3(
            at.position.x - car_at.x,
            at.position.y - car_at.y,
            at.position.z - car_at.z,
        );
        drive.ticks += 1;
    }
}

#[test]
fn a_car_from_c_drives_and_moves_its_wheels() {
    let size = v3(1.8, 1.4, 4.2);
    let fast = [ponko_car_sports(size), ponko_car_truck(size)].map(|car| car.top_speed);
    assert_eq!(fast, [70.0, 25.0]);
    let mut drive = Drive::default();
    let user = (&raw mut drive).cast::<c_void>();
    let mut world = null_mut();
    unsafe {
        let g = ponko_game_new(c"car".as_ptr(), 1, 1);
        assert_eq!(ponko_game_physics3d(g, v3(0.0, -9.81, 0.0)), PONKO_OK);
        assert_eq!(
            ponko_game_sim_system(g, c"look".as_ptr(), 1, Some(look_at_the_car), user),
            PONKO_OK
        );
        assert_eq!(ponko_game_run_headless(g, 100, Some(park), user, &mut world), PONKO_OK);
        ponko_world_free(world);
    }
    assert_eq!(drive.ticks, 100);
    assert!((5.0..9.0).contains(&drive.speed), "two seconds: {} m/s", drive.speed);
    // The front right one, on the ground.
    let at = drive.wheel_at;
    assert!(at.x > 0.5 && at.z < -1.0 && (at.y - 0.35).abs() < 0.15, "{at:?}");
}
