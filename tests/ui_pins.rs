//! Names, bars and arrows pinned over things in the world, in 2D and 3D.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use ponko::d2;
use ponko::prelude::*;
use ponko::ui::{BehindWalls, UiId, UiLayout, UiWorldPin};

#[derive(Component)]
struct Health(f32);

/// A box 40 x 10 pinned over `e`.
fn tag(ui: &mut Ui, e: Entity, offset: Vec3) -> UiId {
    let over = ui.world_layer();
    ui.panel(over)
        .layout(UiLayout::fixed(40.0, 10.0))
        .pin_to(e, offset)
        .id()
}

/// The middle of the lower edge.
fn foot(r: Rect) -> Vec2 {
    vec2(r.center().x, r.max.y)
}

/// A headless game with frames; `play` gets the frame's number and where
/// each of `setup`'s nodes was shown in the frame before.
fn run(
    frames: u64,
    setup: impl FnOnce(&mut Ctx) -> Vec<UiId> + 'static,
    mut play: impl FnMut(&mut Ctx, u64, &[Option<Rect>]) + 'static,
) {
    let ids = Rc::new(RefCell::new(Vec::new()));
    let made = ids.clone();
    Game::new("pins", 640, 360)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let rects: Vec<_> = ids
                .borrow()
                .iter()
                .map(|&id| ctx.ui.rect(id).filter(|r| r.size() != Vec2::ZERO))
                .collect();
            play(ctx, ctx.time.frame(), &rects);
        })
        .run_headless_with(frames, move |ctx| *made.borrow_mut() = setup(ctx));
}

/// Shown and `at` its foot, to the pixel.
#[track_caller]
fn assert_over(rect: Option<Rect>, at: Vec2) {
    let r = rect.expect("the tag shows");
    assert!(foot(r).distance(at) < 1.0, "{:?} is not at {at:?}", foot(r));
}

#[test]
fn a_name_stays_over_a_thing_in_2d_also_when_the_camera_moves_after_it() {
    let hero = Rc::new(RefCell::new(None));
    let (made, seen) = (hero.clone(), Rc::new(RefCell::new(0)));
    let checks = seen.clone();
    run(
        12,
        move |ctx| {
            let e = ctx.world.spawn((d2::Transform::at(vec2(100.0, 100.0)),));
            *made.borrow_mut() = Some(e);
            vec![tag(&mut ctx.ui, e, vec3(0.0, -24.0, 0.0))]
        },
        move |ctx, frame, rects| {
            let e = hero.borrow().unwrap();
            if frame > 1 {
                // Where the last frame's camera drew it.
                let at = ctx.world.get::<d2::Transform>(e).unwrap().position;
                let expect = ctx.camera.world_to_screen(at - vec2(0.0, 24.0));
                assert_over(rects[0], expect);
                *checks.borrow_mut() += 1;
            }
            ctx.world.get_mut::<d2::Transform>(e).unwrap().position += vec2(7.0, 3.0);
            ctx.camera.zoom = 1.5;
            ctx.camera.look_at(vec2(100.0 + 9.0 * frame as f32, 90.0));
        },
    );
    assert!(*seen.borrow() > 5);
}

#[cfg(feature = "3d")]
mod three {
    use super::*;
    use ponko::camera::Viewport;
    use ponko::d3;

    fn at(ctx: &mut Ctx, p: Vec3) -> Entity {
        ctx.world.spawn((d3::Transform::at(p),))
    }

    /// Looking along -Z from 10 units away.
    fn look(ctx: &mut Ctx) {
        ctx.scene3d.camera.position = vec3(0.0, 0.0, 10.0);
        ctx.scene3d.camera.look_at(Vec3::ZERO);
    }

    #[test]
    fn tags_show_in_front_of_the_camera_and_near_it_only() {
        run(
            4,
            |ctx| {
                look(ctx);
                let places = [Vec3::ZERO, Vec3::Z * 20.0, Vec3::Z * -60.0, Vec3::X * 300.0];
                places
                    .map(|p| {
                        let e = at(ctx, p);
                        tag(&mut ctx.ui, e, Vec3::Y)
                    })
                    .to_vec()
            },
            |ctx, frame, rects| {
                if frame < 2 {
                    return;
                }
                let expect = ctx.scene3d.camera.world_to_screen(Vec3::Y).unwrap();
                assert_over(rects[0], expect);
                assert_eq!(rects[1..], [None, None, None], "behind, too far away, to the side");
            },
        );
    }

