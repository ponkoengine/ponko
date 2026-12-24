//! Pointing at things in the world: which one is on top, clicks, drags and the
//! selection box, in 2D and 3D.

use std::cell::RefCell;
use std::rc::Rc;

use ponko::actions::InputEvent;
use ponko::d2::{Sprite, Transform};
use ponko::prelude::*;

#[derive(Component)]
struct Card;
#[derive(Component)]
struct Slot;

/// A headless game of `frames` frames with one tick each.
fn run(
    frames: u64,
    setup: impl FnOnce(&mut Ctx) + 'static,
    feed: impl Fn(&mut Ctx, u64) + 'static,
    play: impl FnMut(&mut Ctx) + 'static,
) -> World {
    Game::new("pointer", 640, 360)
        .headless_frames(true)
        .add(Phase::Input, move |ctx: &mut Ctx| feed(ctx, ctx.time.frame()))
        .system(play)
        .run_headless_with(frames, setup)
}

fn press(ctx: &mut Ctx, down: bool) {
    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, down));
}

fn point(ctx: &mut Ctx, at: Vec2) {
    ctx.input.feed(InputEvent::MouseMove(at));
}

/// A card 40 x 40 at `at` with this `z`.
fn card(ctx: &mut Ctx, at: Vec2, z: f32) -> Entity {
    let picture = ctx.gfx.create_texture(40, 40, &[255; 40 * 40 * 4]);
    ctx.world.spawn((
        Card,
        Clickable::default(),
        Sprite::new(picture).with_z(z),
        Transform::at(at),
    ))
}

#[test]
fn the_card_on_top_is_clicked_also_when_turned_and_scaled() {
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let (seen, in_ticks) = (clicked.clone(), Rc::new(RefCell::new(0)));
    let ticks = in_ticks.clone();
    let cards = Rc::new(RefCell::new(Vec::new()));
    let made = cards.clone();
    Game::new("cards", 640, 360)
        .headless_frames(true)
        .add(Phase::Input, |ctx: &mut Ctx| {
            // Where all three are; where only the turned one reaches; nowhere.
            let places = [vec2(100.0, 100.0), vec2(100.0, 152.0), vec2(140.0, 140.0)];
            let f = ctx.time.frame() as usize;
            if let Some(&at) = places.get(f / 4) {
                point(ctx, at);
                match f % 4 {
                    1 => press(ctx, true),
                    2 => press(ctx, false),
                    _ => {}
                }
            }
        })
        .sim_system(move |ctx: &mut Ctx| *ticks.borrow_mut() += ctx.pointer.clicked::<Card>().len())
        .system(move |ctx: &mut Ctx| seen.borrow_mut().extend(ctx.pointer.clicked::<Card>()))
        .run_headless_with(14, move |ctx| {
            let top = card(ctx, vec2(100.0, 100.0), 3.0);
            let turned = card(ctx, vec2(100.0, 100.0), 2.0);
            let t = ctx.world.get_mut::<Transform>(turned).unwrap();
            (t.rotation, t.scale) = (std::f32::consts::FRAC_PI_4, Vec2::splat(2.0));
            let under = card(ctx, vec2(100.0, 100.0), 1.0);
            *made.borrow_mut() = vec![top, turned, under];
        });
    let cards = cards.borrow();
    assert_eq!(*clicked.borrow(), [cards[0], cards[1]]);
    assert_eq!(*in_ticks.borrow(), 2, "the simulation saw each click once");
}

