//! Ambient emitters at world scale, checked headless: which emitters get
//! voices, which voices are heard past the limit, where an area is heard
//! from, that starting and stealing fade instead of clicking, and that
//! positions stay exact far from the origin.
#![cfg(feature = "3d")]

use ponko::audio::{AmbientEmitter, AmbientId, AmbientShape, AudioRolloff};
use ponko::d3::{AudioListener, AudioSettings};
use ponko::math::DVec3;
use ponko::prelude::*;

const RATE: u32 = 48_000;

/// The emitters a test placed, in the order it placed them.
struct Ids(Vec<AmbientId>);

/// Runs whole headless frames: `setup` once, then `each(ctx, frame)` early
/// in every frame (0, 1, ...). A frame's sound update runs at its end, so
/// `each` sees what the frame before it decided.
fn frames(count: u64, setup: impl FnOnce(&mut Ctx) + 'static, mut each: impl FnMut(&mut Ctx, u64) + 'static) {
    let mut frame = 0;
    Game::new("ambient", 1, 1)
        .headless_frames(true)
        .setup(setup)
        .system(move |ctx: &mut Ctx| {
            each(ctx, frame);
            frame += 1;
        })
        .run_headless(count);
}

fn ids(ctx: &Ctx) -> Vec<AmbientId> {
    ctx.world.resource::<Ids>().0.clone()
}

fn listen_at(ctx: &mut Ctx, position: Vec3) {
    ctx.audio.set_listener(Some(AudioListener {
        position,
        rotation: Quat::IDENTITY,
    }));
}

fn point(x: f64, z: f64) -> AmbientShape {
    AmbientShape::point(DVec3::new(x, 0.0, z))
}

fn reach(max_distance: f32) -> AudioSettings {
    AudioSettings::default().with_max_distance(max_distance)
}

/// A second of a constant level: any jump in it is a click.
fn level(ctx: &mut Ctx, value: f32) -> Sound {
    ctx.audio.create(RATE, &vec![value; RATE as usize])
}

#[test]
fn only_emitters_in_earshot_get_voices() {
    frames(
        3,
        |ctx| {
            listen_at(ctx, Vec3::ZERO);
            let hum = ctx.audio.create(8_000, &[0.1; 8_000]);
            let list = [
                (point(50.0, 0.0), 100.0),
                (point(150.0, 0.0), 100.0),
                (point(0.0, -150.0), 300.0),
                (point(20_000.0, 0.0), 300.0),
            ]
            .map(|(shape, max)| {
                ctx.audio
                    .add_ambient(AmbientEmitter::new(hum, shape).with_settings(reach(max)))
            });
            ctx.world.insert_resource(Ids(list.to_vec()));
        },
        |ctx, frame| {
            if frame == 0 {
                return;
            }
            let ids = ids(ctx);
            let heard: Vec<bool> = ids.iter().map(|&id| ctx.audio.ambient_heard(id).is_some()).collect();
            assert_eq!(heard, [true, false, true, false]);
            let stats = ctx.audio.ambient_stats();
            assert_eq!((stats.registered, stats.in_range), (4, 2));
            assert!(stats.checked < 4, "the far one isn't even looked at: {stats:?}");
            let started = ctx.audio.started();
            assert!(started.is_empty(), "voices start once, not every frame: {started:?}");
        },
    );
}

#[test]
fn walking_away_releases_a_voice_and_coming_back_starts_one() {
    frames(
        5,
        |ctx| {
            listen_at(ctx, Vec3::ZERO);
            let hum = ctx.audio.create(8_000, &[0.1; 8_000]);
            let id = ctx
                .audio
                .add_ambient(AmbientEmitter::new(hum, point(30.0, 0.0)).with_settings(reach(100.0)));
            ctx.world.insert_resource(Ids(vec![id]));
        },
        |ctx, frame| {
            let id = ids(ctx)[0];
            match frame {
                1 => {
                    assert!(ctx.audio.ambient_heard(id).is_some());
                    listen_at(ctx, vec3(3_000.0, 0.0, 0.0));
                }
                2 => {
                    assert!(ctx.audio.ambient_heard(id).is_none(), "out of earshot: no voice");
                    assert_eq!(ctx.audio.ambient_stats().in_range, 0);
                    listen_at(ctx, vec3(10.0, 0.0, 0.0));
                }
                3 => {
                    let heard = ctx.audio.ambient_heard(id).expect("back in earshot");
                    assert!((heard.distance - 20.0).abs() < 1e-9, "{heard:?}");
                    assert!(ctx.audio.remove_ambient(id));
                    assert!(!ctx.audio.remove_ambient(id), "removed once");
                }
                4 => {
                    assert!(ctx.audio.ambient_heard(id).is_none());
                    assert_eq!(ctx.audio.ambient_stats().registered, 0);
                }
                _ => {}
            }
        },
    );
}