    #[test]
    fn an_arrow_at_the_edge_leads_to_a_goal_behind_the_player() {
        let arrow = Rc::new(Cell::new(None));
        let made = arrow.clone();
        run(
            8,
            move |ctx| {
                look(ctx);
                // Behind the camera and to its right.
                let goal = at(ctx, vec3(6.0, 0.0, 30.0));
                let ui = &mut ctx.ui;
                let mark = ui.panel(ui.world_layer());
                let mark = mark.layout(UiLayout::fixed(40.0, 40.0)).pin_to(goal, Vec3::ZERO);
                let mark = mark.pin_anchor(vec2(0.5, 0.5)).at_edges(20.0).id();
                let arrow = ui.panel(mark).layout(UiLayout::fixed(10.0, 10.0)).id();
                ui.set_pin_arrow(mark, arrow);
                made.set(Some(arrow));
                vec![mark, arrow]
            },
            move |ctx, frame, rects| {
                if (2..4).contains(&frame) {
                    let r = rects[0].expect("it stays on the screen");
                    assert!((r.max.x - 620.0).abs() < 1.5, "20 inside the right edge: {r:?}");
                    assert!(r.min.y >= 20.0 && r.max.y <= 340.0, "{r:?}");
                    assert!(rects[1].is_some(), "the arrow shows");
                    let turn = ctx.ui.rotation(arrow.get().unwrap());
                    assert!(turn.abs() < 0.3, "and points right: {turn}");
                }
                if frame == 4 {
                    // Turned round, the goal is in view.
                    ctx.scene3d.camera.look_at(vec3(6.0, 0.0, 30.0));
                }
                if frame > 5 {
                    let r = rects[0].expect("in view");
                    assert!(r.center().distance(vec2(320.0, 180.0)) < 1.0, "{r:?}");
                    assert!(rects[1].is_none(), "no arrow is needed");
                }
            },
        );
    }

    #[test]
    fn each_view_of_a_split_screen_has_its_own_tag() {
        run(
            4,
            |ctx| {
                look(ctx);
                ctx.scene3d.camera.rect = Viewport::split(2, 0);
                let mut second = d3::View::new(ctx.scene3d.camera);
                second.camera.rect = Viewport::split(2, 1);
                second.camera.position = vec3(10.0, 0.0, 0.0);
                second.camera.look_at(Vec3::ZERO);
                ctx.scene3d.views.push(second);
                let e = at(ctx, Vec3::ZERO);
                let mine = tag(&mut ctx.ui, e, Vec3::ZERO);
                let mut pin = UiWorldPin::new(e, Vec3::ZERO);
                pin.view = 1;
                let theirs = tag(&mut ctx.ui, e, Vec3::ZERO);
                ctx.ui.set_world_pin(theirs, pin);
                pin.view = 2;
                let nobodys = tag(&mut ctx.ui, e, Vec3::ZERO);
                ctx.ui.set_world_pin(nobodys, pin);
                vec![mine, theirs, nobodys]
            },
            |_, frame, rects| {
                if frame > 1 {
                    assert_over(rects[0], vec2(160.0, 180.0));
                    assert_over(rects[1], vec2(480.0, 180.0));
                    assert_eq!(rects[2], None);
                }
            },
        );
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn a_wall_hides_a_tag_that_says_so_and_its_own_body_does_not() {
        use ponko::d3::{Collider, RigidBody};
        Game::new("walls", 640, 360)
            .physics3d(Vec3::ZERO)
            .headless_frames(true)
            .system(|ctx: &mut Ctx| {
                let pins: Vec<_> = ctx
                    .world
                    .query::<(Entity, &Health)>()
                    .iter()
                    .map(|(e, h)| (e, h.0))
                    .collect();
                if ctx.time.frame() < 4 {
                    return;
                }
                for (e, id) in pins {
                    let open = id > 0.0;
                    let id = ctx.world.get::<Tag>(e).unwrap().0;
                    assert_eq!(ctx.ui.rect(id).unwrap().size() != Vec2::ZERO, open);
                }
            })
            .run_headless_with(8, |ctx| {
                look(ctx);
                ctx.world.spawn((
                    d3::Transform::at(vec3(1.5, 0.0, 5.0)),
                    RigidBody::fixed(),
                    Collider::cuboid(vec3(1.5, 3.0, 0.2)),
                ));
                for (x, open) in [(-3.0, 1.0), (3.0, 0.0)] {
                    let at = d3::Transform::at(vec3(x, 0.0, 0.0));
                    let e = ctx.world.spawn((at, RigidBody::fixed(), Collider::sphere(0.5)));
                    let id = tag(&mut ctx.ui, e, Vec3::ZERO);
                    let mut pin = ctx.ui.world_pin(id).unwrap();
                    pin.behind_walls = BehindWalls::Hide;
                    ctx.ui.set_world_pin(id, pin);
                    ctx.world.insert(e, Health(open));
                    ctx.world.insert(e, Tag(id));
                }
            });
    }

    #[cfg(feature = "physics3d")]
    #[derive(Component)]
    struct Tag(UiId);
}

#[test]
fn a_hundred_health_bars_follow_their_value_and_leave_nothing_behind() {
    let bars = Arc::new(Mutex::new(Vec::<Entity>::new()));
    let made = bars.clone();
    Game::new("bars", 640, 360)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let bars = bars.lock().unwrap();
            let bar = |ui: &Ui, n: usize| ui.find(&format!("bar {n}"));
            let left = (0..100).filter(|&n| bar(&ctx.ui, n).is_some()).count();
            match ctx.time.frame() {
                2 => {
                    assert_eq!((bars.len(), left), (100, 100));
                    ctx.world.get_mut::<Health>(bars[3]).unwrap().0 = 0.25;
                    ctx.world.despawn(bars[7]);
                    ctx.world.remove::<Health>(bars[8]);
                }
                4 => {
                    assert_eq!(left, 98, "both are gone");
                    assert_eq!(ctx.ui.value(bar(&ctx.ui, 3).unwrap()), Some(0.25));
                    assert_eq!(ctx.ui.value(bar(&ctx.ui, 4).unwrap()), Some(1.0));
                    for e in bars.iter() {
                        ctx.world.despawn(*e);
                    }
                }
                6 => assert_eq!((bars.len(), left), (100, 0)),
                _ => {}
            }
        })
        .run_headless_with(8, move |ctx| {
            for n in 0..100 {
                let at = vec2((n % 10) as f32 * 60.0, (n / 10) as f32 * 30.0);
                ctx.world.spawn((Health(1.0), d2::Transform::at(at)));
            }
            ctx.ui
                .pin_each::<Health>(move |ui, e, health| {
                    let bar = ui.progress_bar(ui.world_layer()).value(health.0);
                    let name = format!("bar {}", made.lock().unwrap().len());
                    made.lock().unwrap().push(e);
                    bar.layout(UiLayout::fixed(48.0, 6.0))
                        .pin_to(e, vec2(0.0, -24.0))
                        .name(name)
                })
                .on_change(|ui, bar, health| ui.set_value(bar, health.0));
        });
}

