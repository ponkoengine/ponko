//! "Press E": which thing is meant, what a press does, and the prompt
//! ([`ponko::interact`]).
#![cfg(all(feature = "physics", feature = "physics3d"))]

use std::cell::RefCell;
use std::rc::Rc;

use ponko::actions::InputEvent;
use ponko::camera::CameraTarget;
use ponko::d3::{self, FirstPersonCamera};
use ponko::interact::{Usable, Used, Uses};
use ponko::prelude::*;

const E: InputEvent = InputEvent::Key(Key::E, true);
const E_UP: InputEvent = InputEvent::Key(Key::E, false);

fn game() -> Game {
    Game::new("interact", 800, 600).setup(|ctx| {
        ctx.input
            .set_action("interact", Action::Button(vec![ButtonBinding::Key(Key::E)]));
    })
}

fn target(ctx: &Ctx, user: Entity) -> Option<Entity> {
    ctx.world.get::<Uses>(user).unwrap().target()
}

/// What was used, by whom, and when.
type Log = Rc<RefCell<Vec<(u64, Used)>>>;

fn logged(game: Game) -> (Game, Log) {
    let log = Log::default();
    let into = log.clone();
    let game = game.sim_system(move |ctx: &mut Ctx| {
        let tick = ctx.time.sim_tick();
        into.borrow_mut()
            .extend(ctx.events.read::<Used>().iter().map(|u| (tick, *u)));
    });
    (game, log)
}

#[test]
fn looking_at_the_chest_or_the_door_beside_it_picks_it() {
    let mut on = game().physics(Vec2::ZERO).physics3d(Vec3::ZERO);
    on = on.sim_system(|ctx: &mut Ctx| {
        let [chest, door, walker, eyes] = *ctx.world.resource::<[Entity; 4]>();
        let tick = ctx.time.sim_tick();
        // Third person: the model's front.
        let to = |e: Entity, ctx: &Ctx| ctx.world.get::<d3::Transform>(e).unwrap().position;
        let look = if tick < 5 { chest } else { door };
        let at = to(look, ctx);
        ctx.world.get_mut::<d3::Transform>(walker).unwrap().face(at);
        // First person: the camera.
        let eye = to(eyes, ctx) + Vec3::Y * 1.6;
        let way = at - eye;
        let rig = ctx.world.resource_mut::<FirstPersonCamera>();
        rig.yaw = (-way.x).atan2(-way.z);
        rig.pitch = way.y.atan2(vec2(way.x, way.z).length());
        if tick == 12 {
            rig.yaw += std::f32::consts::PI;
        }
        if tick == 4 || tick == 9 {
            assert_eq!(target(ctx, walker), Some(look), "third person, tick {tick}");
            assert_eq!(target(ctx, eyes), Some(look), "first person, tick {tick}");
        }
        if tick == 13 {
            assert_eq!(target(ctx, eyes), None, "nothing is offered behind one's back");
        }
    });
    let _ = on.run_headless_with(14, |ctx| {
        let at = |x: f32| d3::Transform::at(vec3(x, 0.5, -1.2));
        let chest = ctx.world.spawn((at(-0.6), Usable::new("Open")));
        let door = ctx.world.spawn((at(0.6), Usable::new("Open")));
        let walker = ctx.world.spawn((d3::Transform::default(), Uses::on("interact")));
        let eyes = ctx
            .world
            .spawn((d3::Transform::default(), CameraTarget, Uses::on("interact")));
        ctx.world.insert_resource(FirstPersonCamera::default());
        ctx.world.insert_resource([chest, door, walker, eyes]);
    });

    // From above in 2D: the way it walked last, still when it stands.
    let _ = game()
        .sim_system(|ctx: &mut Ctx| {
            let [left, right, hero] = *ctx.world.resource::<[Entity; 3]>();
            let tick = ctx.time.sim_tick();
            let step = match tick {
                0..5 => -1.0,
                10..15 => 1.0,
                _ => 0.0,
            };
            ctx.world.get_mut::<d2::Transform>(hero).unwrap().position.x += step;
            if tick == 9 {
                assert_eq!(target(ctx, hero), Some(left));
            }
            if tick == 19 {
                assert_eq!(target(ctx, hero), Some(right));
            }
        })
        .run_headless_with(20, |ctx| {
            let left = ctx
                .world
                .spawn((d2::Transform::at(vec2(-20.0, 0.0)), Usable::new("Open")));
            let right = ctx
                .world
                .spawn((d2::Transform::at(vec2(20.0, 0.0)), Usable::new("Open")));
            let hero = ctx.world.spawn((d2::Transform::default(), Uses::on("interact")));
            ctx.world.insert_resource([left, right, hero]);
        });
}