// Real and virtual voices, and the mix, need the mixer.
#[cfg(feature = "audio")]
#[test]
fn the_voice_limit_keeps_priority_first_then_the_nearest() {
    frames(
        5,
        |ctx| {
            ctx.audio.open_offline(RATE);
            ctx.audio.set_voice_limit(2);
            listen_at(ctx, Vec3::ZERO);
            let hum = level(ctx, 0.1);
            let settings = reach(200.0).with_rolloff(AudioRolloff::Linear);
            let list = [(10.0, 128), (30.0, 128), (60.0, 128), (120.0, 200)].map(|(x, priority)| {
                ctx.audio.add_ambient(
                    AmbientEmitter::new(hum, point(x, 0.0))
                        .with_settings(settings)
                        .with_priority(priority),
                )
            });
            ctx.world.insert_resource(Ids(list.to_vec()));
        },
        |ctx, frame| {
            let _ = ctx.audio.render_offline(ctx.time.dt());
            let ids = ids(ctx);
            let real = |ctx: &Ctx| -> Vec<bool> {
                ids.iter()
                    .map(|&id| {
                        !ctx.audio
                            .is_virtual(ctx.audio.ambient_heard(id).expect("in earshot").voice)
                    })
                    .collect()
            };
            match frame {
                2 => {
                    // The important one, however far, then the nearest.
                    assert_eq!(real(ctx), [true, false, false, true]);
                    let count = ctx.audio.voice_count();
                    assert_eq!((count.real, count.virtualized), (2, 2));
                    // Walk up to the third.
                    listen_at(ctx, vec3(58.0, 0.0, 0.0));
                }
                4 => assert_eq!(real(ctx), [false, false, true, true], "the nearest one stole the voice"),
                _ => {}
            }
        },
    );
}

#[test]
fn an_area_is_heard_from_its_nearest_point() {
    frames(
        6,
        |ctx| {
            listen_at(ctx, vec3(50.0, 0.0, -30.0));
            let hum = ctx.audio.create(8_000, &[0.1; 8_000]);
            let river = AmbientShape::polyline(vec![
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(100.0, 0.0, 0.0),
                DVec3::new(100.0, 0.0, 400.0),
            ]);
            let forest = AmbientShape::region(DVec3::new(300.0, 0.0, 300.0), DVec3::new(700.0, 40.0, 700.0));
            let settings = reach(500.0).with_min_distance(10.0);
            let list = [river, forest].map(|shape| {
                ctx.audio
                    .add_ambient(AmbientEmitter::new(hum, shape).with_settings(settings))
            });
            ctx.world.insert_resource(Ids(list.to_vec()));
        },
        |ctx, frame| {
            let [river, forest] = ids(ctx)[..] else { unreachable!() };
            let heard = |ctx: &Ctx, id| ctx.audio.ambient_heard(id).expect("in earshot");
            match frame {
                1 => {
                    let r = heard(ctx, river);
                    assert_eq!(
                        r.nearest,
                        DVec3::new(50.0, 0.0, 0.0),
                        "straight across the first stretch"
                    );
                    assert!((r.distance - 30.0).abs() < 1e-9);
                    // -Z is forward: the river straight behind is in the middle.
                    assert!(r.pan.abs() < 1e-6, "{r:?}");
                    let f = heard(ctx, forest);
                    assert_eq!(f.nearest, DVec3::new(300.0, 0.0, 300.0), "the forest's nearest corner");
                    // Walk along the second stretch, east of it.
                    listen_at(ctx, vec3(160.0, 0.0, 250.0));
                }
                2 => {
                    let r = heard(ctx, river);
                    assert_eq!(r.nearest, DVec3::new(100.0, 0.0, 250.0));
                    assert!(r.pan < -0.99, "the river is to the left: {r:?}");
                    let f = heard(ctx, forest);
                    assert_eq!(f.nearest, DVec3::new(300.0, 0.0, 300.0));
                    assert!(f.pan > 0.5, "the forest is to the right: {f:?}");
                    // Into the forest.
                    listen_at(ctx, vec3(500.0, 2.0, 500.0));
                }
                3 => {
                    let f = heard(ctx, forest);
                    assert_eq!(f.distance, 0.0, "all around inside");
                    assert_eq!((f.gain, f.pan), (1.0, 0.0));
                    // Just outside its edge: still nearly all around.
                    listen_at(ctx, vec3(702.0, 2.0, 500.0));
                }
                4 => {
                    let f = heard(ctx, forest);
                    assert!((f.distance - 2.0).abs() < 1e-9);
                    assert!(f.pan < 0.0 && f.pan > -0.25, "narrow near the edge: {f:?}");
                }
                _ => {}
            }
        },
    );
}