#[test]
fn a_damage_number_outlives_its_enemy_and_a_name_does_not() {
    run(
        60,
        |ctx| {
            let e = ctx.world.spawn((d2::Transform::at(vec2(100.0, 100.0)),));
            let name = tag(&mut ctx.ui, e, Vec3::ZERO);
            let over = ctx.ui.world_layer();
            let hit = ctx.ui.label(over, "12").pin_to(e, Vec2::ZERO).for_seconds(0.5).id();
            let bar = ctx.ui.label(over, "bar").pin_to(e, Vec2::ZERO).keep(0.2).id();
            ctx.world.insert(e, Health(1.0));
            vec![name, hit, bar]
        },
        |ctx, frame, rects| {
            if frame == 5 {
                assert!(rects.iter().all(Option::is_some));
                let e = ctx.world.query::<(Entity, &Health)>().iter().next().unwrap().0;
                ctx.world.despawn(e);
            }
            let shown: Vec<bool> = rects.iter().map(Option::is_some).collect();
            match frame {
                8 => assert_eq!(shown, [false, true, true]),
                24 => assert_eq!(shown, [false, true, false]),
                40 => assert_eq!(shown, [false, false, false]),
                _ => {}
            }
        },
    );
}

#[test]
fn tags_kept_apart_go_up_instead_of_covering_each_other() {
    run(
        4,
        |ctx| {
            [100.0, 110.0]
                .map(|x| {
                    let e = ctx.world.spawn((d2::Transform::at(vec2(x, 100.0)),));
                    let id = tag(&mut ctx.ui, e, Vec3::ZERO);
                    let mut pin = ctx.ui.world_pin(id).unwrap();
                    pin.keep_apart = true;
                    ctx.ui.set_world_pin(id, pin);
                    id
                })
                .to_vec()
        },
        |_, frame, rects| {
            if frame > 1 {
                let (a, b) = (rects[0].unwrap(), rects[1].unwrap());
                assert_eq!((a.min.y - b.min.y).abs(), 10.0, "{a:?} {b:?}");
            }
        },
    );
}

#[test]
fn a_level_load_takes_the_tags_of_the_old_level_away() {
    // The new level's only thing gets the id of the old one's.
    let mut level = String::new();
    Game::new("level", 1, 1).run_headless_with(0, |ctx| {
        ctx.world.spawn((d2::Transform::at(vec2(50.0, 60.0)),));
        level = serde_json::to_string(&ctx.world.save().unwrap()).unwrap();
    });
    run(
        6,
        move |ctx| {
            ctx.assets
                .add_source(ponko::assets::MemorySource::new("mem").with("two.json", level));
            let _ = ctx.ui.pin_each::<d2::Transform>(|ui, e, at| {
                ui.label(ui.world_layer(), "")
                    .name(format!("at {}", at.position.x))
                    .pin_to(e, Vec3::ZERO)
            });
            let hero = ctx.world.spawn((d2::Transform::at(vec2(300.0, 200.0)),));
            vec![tag(&mut ctx.ui, hero, Vec3::ZERO)]
        },
        |ctx, frame, rects| match frame {
            3 => {
                assert!(rects[0].is_some(), "the hero's tag shows");
                assert!(ctx.ui.try_find("at 300").is_ok());
                let hero = ctx.world.query::<Entity>().iter().next().unwrap();
                ctx.load_scene("two.json").unwrap();
                assert!(ctx.world.is_alive(hero), "the id names a thing of the new level");
            }
            5 => {
                assert!(rects[0].is_none(), "the hero's tag went with the hero");
                assert!(ctx.ui.try_find("at 300").is_err(), "so did the one of pin_each");
                assert!(ctx.ui.try_find("at 50").is_ok(), "the new thing has its own");
            }
            _ => {}
        },
    );
}
