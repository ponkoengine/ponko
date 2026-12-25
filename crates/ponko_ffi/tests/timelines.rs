//! Timelines from C: played, looked up and skipped by name.
#[path = "common/mod.rs"]
mod common;
use common::{last_error, new_game, run_game};
use ponko_ffi::*;
use std::ffi::CStr;

use PonkoStatus::*;

const SLIDE: &CStr = cr#"{ "format": "ponko-timeline", "seconds": 1, "tracks": [
    { "value": "position", "keys": [{ "at": 0, "is": [0, 0], "curve": "linear" }, { "at": 1, "is": [60, 0] }] }] }"#;

fn time(world: *mut PonkoWorld, e: u64) -> (bool, f32) {
    let (mut on, mut seconds) = (false, -1.0);
    let status = unsafe { ponko_world_timeline_time(world, e, c"slide.json".as_ptr(), &mut on, &mut seconds) };
    assert_eq!(status, PONKO_OK, "{}", last_error());
    (on, seconds)
}

/// Where the entity is after `ticks`, with `start` done to it at first.
fn after(ticks: u64, start: impl Fn(*mut PonkoWorld, u64)) -> (f32, (bool, f32)) {
    let (mut e, mut component) = (0, 0);
    let size = size_of::<PonkoTransform2D>();
    unsafe {
        let world = run_game(new_game(), ticks, |ctx| {
            let source = ponko_memory_source_new(c"timelines".as_ptr());
            let bytes = SLIDE.to_bytes();
            ponko_memory_source_insert(source, c"slide.json".as_ptr(), bytes.as_ptr(), bytes.len());
            assert_eq!(ponko_ctx_add_memory_source(ctx, source), PONKO_OK);
            ponko_memory_source_free(source);
            let world = ponko_ctx_world(ctx);
            let at = PonkoTransform2D::default();
            assert_eq!(ponko_transform_component(world, &mut component), PONKO_OK);
            let value = PonkoValue {
                component,
                data: (&raw const at).cast(),
                size,
            };
            assert_eq!(ponko_spawn(world, &value, 1, &mut e), PONKO_OK, "{}", last_error());
            start(world, e);
        });
        let mut at = PonkoTransform2D::default();
        assert_eq!(ponko_get(world, e, component, (&raw mut at).cast(), size), PONKO_OK);
        let time = time(world, e);
        ponko_world_free(world);
        (at.position.x, time)
    }
}

#[test]
fn a_file_plays_forward_backwards_from_the_middle_and_at_any_speed() {
    let name = c"slide.json".as_ptr();
    let play = |world, e| assert_eq!(unsafe { ponko_world_play_timeline(world, e, name, false) }, PONKO_OK);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");

    let (x, (on, seconds)) = after(30, play);
    near(x, 30.0);
    assert!(on);
    near(seconds, 0.5);
    assert_eq!(after(70, play), (60.0, (false, 0.0)));

    let (x, _) = after(15, |world, e| unsafe {
        assert_eq!(ponko_world_play_timeline(world, e, name, true), PONKO_OK);
    });
    near(x, 45.0);

    let (x, _) = after(15, |world, e| unsafe {
        play(world, e);
        assert_eq!(ponko_world_seek_timeline(world, e, name, 0.25), PONKO_OK);
        assert_eq!(ponko_world_set_timeline_speed(world, e, name, 2.0), PONKO_OK);
    });
    near(x, 45.0);

    let skipped = after(1, |world, e| unsafe {
        play(world, e);
        assert_eq!(ponko_world_skip_timeline(world, e, name), PONKO_OK);
    });
    assert_eq!(skipped, (60.0, (false, 0.0)));

    let stopped = after(9, |world, e| unsafe {
        play(world, e);
        assert_eq!(ponko_world_stop_timeline(world, e, name), PONKO_OK);
    });
    assert_eq!(stopped, (0.0, (false, 0.0)));
}

#[test]
fn a_dead_entity_and_no_name_are_errors() {
    let world = ponko_world_new();
    unsafe {
        let mut on = false;
        let name = c"open".as_ptr();
        assert_eq!(ponko_world_play_timeline(world, 42, name, false), PONKO_NOT_FOUND);
        let null = std::ptr::null_mut();
        assert_eq!(
            ponko_world_timeline_time(world, 42, name, &mut on, null),
            PONKO_NOT_FOUND
        );
        let mut e = 0;
        ponko_spawn(world, std::ptr::null(), 0, &mut e);
        assert_ne!(ponko_world_play_timeline(world, e, std::ptr::null(), false), PONKO_OK);
        assert_ne!(
            ponko_world_timeline_time(world, e, name, std::ptr::null_mut(), null),
            PONKO_OK
        );
        ponko_world_free(world);
    }
}
