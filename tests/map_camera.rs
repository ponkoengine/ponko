//! The camera the player steers over a map: what is under the pointer stays
//! there, and it moves the same at every frame rate.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ponko::actions::InputEvent;
use ponko::prelude::*;

/// Runs a game of `seconds` at `hz` frames a second and returns what `see`
/// saw at the end. `feed` gives the frame's input.
fn run<T: 'static>(
    hz: u32,
    seconds: f32,
    setup: impl FnOnce(&mut Ctx) + 'static,
    feed: impl Fn(&mut Ctx, u32) + 'static,
    see: impl Fn(&mut Ctx, u32) -> T + 'static,
) -> T {
    let seen = Rc::new(RefCell::new(None));
    let out = seen.clone();
    let count = Rc::new(RefCell::new(0));
    let frame = count.clone();
    Game::new("map", 1280, 720)
        .fixed_hz(hz)
        .headless_frames(true)
        .headless_frame_duration(Duration::from_secs_f64(1.0 / f64::from(hz)))
        .add(Phase::Input, move |ctx: &mut Ctx| {
            *frame.borrow_mut() += 1;
            feed(ctx, *frame.borrow());
        })
        .add(Phase::Late, move |ctx: &mut Ctx| {
            *out.borrow_mut() = Some(see(ctx, *count.borrow()));
        })
        .run_headless_with((seconds * hz as f32).round() as u64, setup);
    seen.take().expect("a frame")
}

#[test]
fn the_2d_map_crosses_the_same_at_every_frame_rate_and_zoom() {
    use ponko::d2::MapCamera;
    let went = |hz: u32, zoom: f32| {
        run(
            hz,
            1.0,
            move |ctx| {
                let mut map = MapCamera::new(Vec2::ZERO);
                map.zoom = zoom;
                ctx.world.insert_resource(map);
            },
            |ctx, _| ctx.input.feed(InputEvent::Key(Key::D, true)),
            |ctx, _| ctx.camera.center().x * ctx.camera.zoom,
        )
    };
    // Pixels of the screen in a second: 900, less what the easing is behind.
    let ends = [(30, 1.0), (144, 1.0), (60, 0.5), (60, 4.0)].map(|(hz, zoom)| went(hz, zoom));
    for end in ends {
        assert!(
            (end - ends[0]).abs() < 45.0 && (700.0..900.0).contains(&end),
            "{ends:?}"
        );
    }
}

#[test]
fn the_2d_wheel_zooms_to_the_pointer_and_the_map_stays_in_its_bounds() {
    use ponko::d2::MapCamera;
    let at = vec2(1000.0, 200.0);
    let level = Rect::new(0.0, 0.0, 4000.0, 3000.0);
    let start = move |ctx: &mut Ctx| {
        ctx.world
            .insert_resource(MapCamera::new(vec2(2000.0, 1500.0)).with_bounds(level));
    };
    let (under, zoom) = run(
        60,
        1.0,
        start,
        move |ctx, frame| {
            ctx.input.feed(InputEvent::MouseMove(at));
            if (5..10).contains(&frame) {
                ctx.input.feed(InputEvent::MouseWheel(vec2(0.0, 1.0)));
            }
        },
        move |ctx, _| (ctx.camera.screen_to_world(at), ctx.camera.zoom),
    );
    let before = vec2(2000.0, 1500.0) + (at - vec2(640.0, 360.0));
    assert!(under.distance(before) < 0.1, "{under} is where {before} was");
    assert!((zoom - 1.15f32.powi(5)).abs() < 1e-3, "{zoom}");

    let middle = run(
        60,
        5.0,
        start,
        |ctx, _| ctx.input.feed(InputEvent::Key(Key::A, true)),
        |ctx, _| ctx.camera.center(),
    );
    assert!(level.contains(middle) && middle.x < 700.0, "{middle}");
}

#[test]
fn a_drag_goes_on_over_a_panel_and_ends_when_a_menu_opens() {
    use ponko::d2::MapCamera;
    let dragged = |menu: bool| {
        run(
            60,
            1.0,
            |ctx| {
                let mut map = MapCamera::new(Vec2::ZERO);
                map.edge = 0.0;
                ctx.world.insert_resource(map);
            },
            move |ctx, frame| {
                let at = vec2(900.0 - 10.0 * frame as f32, 300.0);
                ctx.input.feed(InputEvent::MouseMove(at));
                if frame == 5 {
                    ctx.input.feed(InputEvent::Mouse(MouseButton::Middle, true));
                }
                if frame == 20 {
                    let page = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).id();
                    ctx.ui.panel(page).layout(ponko::ui::UiLayout::fill());
                    if menu {
                        ctx.ui.push_modal(page);
                    }
                }
            },
            |ctx, _| ctx.camera.center().x,
        )
    };
    let (panel, menu) = (dragged(false), dragged(true));
    assert!((panel - 550.0).abs() < 25.0, "over a panel: {panel}");
    assert!((menu - 150.0).abs() < 25.0, "under a menu: {menu}");
}

#[cfg(feature = "3d")]
mod three {
    use super::*;
    use ponko::d3::MapCamera;