/// The largest jump between two frames of the mix, either channel.
fn largest_step(previous: &mut [f32; 2], mix: &[[f32; 2]]) -> f32 {
    let mut step = 0.0f32;
    for frame in mix {
        for c in 0..2 {
            step = step.max((frame[c] - previous[c]).abs());
        }
        *previous = *frame;
    }
    step
}

#[derive(Default)]
struct Steps {
    previous: [f32; 2],
    largest: f32,
    plain: f32,
}

// Real and virtual voices, and the mix, need the mixer.
#[cfg(feature = "audio")]
#[test]
fn starting_and_stealing_fade_instead_of_clicking() {
    frames(
        40,
        |ctx| {
            ctx.audio.open_offline(RATE);
            ctx.audio.set_voice_limit(1);
            listen_at(ctx, Vec3::ZERO);
            let (high, low) = (level(ctx, 0.5), level(ctx, -0.5));
            // Full volume within 50 m: what's heard is the level itself.
            let settings = reach(200.0).with_min_distance(50.0);
            let list = [(high, 3.0), (low, 6.0)].map(|(sound, x)| {
                ctx.audio
                    .add_ambient(AmbientEmitter::new(sound, point(x, 0.0)).with_settings(settings))
            });
            ctx.world.insert_resource(Ids(list.to_vec()));
            ctx.world.insert_resource(high);
            ctx.world.insert_resource(Steps::default());
        },
        |ctx, frame| {
            let ids = ids(ctx);
            if frame == 10 {
                // The second takes the only voice from the first.
                assert!(!ctx.audio.is_virtual(ctx.audio.ambient_heard(ids[0]).unwrap().voice));
                ctx.audio.set_ambient_priority(ids[1], 250);
            }
            if frame == 20 {
                assert!(!ctx.audio.is_virtual(ctx.audio.ambient_heard(ids[1]).unwrap().voice));
                // Then everything goes and one sound plays from its start,
                // unfaded: the measure must see that jump (the control).
                for &id in &ids {
                    ctx.audio.remove_ambient(id);
                }
            }
            if frame == 30 {
                let high = *ctx.world.resource::<Sound>();
                ctx.audio.play(high);
            }
            let mix = ctx.audio.render_offline(ctx.time.dt());
            let steps = ctx.world.resource_mut::<Steps>();
            let mut previous = steps.previous;
            let step = largest_step(&mut previous, &mix);
            steps.previous = previous;
            if frame < 30 {
                steps.largest = steps.largest.max(step);
            } else {
                steps.plain = steps.plain.max(step);
            }
            if frame == 39 {
                let (largest, plain) = (steps.largest, steps.plain);
                assert!(plain > 0.2, "an unfaded start jumps (control): {plain}");
                assert!(largest < 0.02, "starts, steals and removals glide: {largest}");
            }
        },
    );
}