#[test]
fn looking_somebody_in_the_face_is_enough_in_first_person() {
    // Eyes at 1.6, a person's face 1.55 above their feet, 0.9 away: the
    // feet are far out of view.
    for (collider, height, offered) in [(true, None, true), (false, Some(1.8), true), (false, None, false)] {
        let on = game().physics(Vec2::ZERO).physics3d(Vec3::ZERO);
        let world = on.run_headless_with(5, |ctx| {
            let mut usable = Usable::new("Talk");
            usable.height = height;
            let person = ctx.world.spawn((d3::Transform::at(vec3(0.0, 0.0, -0.9)), usable));
            if collider {
                let body = d3::Collider::capsule(1.8, 0.3).offset(Vec3::Y * 0.9);
                ctx.world.insert(person, d3::RigidBody::fixed());
                ctx.world.insert(person, body);
            }
            let me = (d3::Transform::default(), CameraTarget, Uses::on("interact"));
            let me = ctx.world.spawn(me);
            ctx.world.insert_resource(FirstPersonCamera::default());
            ctx.world.insert_resource([person, me]);
        });
        let [person, me] = *world.resource::<[Entity; 2]>();
        let target = world.get::<Uses>(me).unwrap().target();
        assert_eq!(
            target == Some(person),
            offered,
            "collider {collider}, height {height:?}"
        );
    }
}

#[test]
fn nothing_is_offered_through_a_wall() {
    use ponko::{d2 as f, d3 as d};
    for walls in [true, false] {
        let mut world = game()
            .physics(Vec2::ZERO)
            .physics3d(Vec3::ZERO)
            .run_headless_with(5, |ctx| {
                let world = &mut ctx.world;
                let deep = world.spawn((
                    d::Transform::at(vec3(0.0, 0.9, 0.0)),
                    d::Character::new(1.8, 0.35),
                    Uses::on("interact"),
                ));
                // Its own collider doesn't hide the chest.
                let chest = world.spawn((
                    d::Transform::at(vec3(0.0, 0.5, 1.7)),
                    d::RigidBody::fixed(),
                    d::Collider::cuboid(vec3(0.8, 0.8, 0.8)),
                    Usable::new("Open"),
                ));
                let flat = world.spawn((f::Transform::default(), Uses::on("interact")));
                let lever = world.spawn((f::Transform::at(vec2(30.0, 0.0)), Usable::new("Pull")));
                let mut glass = None;
                if walls {
                    world.spawn((
                        d::Transform::at(vec3(0.0, 1.0, 1.0)),
                        d::RigidBody::fixed(),
                        d::Collider::cuboid(vec3(4.0, 2.0, 0.2)),
                    ));
                    world.spawn((
                        f::Transform::at(vec2(15.0, 0.0)),
                        f::RigidBody::fixed(),
                        f::Collider::rect(vec2(4.0, 80.0)),
                    ));
                    let at = d::Transform::at(vec3(0.3, 1.0, 1.7));
                    glass = Some(world.spawn((at, Usable::new("Press").through_walls())));
                }
                world.insert_resource((deep, flat, chest, lever, glass));
            });
        type Placed = (Entity, Entity, Entity, Entity, Option<Entity>);
        let (deep, flat, chest, lever, glass) = *world.resource::<Placed>();
        let target = |e| world.get::<Uses>(e).unwrap().target();
        if walls {
            assert_eq!(target(deep), glass, "3D: only what works through walls");
            assert_eq!(target(flat), None, "2D");
        } else {
            assert_eq!((target(deep), target(flat)), (Some(chest), Some(lever)));
        }
        world.despawn(chest);
    }
}