#[test]
fn a_card_is_dragged_to_a_slot_or_springs_back() {
    // Lets go at frame 8 over `to`, having held the card 10 right of its middle.
    let end = |to: Vec2| {
        let mut world = run(
            40,
            |ctx| {
                let held = card(ctx, vec2(100.0, 100.0), 0.0);
                ctx.world.insert(held, Draggable::default().with_raise(10.0));
                let slot = card(ctx, vec2(300.0, 100.0), 5.0);
                ctx.world.remove::<Card>(slot);
                ctx.world.insert(slot, Slot);
            },
            move |ctx, f| match f {
                1 => point(ctx, vec2(110.0, 100.0)),
                2 => press(ctx, true),
                3..8 => point(ctx, vec2(110.0, 100.0).lerp(to, (f - 2) as f32 / 5.0)),
                8 => press(ctx, false),
                _ => {}
            },
            |ctx| {
                if ctx.time.frame() == 5 {
                    let card = ctx.pointer.dragged().expect("a card");
                    assert_eq!(
                        ctx.world.get::<Sprite>(card).unwrap().z,
                        10.0,
                        "on top while it is held"
                    );
                }
                for d in ctx.pointer.dropped() {
                    match d.onto {
                        Some(slot) if ctx.world.has::<Slot>(slot) => {
                            let place = *ctx.world.get::<Transform>(slot).unwrap();
                            ctx.world.insert(d.entity, place);
                        }
                        _ => d.put_back(ctx, 0.15),
                    }
                }
                assert!(ctx.pointer.clicks().is_empty(), "a drag is no click");
            },
        );
        let mut query = world.query::<(&Transform, &Sprite)>().filter::<With<Card>>();
        let (t, s) = query.iter().next().unwrap();
        assert_eq!(s.z, 0.0);
        t.position
    };
    assert_eq!(end(vec2(305.0, 90.0)), vec2(300.0, 100.0), "in the slot");
    assert_eq!(end(vec2(200.0, 200.0)), vec2(100.0, 100.0), "back where it was");
}

#[test]
fn what_is_gone_while_it_is_held_is_not_dropped_and_a_lost_window_puts_it_back() {
    let ended = |lose_focus: bool| {
        let mut world = run(
            12,
            |ctx| {
                let held = card(ctx, vec2(100.0, 100.0), 0.0);
                ctx.world.insert(held, Draggable::default());
            },
            move |ctx, f| match f {
                1 => point(ctx, vec2(100.0, 100.0)),
                2 => press(ctx, true),
                3..6 => point(ctx, vec2(100.0 + 20.0 * f as f32, 100.0)),
                6 if lose_focus => ctx.input.feed(InputEvent::FocusLost),
                8 => press(ctx, false),
                _ => {}
            },
            move |ctx| {
                if ctx.time.frame() == 6 && !lose_focus {
                    ctx.world.despawn(ctx.pointer.dragged().expect("a card"));
                }
                assert!(ctx.pointer.dropped().is_empty());
            },
        );
        world
            .query::<(&Transform, &Card)>()
            .iter()
            .next()
            .map(|(t, _)| t.position)
    };
    assert_eq!(ended(false), None);
    assert_eq!(ended(true), Some(vec2(100.0, 100.0)));
}

#[test]
fn the_ui_goes_first() {
    let world = run(
        8,
        |ctx| {
            card(ctx, vec2(100.0, 100.0), 0.0);
            let hud = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).id();
            ctx.ui
                .button(hud, "Shop")
                .layout(ponko::ui::UiLayout::anchored(60.0, 60.0, 80.0, 80.0));
            ctx.ui.push_modeless(hud);
        },
        |ctx, f| match f {
            1 => point(ctx, vec2(100.0, 100.0)),
            3 => press(ctx, true),
            5 => press(ctx, false),
            _ => {}
        },
        |ctx| {
            assert_eq!(ctx.pointer.hovered(), None);
            assert!(ctx.pointer.clicks().is_empty());
        },
    );
    drop(world);
}

#[test]
fn two_fingers_drag_two_cards_and_a_tap_is_one_click() {
    let clicks = Rc::new(RefCell::new(0));
    let count = clicks.clone();
    let mut world = run(
        20,
        |ctx| {
            for x in [100.0, 300.0] {
                let e = card(ctx, vec2(x, 100.0), 0.0);
                ctx.world.insert(e, Draggable::default());
            }
        },
        |ctx, f| {
            let down = vec2(0.0, 10.0 * f.saturating_sub(1).min(5) as f32);
            for (id, x) in [(1, 100.0), (2, 300.0)] {
                match f {
                    1 => ctx.input.feed(InputEvent::touch_start(id, vec2(x, 100.0))),
                    2..8 => ctx.input.feed(InputEvent::touch_move(id, vec2(x, 100.0) + down)),
                    8 => ctx.input.feed(InputEvent::touch_end(id, vec2(x, 150.0))),
                    _ => {}
                }
            }
            match f {
                12 => ctx.input.feed(InputEvent::touch_start(3, vec2(100.0, 150.0))),
                14 => ctx.input.feed(InputEvent::touch_end(3, vec2(100.0, 150.0))),
                _ => {}
            }
        },
        move |ctx| *count.borrow_mut() += ctx.pointer.clicked::<Card>().len(),
    );
    let mut at: Vec<Vec2> = world.query::<&Transform>().iter().map(|t| t.position).collect();
    at.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(at, [vec2(100.0, 150.0), vec2(300.0, 150.0)]);
    assert_eq!(*clicks.borrow(), 1);
}