    fn hill(at: Vec2) -> f32 {
        8.0 * (-at.length_squared() / 400.0).exp()
    }

    /// The ground at `screen` on the hill, by marching along the ray.
    fn ground(ctx: &Ctx, screen: Vec2) -> Vec3 {
        let (from, dir) = ctx.scene3d.camera.screen_ray(screen);
        let mut at = from;
        while at.y > hill(vec2(at.x, at.z)) {
            at += dir * 0.002;
        }
        at
    }

    fn on_the_hill(ctx: &mut Ctx) {
        ctx.world
            .insert_resource(MapCamera::new(vec3(4.0, 0.0, 6.0)).with_ground(hill));
    }

    #[test]
    fn the_hill_under_the_pointer_stays_there_while_it_zooms() {
        let at = vec2(500.0, 250.0);
        let steps = 0.5; // a trackpad's or a fine wheel's
        let moved = Rc::new(RefCell::new((Vec3::ZERO, 0.0f32)));
        let log = moved.clone();
        let height = run(
            60,
            2.0,
            on_the_hill,
            move |ctx, frame| {
                ctx.input.feed(InputEvent::MouseMove(at));
                if (30..50).contains(&frame) {
                    ctx.input.feed(InputEvent::MouseWheel(vec2(0.0, steps)));
                }
            },
            move |ctx, frame| {
                let under = ground(ctx, at);
                let mut log = log.borrow_mut();
                if frame == 29 {
                    log.0 = under;
                } else if frame > 29 {
                    log.1 = log.1.max(under.distance(log.0));
                }
                ctx.world.resource::<MapCamera>().height
            },
        );
        assert!(height < 8.1, "it came close: {height}");
        let most = moved.borrow().1;
        assert!(most < 0.05, "the ground under the pointer moved {most} m");
    }

    #[test]
    fn the_hill_is_held_under_the_pointer_while_it_is_dragged() {
        let place = |frame: u32| vec2(500.0, 250.0) + vec2(6.0, 3.0) * frame.saturating_sub(30).min(40) as f32;
        let moved = Rc::new(RefCell::new((Vec3::ZERO, 0.0f32)));
        let log = moved.clone();
        run(
            60,
            1.5,
            on_the_hill,
            move |ctx, frame| {
                ctx.input.feed(InputEvent::MouseMove(place(frame)));
                if frame == 30 {
                    ctx.input.feed(InputEvent::Mouse(MouseButton::Middle, true));
                }
            },
            move |ctx, frame| {
                let under = ground(ctx, place(frame));
                let mut log = log.borrow_mut();
                if frame == 30 {
                    log.0 = under;
                } else if frame > 30 {
                    log.1 = log.1.max(under.distance(log.0));
                }
            },
        );
        let most = moved.borrow().1;
        assert!(most < 0.05, "the ground under the pointer moved {most} m");
    }

    #[test]
    fn the_map_is_crossed_as_fast_far_out_and_at_every_frame_rate() {
        let went = |hz: u32, height: f32| {
            run(
                hz,
                1.0,
                move |ctx| {
                    let mut map = MapCamera::new(Vec3::ZERO);
                    map.height = height;
                    ctx.world.insert_resource(map);
                },
                |ctx, _| ctx.input.feed(InputEvent::Key(Key::W, true)),
                // Its way, in its height: what the player sees go by.
                |ctx, _| -ctx.world.resource::<MapCamera>().target.y / ctx.scene3d.camera.position.y,
            )
        };
        let ends = [(30, 25.0), (144, 25.0), (60, 10.0), (60, 60.0)].map(|(hz, height)| went(hz, height));
        for end in ends {
            assert!((end - ends[0]).abs() < 0.06 && end > 1.0, "{ends:?}");
        }
    }

    #[test]
    fn fingers_and_go_to_move_it_and_a_menu_keeps_it_still() {
        // One finger drags the ground along.
        let place = |frame: u32| vec2(640.0, 360.0) + vec2(10.0, 0.0) * frame.saturating_sub(5).min(20) as f32;
        let x = run(
            60,
            1.0,
            |ctx| ctx.world.insert_resource(MapCamera::new(Vec3::ZERO)),
            move |ctx, frame| match frame {
                5 => ctx.input.feed(InputEvent::touch_start(1, place(5))),
                6.. => ctx.input.feed(InputEvent::touch_move(1, place(frame))),
                _ => {}
            },
            |ctx, _| ctx.world.resource::<MapCamera>().target.x,
        );
        assert!(x < -3.0, "the map came along to the right: {x}");

        let there = run(
            60,
            1.0,
            |ctx| {
                let mut map = MapCamera::new(Vec3::ZERO);
                map.go_to(vec3(30.0, 0.0, -20.0), 0.5);
                ctx.world.insert_resource(map);
                let menu = ctx.ui.root().id();
                ctx.ui.push_modal(menu);
            },
            |ctx, _| ctx.input.feed(InputEvent::Key(Key::D, true)),
            |ctx, _| ctx.world.resource::<MapCamera>().target,
        );
        assert!(there.distance(vec2(30.0, -20.0)) < 1e-3, "{there}");
    }
}