#[test]
fn a_press_uses_once_and_a_hold_takes_its_time_or_stops() {
    let (game, log) = logged(game());
    let mut world = game
        .sim_system(|ctx: &mut Ctx| {
            let [hero, thing, _] = *ctx.world.resource::<[Entity; 3]>();
            let tick = ctx.time.sim_tick();
            let usable = |ctx: &mut Ctx, change: fn(&mut Usable)| {
                change(ctx.world.get_mut::<Usable>(thing).unwrap());
            };
            // Fed in one tick, seen at the start of the next.
            match tick {
                4 => ctx.input.feed(E), // used at once, not again while down
                14 => ctx.input.feed(E_UP),
                19 => usable(ctx, |u| u.hold = 0.5),
                20 => ctx.input.feed(E), // half a second: 30 ticks
                60 => ctx.input.feed(E_UP),
                70 => ctx.input.feed(E), // let go too early
                90 => ctx.input.feed(E_UP),
                100 => ctx.input.feed(E), // switched off meanwhile
                110 => usable(ctx, |u| u.enabled = false),
                140 => usable(ctx, |u| u.enabled = true), // still down: not a new press
                200 => ctx.input.feed(E_UP),
                210 => ctx.input.feed(E), // gone meanwhile
                220 => drop(ctx.world.despawn(thing)),
                _ => {}
            }
            if tick == 36 {
                let held = ctx.world.get::<Uses>(hero).unwrap().held();
                assert!((held - 0.26).abs() < 0.03, "about half: {held}");
            }
        })
        .run_headless_with(300, |ctx| {
            let hero = ctx.world.spawn((d2::Transform::default(), Uses::on("interact")));
            let thing = ctx
                .world
                .spawn((d2::Transform::at(vec2(30.0, 0.0)), Usable::new("Open")));
            ctx.world.insert_resource([hero, thing, thing]);
        });
    let [hero, thing, _] = *world.resource::<[Entity; 3]>();
    let log = log.borrow();
    assert!(log.iter().all(|(_, u)| (u.by, u.thing) == (hero, thing)));
    let ticks: Vec<u64> = log.iter().map(|(tick, _)| *tick).collect();
    assert_eq!(ticks, [5, 50], "the press at 5, the hold from 21 at 50");
    assert_eq!(world.query::<&Uses>().iter().next().unwrap().target(), None);
}

#[test]
fn a_button_held_through_a_wipe_does_not_use_the_door_behind_it() {
    let (game, log) = logged(game().headless_frames(true));
    let _ = game
        .sim_system(|ctx: &mut Ctx| {
            match ctx.time.sim_tick() {
                4 => ctx.input.feed(E), // through the door, and kept down
                100 => ctx.input.feed(E_UP),
                110 => ctx.input.feed(E), // a new press goes back
                _ => {}
            }
            if !ctx.events.read::<Used>().is_empty() {
                // A new room: a new player beside the door back.
                ctx.wipe(ScreenWipe::fade(0.2), |ctx| {
                    let old: Vec<Entity> = ctx
                        .world
                        .query::<(Entity, &d2::Transform)>()
                        .iter()
                        .map(|(e, _)| e)
                        .collect();
                    for e in old {
                        ctx.world.despawn(e);
                    }
                    furnish_room(ctx);
                });
            }
        })
        .run_headless_with(150, furnish_room);
    let ticks: Vec<u64> = log.borrow().iter().map(|(tick, _)| *tick).collect();
    assert_eq!(ticks, [5, 111]);
}