#[test]
fn a_box_on_the_empty_ground_selects_what_is_in_it() {
    let chosen = Rc::new(RefCell::new(Vec::new()));
    let out = chosen.clone();
    run(
        12,
        |ctx| {
            for x in [100.0, 200.0, 400.0] {
                card(ctx, vec2(x, 100.0), 0.0);
            }
        },
        |ctx, f| match f {
            1 => point(ctx, vec2(40.0, 40.0)),
            2 => press(ctx, true),
            3..7 => point(ctx, vec2(65.0, 40.0) * (f - 2) as f32),
            7 => press(ctx, false),
            _ => {}
        },
        move |ctx| {
            if let Some(b) = ctx.pointer.selection_box(MouseButton::Left)
                && b.done
            {
                out.borrow_mut().push(ctx.inside_box::<Card>(b.rect).len());
            }
        },
    );
    assert_eq!(*chosen.borrow(), [2], "once, with the two cards in it");
}

#[cfg(feature = "3d")]
mod three {
    use super::*;
    use ponko::d3;
    use ponko::render::{MaterialDesc, MeshData};

    /// A camera high up that looks down at a slant.
    fn look_down(ctx: &mut Ctx) {
        ctx.scene3d.camera.position = vec3(0.0, 12.0, 12.0);
        ctx.scene3d.camera.look_at(Vec3::ZERO);
    }

    fn tower(ctx: &mut Ctx, at: Vec3) -> Entity {
        let gray = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), gray);
        ctx.world.spawn((
            Card,
            Clickable::default(),
            Model::new(cube),
            d3::Transform {
                scale: vec3(1.0, 3.0, 1.0),
                ..d3::Transform::at(at)
            },
        ))
    }

    #[test]
    fn the_nearest_model_is_the_one_and_it_is_dragged_over_the_ground() {
        let first = Rc::new(RefCell::new(None));
        let hit = first.clone();
        let mut world = run(
            12,
            |ctx| {
                look_down(ctx);
                tower(ctx, vec3(0.0, 0.0, -4.0));
                let near = tower(ctx, vec3(0.0, 0.0, 2.0));
                ctx.world.insert(near, Draggable::default());
            },
            |ctx, f| {
                // From the top of the near tower to where (3, 0, 2) + the same way is.
                let on = |x: f32| ctx.scene3d.camera.world_to_screen(vec3(x, 1.0, 2.5)).unwrap();
                let (from, to) = (on(0.0), on(3.0));
                match f {
                    1 => point(ctx, from),
                    2 => press(ctx, true),
                    3..8 => point(ctx, from.lerp(to, (f - 2) as f32 / 5.0)),
                    8 => press(ctx, false),
                    _ => {}
                }
            },
            move |ctx| {
                if ctx.time.frame() == 1 {
                    *hit.borrow_mut() = ctx.pointer.hovered();
                }
            },
        );
        let near = first.borrow().expect("a tower under the mouse");
        let at = world.get::<d3::Transform>(near).unwrap().position;
        assert!(
            at.distance(vec3(3.0, 0.0, 2.0)) < 0.02,
            "it went along the ground: {at}"
        );
        let _ = &mut world;
    }

    #[test]
    fn units_are_selected_with_a_box_from_a_slanted_camera() {
        run(
            2,
            |ctx| {
                look_down(ctx);
                for x in [-2.0, 0.0, 2.0, 9.0] {
                    tower(ctx, vec3(x, 0.0, 0.0));
                }
            },
            |_, _| {},
            |ctx| {
                let camera = ctx.scene3d.camera;
                let corner = |p: Vec3| camera.world_to_screen(p).unwrap();
                let (a, b) = (corner(vec3(-3.0, 0.0, -2.0)), corner(vec3(3.0, 0.0, 2.0)));
                let rect = Rect {
                    min: a.min(b),
                    max: a.max(b),
                };
                assert_eq!(ctx.inside_box::<Card>(rect).len(), 3);
            },
        );
    }
}
