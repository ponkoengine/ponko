//! What a level's objects become by class, and what touched what by
//! component, from C.
#![cfg(feature = "physics")]
mod common;
use common::{last_error, run_game};
use ponko_ffi::*;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};

use PonkoStatus::*;

fn fixture(name: &str) -> CString {
    CString::new(format!(
        "{}/../../tests/fixtures/tilemaps/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn text(object: *const PonkoClassObject<'_>, property: &CStr) -> (PonkoStatus, String) {
    let (mut buf, mut len) = ([0 as c_char; 64], 0);
    let status = unsafe { ponko_class_object_text(object, property.as_ptr(), buf.as_mut_ptr(), buf.len(), &mut len) };
    let text = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    (status, text)
}

/// What the class functions note. C++ and C games keep it the same way: as
/// their `user`.
#[derive(Default)]
struct Notes {
    outer: usize,
    door: Option<(String, bool, PonkoColor)>,
    statuses: Vec<PonkoStatus>,
    door_entity: u64,
}

unsafe extern "C" fn door(ctx: *mut PonkoCtx, e: u64, object: *const PonkoClassObject<'_>, user: *mut c_void) {
    unsafe {
        let notes = &mut *user.cast::<Notes>();
        let (mut locked, mut glow) = (
            false,
            PonkoColor {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
        );
        let (a, target) = text(object, c"target");
        let b = ponko_class_object_bool(object, c"locked".as_ptr(), &mut locked);
        let c = ponko_class_object_color(object, c"glow".as_ptr(), &mut glow);
        notes.door = Some((target, locked, glow));
        notes.door_entity = e;
        // Its own ctx works; that of the call around it is taken.
        let mut velocity = 0;
        let w = ponko_ctx_world(ctx);
        let d = ponko_velocity_component(w, &mut velocity);
        let v = PonkoVelocity::default();
        let f = ponko_set(w, e, velocity, (&raw const v).cast(), size_of::<PonkoVelocity>());
        let g = ponko_ctx_despawn_later(notes.outer as *mut PonkoCtx, e);
        notes.statuses.extend([a, b, c, d, f, g]);
    }
}

#[test]
fn a_level_class_from_c_dresses_its_objects_and_reads_their_properties() {
    let mut notes = Notes::default();
    let user: *mut Notes = &mut notes;
    let mut has_velocity = false;
    unsafe {
        let game = ponko_game_new(c"classes".as_ptr(), 64, 64);
        assert_eq!(
            ponko_game_level_class(game, c"Door".as_ptr(), Some(door), user.cast()),
            PONKO_OK
        );
        assert_eq!(
            ponko_game_level_class(game, c"Coin".as_ptr(), None, null_mut()),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(ponko_game_default_texture_filter(game, true), PONKO_OK);
        let world = run_game(game, 0, |ctx| {
            (*user).outer = ctx as usize;
            let (path, mut root) = (fixture("level.tmx"), 0);
            let at = PonkoVec2 { x: 0.0, y: 0.0 };
            assert_eq!(
                ponko_ctx_spawn_level(ctx, path.as_ptr(), at, null(), &mut root),
                PONKO_OK,
                "{}",
                last_error()
            );
            let w = ponko_ctx_world(ctx);
            let (mut velocity, mut v) = (0, PonkoVelocity::default());
            ponko_velocity_component(w, &mut velocity);
            has_velocity = ponko_get(
                w,
                (*user).door_entity,
                velocity,
                (&raw mut v).cast(),
                size_of::<PonkoVelocity>(),
            ) == PONKO_OK;
        });
        ponko_world_free(world);
    }
    assert!(has_velocity);
    let (target, locked, glow) = notes.door.expect("the door's function ran");
    assert!(target.ends_with("level2.tmj") && locked);
    assert_eq!((glow.r, glow.g, glow.b, glow.a), (0.0, 1.0, 0.0, 1.0));
    use PonkoStatus::PONKO_BUSY;
    assert_eq!(
        notes.statuses,
        [PONKO_OK, PONKO_OK, PONKO_OK, PONKO_OK, PONKO_OK, PONKO_BUSY]
    );
}

unsafe extern "C" fn wrong(_: *mut PonkoCtx, _: u64, object: *const PonkoClassObject<'_>, _: *mut c_void) {
    let mut speed = 1.0;
    let status = unsafe { ponko_class_object_f32(object, c"speed".as_ptr(), &mut speed) };
    assert!(status == PONKO_NOT_FOUND && speed == 0.0);
}

#[test]
fn a_property_a_class_from_c_needs_and_does_not_find_fails_the_level() {
    unsafe {
        let game = ponko_game_new(c"classes".as_ptr(), 64, 64);
        ponko_game_level_class(game, c"Door".as_ptr(), Some(wrong), null_mut());
        let world = run_game(game, 0, |ctx| {
            let (path, mut root) = (fixture("level.tmx"), 0);
            let at = PonkoVec2 { x: 0.0, y: 0.0 };
            assert_ne!(
                ponko_ctx_spawn_level(ctx, path.as_ptr(), at, null(), &mut root),
                PONKO_OK
            );
            assert!(last_error().contains("speed"), "{}", last_error());
        });
        ponko_world_free(world);
    }
}

#[derive(Default)]
struct Hits {
    bullet: u32,
    enemy: u32,
    pairs: Vec<(u64, u64)>,
    by_bullet: usize,
}

unsafe extern "C" fn count_hits(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let hits = &mut *user.cast::<Hits>();
        let (mut pairs, mut n) = (null(), 0);
        assert_eq!(
            ponko_ctx_touch_pairs(ctx, hits.bullet, hits.enemy, &mut pairs, &mut n),
            PONKO_OK
        );
        // Asked twice in one run, both see everything, and both stay valid.
        let (mut others, mut m) = (null(), 0);
        for i in 0..n {
            let pair = *pairs.add(i);
            assert_eq!(
                ponko_ctx_touched_by(ctx, pair.a, hits.enemy, &mut others, &mut m),
                PONKO_OK
            );
            assert!((0..m).any(|k| *others.add(k) == pair.b));
            hits.pairs.push((pair.a, pair.b));
            hits.by_bullet = m;
        }
    }
}

#[test]
fn touches_from_c_come_in_the_order_asked_for() {
    let mut hits = Hits::default();
    let user: *mut Hits = &mut hits;
    let (mut bullet, mut enemies) = (0, [0; 2]);
    unsafe {
        let game = ponko_game_new(c"touches".as_ptr(), 1, 1);
        ponko_game_physics(game, PonkoVec2 { x: 0.0, y: 0.0 });
        ponko_game_sim_system(game, c"hits".as_ptr(), 1, Some(count_hits), user.cast());
        let world = run_game(game, 3, |ctx| {
            let w = ponko_ctx_world(ctx);
            let [mut transform, mut body, mut collider] = [0; 3];
            ponko_transform_component(w, &mut transform);
            ponko_rigid_body_component(w, &mut body);
            ponko_collider_component(w, &mut collider);
            assert_eq!(
                ponko_component_register(w, c"Bullet".as_ptr(), 0, 1, &mut (*user).bullet),
                PONKO_OK
            );
            assert_eq!(
                ponko_component_register(w, c"Enemy".as_ptr(), 4, 4, &mut (*user).enemy),
                PONKO_OK
            );
            let mut ball = |x: f32, tag: u32, size: usize| {
                let at = PonkoTransform2D {
                    position: PonkoVec2 { x, y: 0.0 },
                    ..Default::default()
                };
                let dynamic = ponko_rigid_body(PonkoBodyKind::PONKO_BODY_DYNAMIC as u32);
                let mut shape = ponko_collider_circle(10.0);
                shape.sensor = true;
                let health = 3i32;
                fn value<T>(component: u32, v: &T, size: usize) -> PonkoValue {
                    PonkoValue {
                        component,
                        data: (v as *const T).cast(),
                        size,
                    }
                }
                let values = [
                    value(transform, &at, size_of_val(&at)),
                    value(body, &dynamic, size_of_val(&dynamic)),
                    value(collider, &shape, size_of_val(&shape)),
                    value(tag, &health, size),
                ];
                let mut e = 0;
                assert_eq!(ponko_spawn(w, values.as_ptr(), 4, &mut e), PONKO_OK, "{}", last_error());
                e
            };
            // The bullet in the middle: `a` in one event and `b` in the other.
            enemies[0] = ball(-5.0, (*user).enemy, 4);
            bullet = ball(0.0, (*user).bullet, 0);
            enemies[1] = ball(5.0, (*user).enemy, 4);
        });
        ponko_world_free(world);
    }
    let mut seen = hits.pairs.clone();
    seen.sort_unstable();
    let mut wanted = [(bullet, enemies[0]), (bullet, enemies[1])];
    wanted.sort_unstable();
    assert_eq!(seen, wanted);
    assert_eq!(hits.by_bullet, 2);
}