fn furnish_room(ctx: &mut Ctx) {
    ctx.world.spawn((d2::Transform::default(), Uses::on("interact")));
    ctx.world
        .spawn((d2::Transform::at(vec2(30.0, 0.0)), Usable::new("Open")));
}

#[test]
fn two_players_use_different_things_and_one_can_be_steered_from_outside() {
    let (game, log) = logged(game());
    let world = game
        .sim_system(|ctx: &mut Ctx| {
            let [_, other, ..] = *ctx.world.resource::<[Entity; 4]>();
            let tick = ctx.time.sim_tick();
            // A player on the server: its input comes from the network.
            ctx.world.get_mut::<Uses>(other).unwrap().down = Some(tick >= 10);
            if tick == 19 {
                ctx.input.feed(E);
            }
        })
        .run_headless_with(30, |ctx| {
            let at = |x: f32| d2::Transform::at(vec2(x, 0.0));
            let one = ctx.world.spawn((at(0.0), Uses::on("interact")));
            let two = ctx.world.spawn((at(500.0), Uses::on("interact").player(1)));
            let near_one = ctx.world.spawn((at(10.0), Usable::new("Open")));
            let near_two = ctx.world.spawn((at(520.0), Usable::new("Open")));
            ctx.world.insert_resource([one, two, near_one, near_two]);
        });
    let [one, two, near_one, near_two] = *world.resource::<[Entity; 4]>();
    let used: Vec<_> = log.borrow().iter().map(|(t, u)| (*t, u.by, u.thing)).collect();
    assert_eq!(used, [(11, two, near_two), (20, one, near_one)]);
}

#[test]
fn the_choice_holds_still_between_two_things() {
    // Exactly between them and trembling: it stays with the first.
    let changes = Rc::new(RefCell::new(Vec::new()));
    let into = changes.clone();
    let _ = game()
        .sim_system(move |ctx: &mut Ctx| {
            let hero = *ctx.world.resource::<Entity>();
            let side = if ctx.time.sim_tick().is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            ctx.world.get_mut::<d2::Transform>(hero).unwrap().position.x = side * 0.4;
            let uses = ctx.world.get_mut::<Uses>(hero).unwrap();
            uses.looking = Some(vec3(side * 0.03, -1.0, 0.0));
            let target = uses.target();
            let mut seen = into.borrow_mut();
            if seen.last() != Some(&target) {
                seen.push(target);
            }
        })
        .run_headless_with(100, |ctx| {
            for x in [-15.0, 15.0] {
                ctx.world
                    .spawn((d2::Transform::at(vec2(x, -20.0)), Usable::new("Open")));
            }
            let hero = ctx.world.spawn((d2::Transform::default(), Uses::on("interact")));
            ctx.world.insert_resource(hero);
        });
    assert_eq!(changes.borrow().len(), 1, "{:?}", changes.borrow());
}

/// The prompt on the screen: its keys and its text, as they are read out.
fn shown(ctx: &Ctx) -> Option<(String, String)> {
    let part = |name: &str| {
        let id = ctx.ui.find(name).filter(|&id| ctx.ui.is_shown(id))?;
        Some(ctx.ui.accessible_name(id)?.to_string())
    };
    Some((part("interact.0.keys")?, part("interact.0.text")?))
}

