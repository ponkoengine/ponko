//! The `precipitation` example, run headless with frames: its scene
//! builds, rain falls from the first frame, the ground's wetness rises
//! while it rains and falls after it stops, and snow settles. No window or
//! GPU (`examples/precipitation/scene.rs` is the example's own code).
#![cfg(feature = "3d")]

#[path = "../examples/precipitation/scene.rs"]
mod scene;

use ponko::prelude::*;
use ponko::render::{PrecipitationKind, Weather};
use std::cell::RefCell;
use std::rc::Rc;

/// Runs the example's scene for `frames` frames, calling `each` after every
/// frame's update with the frame's number.
fn run(start: scene::Start, frames: u64, mut each: impl FnMut(&mut Ctx, &mut scene::Demo, u64) + 'static) {
    let demo = Rc::new(RefCell::new(None::<scene::Demo>));
    let state = demo.clone();
    let mut n = 0;
    Game::new("precipitation", 64, 64)
        .headless_frames(true)
        .setup(move |ctx| *state.borrow_mut() = Some(scene::setup(ctx, start)))
        .system(move |ctx: &mut Ctx| {
            let mut demo = demo.borrow_mut();
            let demo = demo.as_mut().expect("set up");
            scene::update(ctx, demo);
            each(ctx, demo, n);
            n += 1;
        })
        .run_headless(frames);
}

#[test]
fn it_rains_at_once_and_the_ground_gets_wet_then_dries() {
    let seen = Rc::new(RefCell::new(Vec::<Weather>::new()));
    let log = seen.clone();
    let start = scene::Start {
        intensity: 1.0,
        ..scene::Start::default()
    };
    run(start, 600, move |ctx, _, n| {
        let p = ctx.scene3d.precipitation.as_mut().expect("rain");
        assert_eq!(p.kind, PrecipitationKind::Rain);
        assert!(p.cover.is_some(), "the shelter's cover grid");
        // Make the ground's change quick to see; stop after five seconds.
        p.build_up = 5.0;
        p.dry_up = 5.0;
        p.fade = 1.0;
        if n == 300 {
            p.intensity = 0.0;
        }
        log.borrow_mut().push(ctx.scene3d.weather);
    });
    let seen = seen.borrow();
    assert!(seen[0].intensity > 0.99, "falling from the first frame: {:?}", seen[0]);
    let wettest = seen.iter().map(|w| w.wetness).fold(0.0, f32::max);
    assert!(wettest > 0.9, "five seconds of rain soak the ground: {wettest}");
    let last = seen[seen.len() - 1];
    assert_eq!(last.intensity, 0.0, "the rain eased off over its fade");
    assert!(last.wetness < wettest - 0.2, "and the ground dried: {last:?}");
    assert_eq!(last.snow_cover, 0.0);
}

#[test]
fn snow_settles_and_none_falls_without_a_kind() {
    let cover = Rc::new(RefCell::new(0.0f32));
    let log = cover.clone();
    let snow = scene::Start {
        snow: Some(true),
        intensity: 1.0,
        still: true,
        ..scene::Start::default()
    };
    run(snow, 120, move |ctx, _, _| {
        if let Some(p) = &mut ctx.scene3d.precipitation {
            p.build_up = 1.0;
        }
        *log.borrow_mut() = ctx.scene3d.weather.snow_cover;
    });
    assert!(*cover.borrow() > 0.9, "snow settled: {}", cover.borrow());
    // The control: `KIND=none` sets no precipitation, and nothing happens.
    let calm = scene::Start {
        snow: None,
        ..scene::Start::default()
    };
    run(calm, 30, |ctx, _, _| {
        assert!(ctx.scene3d.precipitation.is_none());
        assert_eq!(ctx.scene3d.weather, Weather::default());
    });
}

#[test]
fn a_front_and_a_high_camera_and_an_inset_view_run() {
    let start = scene::Start {
        snow: Some(false),
        intensity: 1.0,
        still: false,
        high: true,
        front: true,
        inset: false,
    };
    run(start, 30, |ctx, demo, n| {
        let p = ctx.scene3d.precipitation.as_ref().expect("rain");
        let map = p.map.as_ref().expect("the front's map");
        assert_eq!(map.amount_at(vec2(-500.0, 0.0)), 1.0, "rain to the west");
        assert_eq!(map.amount_at(vec2(500.0, 0.0)), 0.0, "dry to the east");
        assert!(ctx.scene3d.camera.position.y > 700.0, "the camera is high");
        assert!(demo.high);
        if n == 0 {
            scene::toggle_inset(ctx);
        }
        if n > 0 {
            assert_eq!(ctx.scene3d.views.len(), 1, "the inset view");
        }
    });
}
