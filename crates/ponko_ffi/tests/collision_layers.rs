//! Collision layers by name from C: declared on the game, given to colliders
//! and queries, changed while it runs.
#![cfg(all(feature = "physics", feature = "physics3d"))]
use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};

use PonkoStatus::*;
use ponko_ffi::*;

#[derive(Default)]
struct Scene {
    wall: u64,
    enemy: u64,
    player: u64,
    asked: bool,
}

fn value<T>(component: u32, v: &T) -> PonkoValue {
    PonkoValue {
        component,
        data: (v as *const T).cast(),
        size: size_of::<T>(),
    }
}

unsafe fn height(ctx: *mut PonkoCtx, e: u64) -> f32 {
    unsafe {
        let (w, mut id) = (ponko_ctx_world(ctx), 0);
        assert_eq!(ponko_transform_component(w, &mut id), PONKO_OK);
        let mut t = PonkoTransform2D::default();
        let size = size_of::<PonkoTransform2D>();
        assert_eq!(ponko_get(w, e, id, (&raw mut t).cast(), size), PONKO_OK);
        t.position.y
    }
}

unsafe extern "C" fn setup(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let scene = &mut *user.cast::<Scene>();
        let w = ponko_ctx_world(ctx);
        let (mut transform, mut body, mut collider) = (0, 0, 0);
        assert_eq!(ponko_transform_component(w, &mut transform), PONKO_OK);
        assert_eq!(ponko_rigid_body_component(w, &mut body), PONKO_OK);
        assert_eq!(ponko_collider_component(w, &mut collider), PONKO_OK);
        let spawn = |x: f32, y: f32, kind: PonkoBodyKind, shape: PonkoCollider, layer: &CStr, out: &mut u64| {
            let at = PonkoTransform2D {
                position: PonkoVec2 { x, y },
                ..Default::default()
            };
            let kind = ponko_rigid_body(kind as u32);
            let parts = [value(transform, &at), value(body, &kind), value(collider, &shape)];
            assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, out), PONKO_OK);
            let layer = ponko_collision_layer(layer.as_ptr());
            assert_eq!(ponko_set_collider_groups(w, *out, layer), PONKO_OK);
            let mut read = ponko_collision_groups_all();
            assert_eq!(ponko_collider_groups(w, *out, &mut read), PONKO_OK);
            assert_eq!(read, layer);
        };
        let ball = ponko_collider_circle(5.0);
        let floor = ponko_collider_rect(PonkoVec2 { x: 400.0, y: 20.0 });
        use PonkoBodyKind::*;
        spawn(0.0, 100.0, PONKO_BODY_FIXED, floor, c"wall", &mut scene.wall);
        spawn(-50.0, 0.0, PONKO_BODY_DYNAMIC, ball, c"enemy", &mut scene.enemy);
        spawn(50.0, 0.0, PONKO_BODY_DYNAMIC, ball, c"player", &mut scene.player);
    }
}

unsafe extern "C" fn ask(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let scene = &mut *user.cast::<Scene>();
        if ponko_ctx_sim_tick(ctx) != 60 {
            return;
        }
        scene.asked = true;
        assert!(height(ctx, scene.enemy) > 150.0, "enemies pass through walls");
        assert!(height(ctx, scene.player) < 90.0, "players stand on them");

        let mut text = [0 as c_char; 400];
        let mut len = 0;
        let status = ponko_ctx_why_no_contact(ctx, scene.enemy, scene.wall, text.as_mut_ptr(), text.len(), &mut len);
        assert_eq!(status, PONKO_OK);
        let text = CStr::from_ptr(text.as_ptr()).to_str().unwrap();
        assert!(
            text.contains("\"enemy\" and \"wall\" pass through each other"),
            "{text}"
        );

        for (names, hits) in [
            (&[c"wall".as_ptr()][..], true),
            (&[c"player".as_ptr(), c"enemy".as_ptr()], false),
            (&[], false),
        ] {
            let mut filter: PonkoQueryFilterEx = std::mem::zeroed();
            filter.struct_size = size_of::<PonkoQueryFilterEx>() as u32;
            filter.version = PONKO_QUERY_FILTER_EX_VERSION;
            assert_eq!(ponko_query_filter_ex_defaults(&mut filter), PONKO_OK);
            filter.groups = ponko_collision_layers(names.as_ptr(), names.len());
            let (mut found, mut hit) = (false, PonkoRayHit::default());
            let (from, down) = (PonkoVec2 { x: 0.0, y: 0.0 }, PonkoVec2 { x: 0.0, y: 1.0 });
            let status = ponko_ctx_cast_ray2d_ex(ctx, from, down, 1000.0, &filter, &mut found, &mut hit);
            assert_eq!((status, found), (PONKO_OK, hits));
        }

        let touch = |a: &CStr| ponko_ctx_set_layers_touch(ctx, a.as_ptr(), c"wall".as_ptr(), false);
        assert_eq!(touch(c"playr"), PONKO_INVALID_ARGUMENT);
        let why = CStr::from_ptr(ponko_last_error()).to_str().unwrap();
        assert!(why.contains("did you mean \"player\"?"), "{why}");
        assert_eq!(touch(c"player"), PONKO_OK);
    }
}

unsafe extern "C" fn check(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let scene = &*user.cast::<Scene>();
        if ponko_ctx_sim_tick(ctx) == 119 {
            assert!(height(ctx, scene.player) > 150.0, "until told otherwise");
        }
    }
}

#[test]
fn layers_are_named_once_and_used_by_name() {
    let mut scene = Scene::default();
    let user = (&raw mut scene).cast();
    unsafe {
        let game = ponko_game_new(c"t".as_ptr(), 1, 1);
        assert_eq!(ponko_game_physics(game, PonkoVec2 { x: 0.0, y: 980.0 }), PONKO_OK);
        let names = [c"player".as_ptr(), c"enemy".as_ptr(), c"wall".as_ptr()];
        let pair = |a: &CStr, b: &CStr| PonkoLayerPair {
            a: a.as_ptr(),
            b: b.as_ptr(),
        };
        let declare = |names: &[*const c_char], ignored: &[PonkoLayerPair]| {
            ponko_game_collision_layers(game, names.as_ptr(), names.len(), ignored.as_ptr(), ignored.len())
        };
        assert_eq!(declare(&[names[0], names[0]], &[]), PONKO_INVALID_ARGUMENT);
        assert_eq!(declare(&names, &[pair(c"enemy", c"wal")]), PONKO_INVALID_ARGUMENT);
        assert_eq!(declare(&names, &[pair(c"enemy", c"wall")]), PONKO_OK);
        assert_eq!(
            ponko_game_sim_system(game, c"ask".as_ptr(), 1, Some(ask), user),
            PONKO_OK
        );
        assert_eq!(
            ponko_game_sim_system(game, c"check".as_ptr(), 1, Some(check), user),
            PONKO_OK
        );
        let mut world = null_mut();
        assert_eq!(
            ponko_game_run_headless(game, 120, Some(setup), user, &mut world),
            PONKO_OK
        );
        ponko_world_free(world);
    }
    assert!(scene.asked);
}

#[test]
fn a_bad_name_is_every_group_and_an_error() {
    unsafe {
        for name in [null(), c"".as_ptr()] {
            assert_eq!(ponko_collision_layer(name), ponko_collision_groups_all());
        }
        assert!(!CStr::from_ptr(ponko_last_error()).is_empty());
        let default = ponko_collision_layer(c"default".as_ptr());
        assert_eq!(default, ponko_collision_groups_all());
    }
}