#[test]
fn the_prompt_names_the_key_of_the_device_in_use() {
    use ponko::input::{Gamepad, GamepadButton};
    let _ = Game::new("prompt", 800, 600)
        .headless_frames(true)
        .setup(|ctx| {
            ctx.input.set_action(
                "interact",
                Action::Button(vec![
                    ButtonBinding::Key(Key::E),
                    ButtonBinding::Gamepad {
                        pad: ponko::actions::GamepadSelector::Any,
                        button: GamepadButton::West,
                    },
                ]),
            );
            let hero = ctx
                .world
                .spawn((d2::Transform::at(vec2(400.0, 300.0)), Uses::on("interact")));
            ctx.world.insert_resource(hero);
            ctx.world
                .spawn((d2::Transform::at(vec2(420.0, 300.0)), Usable::new("Open")));
        })
        .add(Phase::Late, |ctx: &mut Ctx| {
            let hero = *ctx.world.resource::<Entity>();
            let pad = Gamepad::from_slot(0).unwrap();
            let shown = shown(ctx);
            match ctx.time.sim_tick() {
                5 => {
                    let (keys, text) = shown.expect("a prompt");
                    assert_eq!((&*keys, &*text), ("E", "Open"));
                    ctx.input
                        .feed(InputEvent::GamepadButton(pad, GamepadButton::East, true));
                }
                8 => {
                    let (keys, text) = shown.expect("a prompt");
                    assert_eq!((&*keys, &*text), ("West", "Open"));
                    ctx.world.get_mut::<d2::Transform>(hero).unwrap().position.x = 0.0;
                }
                12 => assert_eq!(shown, None, "nothing in reach"),
                _ => {}
            }
        })
        .run_headless(14);
}

/// How high the box of the prompt is with this theme file.
fn height_with(theme: &'static str) -> f32 {
    let mut world = game()
        .headless_frames(true)
        .setup(move |ctx| {
            ctx.assets
                .add_source(ponko::assets::MemorySource::new("theme").with("a.theme.json", theme));
            ctx.ui.load_theme("a.theme.json");
            ctx.world
                .spawn((d2::Transform::at(vec2(400.0, 300.0)), Uses::on("interact")));
            ctx.world
                .spawn((d2::Transform::at(vec2(420.0, 300.0)), Usable::new("Open")));
        })
        .add(Phase::Late, |ctx: &mut Ctx| {
            let Some(keys) = ctx.ui.find("interact.0.keys") else {
                return;
            };
            let card = ctx.ui.parent(keys).and_then(|row| ctx.ui.parent(row)).unwrap();
            let rect = ctx.ui.rect(card).unwrap();
            ctx.world.insert_resource(rect.max.y - rect.min.y);
        })
        .run_headless(10);
    world.remove_resource::<f32>().unwrap()
}

