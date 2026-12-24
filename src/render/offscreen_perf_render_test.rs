//! What tools hear about a game that draws without a window
//! (`Game::draw_offscreen`): the times of its frames, and that they were
//! drawn offscreen. Skips without a GPU.
use std::cell::RefCell;
use std::rc::Rc;

use super::render_test_support as support;
use crate::prelude::*;
use crate::render::{MeshData, Model};
use serde_json::{Value, json};

/// `perf.get` after 40 frames, drawn offscreen or not at all.
fn perf_after_a_run(draw: bool) -> Option<Value> {
    let answer = Rc::new(RefCell::new(Value::Null));
    let out = answer.clone();
    let mut frames = 0;
    let ran = Game::new("offscreen perf", 64, 64)
        .headless_frames(true)
        .draw_offscreen(draw)
        .system(move |ctx: &mut Ctx| {
            frames += 1;
            if frames == 40 {
                *out.borrow_mut() = crate::control::handle(ctx, "perf.get", &json!({})).expect("perf.get answers");
            }
        })
        .try_run_headless_with(40, |ctx| {
            let mesh = ctx.gfx.create_plain_mesh(&MeshData::cube(1.0));
            ctx.world.spawn((crate::d3::Transform::default(), Model::new(mesh)));
            ctx.scene3d.camera.position = vec3(0.0, 1.0, 3.0);
            ctx.scene3d.camera.look_at(Vec3::ZERO);
        });
    if let Err(error) = ran {
        assert_eq!(error.kind(), crate::error::ErrorKind::Unsupported, "{error}");
        support::skip(&error);
        return None;
    }
    let answer = answer.borrow().clone();
    Some(answer)
}

#[test]
fn perf_get_has_the_times_of_frames_drawn_offscreen() {
    let Some(perf) = perf_after_a_run(true) else { return };
    assert_eq!(perf["offscreen"], true, "{perf}");
    assert!(perf["headless"].is_null(), "{perf}");
    assert!(perf["frames"].as_u64().unwrap_or(0) > 0, "{perf}");
    for time in [&perf["frame_ms"]["avg"], &perf["cpu_ms"]["render"]] {
        assert!(time.as_f64().unwrap_or(0.0) > 0.0, "{perf}");
    }
    assert!(perf["render"]["models"].as_u64().unwrap_or(0) > 0, "{perf}");
}

#[test]
fn perf_get_says_when_nothing_was_drawn() {
    let perf = perf_after_a_run(false).expect("needs no GPU");
    assert_eq!(perf["headless"], true, "{perf}");
    let why = perf["render_inspector"]["unavailable"].to_string();
    assert!(why.contains("PONKO_OFFSCREEN"), "{why}");
}