#[test]
fn a_moving_point_keeps_its_voice() {
    frames(
        30,
        |ctx| {
            listen_at(ctx, Vec3::ZERO);
            let hum = ctx.audio.create(8_000, &[0.1; 8_000]);
            let id = ctx
                .audio
                .add_ambient(AmbientEmitter::new(hum, point(-40.0, -10.0)).with_settings(reach(100.0)));
            ctx.world.insert_resource(Ids(vec![id]));
        },
        |ctx, frame| {
            let id = ids(ctx)[0];
            if frame == 0 {
                return;
            }
            let voice = ctx.audio.ambient_heard(id).expect("in earshot").voice;
            if frame == 1 {
                ctx.world.insert_resource(voice);
            }
            assert_eq!(*ctx.world.resource::<Playing>(), voice, "the same voice all along");
            // Driving past at 30 m/s, across grid cells.
            let x = -40.0 + 0.5 * frame as f64;
            ctx.audio.set_ambient_shape(id, point(x, -10.0));
            if frame > 2 {
                let heard = ctx.audio.ambient_heard(id).unwrap();
                assert!((heard.nearest.x - (x - 0.5)).abs() < 1e-9, "{heard:?}");
            }
        },
    );
}

#[test]
fn positions_stay_exact_a_thousand_kilometres_out() {
    const FAR: f64 = 1_000_000.0;
    // An `f32` there is 6.25 cm apart: two centimetres disappear.
    assert_eq!((FAR + 0.02) as f32, FAR as f32);
    frames(
        4,
        |ctx| {
            // The game keeps its numbers small by moving the origin, as
            // the renderer's large worlds do.
            ponko::origin::shift(ctx, vec3(FAR as f32, 0.0, 0.0));
            listen_at(ctx, Vec3::ZERO);
            let hum = ctx.audio.create(8_000, &[0.1; 8_000]);
            let settings = reach(100.0).with_min_distance(0.001);
            let id = ctx.audio.add_ambient(
                // Two centimetres to the listener's right.
                AmbientEmitter::new(hum, AmbientShape::point(DVec3::new(FAR + 0.02, 0.0, 0.0))).with_settings(settings),
            );
            let river = ctx.audio.add_ambient(
                AmbientEmitter::new(
                    hum,
                    AmbientShape::line(DVec3::new(FAR - 500.0, 0.0, 3.25), DVec3::new(FAR + 500.0, 0.0, 3.25)),
                )
                .with_settings(settings),
            );
            ctx.world.insert_resource(Ids(vec![id, river]));
        },
        |ctx, frame| {
            let [id, river] = ids(ctx)[..] else { unreachable!() };
            match frame {
                1 => {
                    let heard = ctx.audio.ambient_heard(id).expect("in earshot");
                    assert!((heard.distance - 0.02).abs() < 1e-9, "{heard:?}");
                    assert!(heard.pan > 0.99, "to the right: {heard:?}");
                    assert!((heard.gain - 0.05).abs() < 1e-4, "inverse distance: {heard:?}");
                    let r = ctx.audio.ambient_heard(river).unwrap();
                    assert_eq!(r.nearest, DVec3::new(FAR, 0.0, 3.25));
                    // Moving the origin again moves nothing that is heard.
                    ponko::origin::shift(ctx, vec3(1_024.0, 0.0, 0.0));
                    listen_at(ctx, vec3(-1_024.0, 0.0, 0.0));
                }
                2 | 3 => {
                    let heard = ctx.audio.ambient_heard(id).unwrap();
                    assert!((heard.distance - 0.02).abs() < 1e-9, "{heard:?}");
                    assert!(heard.pan > 0.99);
                }
                _ => {}
            }
        },
    );
}

#[test]
fn an_emitter_that_moves_is_heard_wherever_it_comes_near() {
    // A tram with its hum on it, and somebody at a stop on its way.
    let stop = vec3(260.0, 0.0, 260.0);
    frames(
        40,
        move |ctx| {
            listen_at(ctx, stop);
            let hum = level(ctx, 0.2);
            let tram = AmbientEmitter::new(hum, point(56.0, 56.0)).with_settings(reach(200.0));
            let tram = ctx.audio.add_ambient(tram);
            ctx.world.insert_resource(Ids(vec![tram]));
        },
        move |ctx, frame| {
            let tram = ids(ctx)[0];
            let along = |frame: u64| 56.0 + 5.0 * frame as f64;
            if frame > 0 {
                let away = DVec3::new(along(frame - 1), 0.0, along(frame - 1)).distance(stop.as_dvec3());
                let heard = ctx.audio.ambient_heard(tram);
                assert_eq!(heard.is_some(), away < 200.0, "{away} m away");
            }
            ctx.audio.set_ambient_shape(tram, point(along(frame), along(frame)));
        },
    );
}