#[test]
fn the_box_of_the_prompt_has_a_style_of_its_own() {
    let usual = height_with(r#"{ "format": "ponko-ui-theme", "version": 1 }"#);
    assert!((20.0..60.0).contains(&usual), "as high as a button: {usual}");
    let roomy = r#"{ "format": "ponko-ui-theme", "version": 1, "styles": { "panel": { "padding": 40 } } }"#;
    assert_eq!(height_with(roomy), usual);
    let own = r#"{ "format": "ponko-ui-theme", "version": 1, "styles": { "prompt": { "padding": 40 } } }"#;
    assert!(height_with(own) > usual + 40.0);
}

// The recipe of the cookbook, "Doors, chests and people".
use ponko::d2::*;

// ANCHOR: interact
#[derive(Component)]
struct Door {
    open: bool,
}

#[derive(Component)]
struct Chest {
    coins: u32,
}

#[derive(Component)]
struct Villager {
    says: &'static str,
}

#[derive(Default)]
struct Purse(u32);

#[derive(Default)]
struct Speech(&'static str); // drawn by your UI

fn furnish(ctx: &mut Ctx, hero: Entity) {
    ctx.world.insert(hero, Uses::on("interact")); // the action's name
    ctx.world.spawn((
        Transform::at(vec2(200.0, 100.0)),
        Collider::rect(vec2(40.0, 10.0)),
        RigidBody::fixed(),
        Door { open: false },
        Usable::new("Open"),
    ));
    ctx.world.spawn((
        Transform::at(vec2(300.0, 100.0)),
        Chest { coins: 20 },
        Usable::new("Open").hold(0.5), // hold the button for half a second
    ));
    ctx.world.spawn((
        Transform::at(vec2(400.0, 100.0)),
        Villager { says: "Lovely day!" },
        Usable::new("Talk").within(70.0),
    ));
}

fn use_things(ctx: &mut Ctx) {
    for used in ctx.events.read::<Used>() {
        let thing = used.thing;
        if let Some(door) = ctx.world.get_mut::<Door>(thing) {
            door.open = !door.open;
            let open = door.open;
            ctx.world
                .insert(thing, Usable::new(if open { "Close" } else { "Open" }));
            if open {
                ctx.world.remove::<Collider>(thing); // walk through
            } else {
                ctx.world.insert(thing, Collider::rect(vec2(40.0, 10.0)));
            }
        } else if let Some(chest) = ctx.world.get_mut::<Chest>(thing) {
            ctx.world.resource_mut::<Purse>().0 += std::mem::take(&mut chest.coins);
            ctx.world.remove::<Usable>(thing); // empty: nothing to do here any more
        } else if let Some(villager) = ctx.world.get::<Villager>(thing) {
            ctx.world.resource_mut::<Speech>().0 = villager.says;
        }
    }
}
// ANCHOR_END: interact

#[test]
fn a_door_a_chest_and_a_villager_are_used_one_after_the_other() {
    let mut world = game()
        .physics(Vec2::ZERO)
        .sim_system(use_things)
        .sim_system(|ctx: &mut Ctx| {
            let hero = *ctx.world.resource::<Entity>();
            // Stands before each for a second, pressing in the middle of it.
            let tick = ctx.time.sim_tick();
            let x = 200.0 + 100.0 * (tick / 60).min(2) as f32;
            ctx.world.get_mut::<Transform>(hero).unwrap().position = vec2(x, 130.0);
            match tick % 60 {
                10 => ctx.input.feed(E),
                50 => ctx.input.feed(E_UP),
                _ => {}
            }
        })
        .run_headless_with(180, |ctx| {
            ctx.world.insert_resource(Purse::default());
            ctx.world.insert_resource(Speech::default());
            let hero = ctx.world.spawn((Transform::at(vec2(200.0, 130.0)),));
            ctx.world.insert_resource(hero);
            furnish(ctx, hero);
        });
    assert!(world.query::<&Door>().iter().next().unwrap().open);
    assert_eq!(world.resource::<Purse>().0, 20);
    assert_eq!(world.resource::<Speech>().0, "Lovely day!");
    let texts: Vec<String> = world.query::<&Usable>().iter().map(|u| u.text.clone()).collect();
    assert_eq!(texts.len(), 2, "the empty chest offers nothing: {texts:?}");
    assert!(texts.iter().any(|t| t == "Close"));
}

/// A level file can hold them, and a save keeps them.
#[test]
fn a_saved_world_keeps_what_can_be_used_and_who_uses_it() {
    let world = game().run_headless_with(1, |ctx| {
        ctx.world.spawn((
            d2::Transform::default(),
            Usable::new("Open").within(60.0),
            Lifetime::seconds(9.0),
        ));
        ctx.world.spawn((d2::Transform::default(), Uses::on("interact")));
    });
    let save = world.save().unwrap();
    let mut loaded = Game::new("loaded", 800, 600).run_headless(1);
    loaded.load(&save).unwrap();
    let mut things = 0;
    loaded.query::<(&Usable, &Lifetime)>().for_each(|(usable, _)| {
        assert_eq!((usable.text.as_str(), usable.within), ("Open", 60.0));
        things += 1;
    });
    loaded.query::<&Uses>().for_each(|uses| {
        assert_eq!(uses.action, "interact");
        things += 1;
    });
    assert_eq!(things, 2);
}
