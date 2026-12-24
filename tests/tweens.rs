//! Tweens: values in the world on their way to others.

use ponko::d2::Transform;
use ponko::prelude::*;
use ponko::tween::Tweens;
use serde::{Deserialize, Serialize};

const TICK: f32 = 1.0 / 60.0;

/// What a tween does to an entity, tick by tick.
fn play(ticks: u64, tween: Tween) -> Vec<Transform> {
    #[derive(Default)]
    struct Seen(Vec<Transform>);
    let world = Game::new("tween", 1, 1)
        .add(Phase::SimLast, |ctx: &mut Ctx| {
            let now = ctx.world.query::<&Transform>().iter().next().copied();
            ctx.world.resource_mut::<Seen>().0.extend(now);
        })
        .run_headless_with(ticks, move |ctx| {
            ctx.world.insert_resource(Seen::default());
            let e = ctx.world.spawn((Transform::at(vec2(10.0, 0.0)),));
            ctx.world.tween(e, tween.clone());
        });
    std::mem::take(&mut { world }.resource_mut::<Seen>().0)
}

fn near(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-3
}

#[test]
fn steps_play_in_a_row_and_together_and_end_where_they_say() {
    let right = Tween::move_by(vec2(60.0, 0.0)).seconds(1.0).ease(Ease::LINEAR);
    let grow = Tween::scale(3.0).seconds(0.5).ease(Ease::LINEAR);
    let down = Tween::move_by(vec2(0.0, 30.0)).seconds(0.5).ease(Ease::LINEAR);
    let seen = play(120, right.with(grow).then(down));
    assert!(near(seen[29].position, vec2(40.0, 0.0)), "{:?}", seen[29]);
    assert!(near(seen[14].scale, Vec2::splat(2.0)), "{:?}", seen[14]);
    assert_eq!(seen[29].scale, Vec2::splat(3.0));
    assert_eq!(seen[59].position, vec2(70.0, 0.0));
    assert!(near(seen[74].position, vec2(70.0, 15.0)), "{:?}", seen[74]);
    assert_eq!(seen[119].position, vec2(70.0, 30.0));
}

#[test]
fn it_loops_goes_there_and_back_and_can_play_a_few_times() {
    let right = Tween::move_by(vec2(30.0, 0.0)).seconds(0.5).ease(Ease::LINEAR);
    let x = |tween: Tween, tick: usize| play(240, tween)[tick - 1].position.x;
    assert!(
        (x(right.clone().repeat(), 45) - 25.0).abs() < 1e-3,
        "half of the second round"
    );
    let swing = right.clone().there_and_back();
    assert!((x(swing.clone().repeat(), 45) - 25.0).abs() < 1e-3, "half way back");
    assert!((x(swing.clone().repeat(), 210) - 40.0).abs() < 1e-3, "there again");
    assert_eq!(x(swing, 240), 10.0, "once, and home");
    assert_eq!(x(right.times(3), 240), 40.0);
}

/// Two tweens of the same thing: the second one takes over.
#[test]
fn a_second_tween_goes_on_from_where_the_first_one_was() {
    let mut e = None;
    let mut world = Game::new("tween", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 29 {
                let e = ctx
                    .world
                    .query::<Entity>()
                    .filter::<With<Transform>>()
                    .iter()
                    .next()
                    .unwrap();
                let at = ctx.world.get::<Transform>(e).unwrap().position;
                assert!(near(at, vec2(50.0, 0.0)), "{at}");
                let back = Tween::move_to(Vec2::ZERO).seconds(0.5).ease(Ease::LINEAR);
                ctx.world.tween(e, back.named("back"));
            }
            let ended: Vec<String> = ctx.events.read::<TweenDone>().iter().map(|d| d.name.clone()).collect();
            ctx.world.resource_mut::<Vec<String>>().extend(ended);
        })
        .run_headless_with(45, |ctx| {
            ctx.world.insert_resource(Vec::<String>::new());
            let there = Tween::move_to(vec2(100.0, 0.0)).seconds(1.0).ease(Ease::LINEAR);
            let it = ctx.world.spawn((Transform::default(),));
            ctx.world.tween(it, there.named("there"));
            // Something else moves on beside it.
            ctx.world.tween(it, Tween::scale(2.0).seconds(0.2).named("grow"));
            e = Some(it);
        });
    let t = *world.get::<Transform>(e.unwrap()).unwrap();
    assert!(near(t.position, vec2(25.0, 0.0)), "{t:?}");
    assert_eq!(t.scale, Vec2::splat(2.0));
    assert_eq!(
        *world.resource_mut::<Vec<String>>(),
        ["grow"],
        "one that lost its value doesn't end"
    );
}

#[derive(Component, Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
struct Lamp {
    power: f32,
    beam: Vec2,
    color: Color,
    level: i32,
}

#[test]
fn any_field_of_a_component_can_be_tweened_by_name_or_by_closure() {
    let lamp = Lamp {
        power: 0.0,
        beam: Vec2::ZERO,
        color: Color::BLACK,
        level: 0,
    };
    let mut world = Game::new("tween", 1, 1).run_headless_with(30, move |ctx| {
        let e = ctx.world.spawn((lamp,));
        let half = |t: Tween| t.seconds(1.0).ease(Ease::LINEAR);
        ctx.world.tween(e, half(Tween::field("Lamp.power", 8.0)));
        ctx.world.tween(e, half(Tween::field("Lamp.beam", vec2(2.0, 4.0))));
        ctx.world
            .tween(e, half(Tween::field("Lamp.color", Color::rgba(1.0, 0.5, 0.0, 0.0))));
        ctx.world
            .tween(e, half(Tween::value(0.0, 10.0, |l: &mut Lamp, v| l.level = v as i32)));
        ctx.world.tween(e, Tween::field("Lamp.nothing", 1.0)); // says so, and does nothing
    });
    let now = *world.query::<&Lamp>().iter().next().unwrap();
    assert!(
        (now.power - 4.0).abs() < 1e-3 && near(now.beam, vec2(1.0, 2.0)),
        "{now:?}"
    );
    assert!((now.color.r - 0.5).abs() < 1e-3 && (now.color.g - 0.25).abs() < 1e-3 && (now.color.a - 0.5).abs() < 1e-3);
    assert!((4..=5).contains(&now.level), "{now:?}");
}

#[test]
fn a_saved_game_goes_on_half_way() {
    let there = Tween::wait(0.2)
        .then(Tween::move_by(vec2(80.0, 0.0)).seconds(1.0).ease(Ease::BOUNCE_OUT))
        .then(Tween::rotate_by(3.0).seconds(0.5))
        .then_despawn();
    let start = move |ctx: &mut Ctx| {
        let e = ctx.world.spawn((Transform::at(vec2(5.0, 0.0)),));
        ctx.world.tween(e, there.clone());
    };
    for saved_at in [6, 40, 90] {
        let whole = Game::new("tween", 1, 1).run_headless_with(100, start.clone());
        let save = Game::new("tween", 1, 1)
            .run_headless_with(saved_at, start.clone())
            .save()
            .unwrap();
        let mut loaded = Game::new("tween", 1, 1).run_headless_with(100 - saved_at, move |ctx| {
            ctx.world.load(&save).unwrap();
        });
        let at = |w: &mut World| *w.query::<&Transform>().iter().next().unwrap();
        assert_eq!(at(&mut loaded), at(&mut { whole }), "saved at {saved_at}");
    }
    let mut over = Game::new("tween", 1, 1).run_headless_with(103, start);
    assert_eq!(over.query::<&Transform>().count(), 0, "and it despawns at the end");
}

#[test]
fn children_move_in_their_parents_space_and_callbacks_run_at_the_end() {
    use ponko::attach::Attached;
    let mut child = None;
    let world = Game::new("tween", 1, 1).run_headless_with(60, |ctx| {
        let boat = ctx.world.spawn((Transform::at(vec2(100.0, 0.0)),));
        let sail = Attached::to(boat).offset(vec2(0.0, 10.0));
        let e = ctx.world.spawn((Transform::default(), sail));
        let hoist = Tween::move_to(vec2(0.0, -40.0)).seconds(0.5);
        ctx.world.tween(
            e,
            hoist.on_end(|ctx, e| ctx.world.tween(e, Tween::rotate_to(1.0).seconds(0.2))),
        );
        child = Some(e);
    });
    let a = world.get::<Attached>(child.unwrap()).unwrap();
    assert_eq!((a.offset, a.rotation), (vec2(0.0, -40.0), 1.0));
    assert!(!world.has::<Tweens>(child.unwrap()), "nothing is left behind");
}

#[test]
fn a_tween_starts_at_its_own_value_at_once() {
    let mut world = World::new();
    let e = world.spawn((Transform::default(),));
    world.tween(e, Tween::wait(1.0).then(Tween::scale(1.0).from(0.0)));
    assert_eq!(
        world.get::<Transform>(e).unwrap().scale,
        Vec2::ZERO,
        "no flash at its full size"
    );
    assert!(world.is_tweening(e));
    world.stop_tweens(e);
    assert!(!world.is_tweening(e));
}

#[test]
fn held_timers_hold_tweens() {
    let mut world = Game::new("tween", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 29 {
                ctx.hold_timers(true);
            }
        })
        .run_headless_with(90, |ctx| {
            let e = ctx.world.spawn((Transform::default(),));
            ctx.world
                .tween(e, Tween::move_to(vec2(60.0, 0.0)).seconds(1.0).ease(Ease::LINEAR));
        });
    let at = world.query::<&Transform>().iter().next().unwrap().position.x;
    assert!((at - 30.0).abs() < 60.0 * TICK + 1e-3, "{at}");
}

#[cfg(feature = "3d")]
#[test]
fn doors_turn_and_materials_change_in_3d() {
    use ponko::render::{MaterialDesc, ModelMaterial};
    let mut world = Game::new("tween", 1, 1)
        .add(Phase::SimLast, |ctx: &mut Ctx| {
            let worn = ctx.world.query::<&ModelMaterial>().iter().next().unwrap().0;
            let rough = ctx.gfx.material_desc(worn).unwrap().roughness;
            *ctx.world.resource_mut::<f32>() = rough;
        })
        .run_headless_with(30, |ctx| {
            ctx.world.insert_resource(0.0_f32);
            let paint = ctx.gfx.create_material(MaterialDesc::default().with_roughness(1.0));
            let door = ctx.world.spawn((d3::Transform::default(), ModelMaterial(paint)));
            let lamp = ctx.world.spawn((d3::PointLight::default(),));
            ctx.world
                .tween(lamp, Tween::field("PointLight.intensity", 7.0).seconds(0.2));
            ctx.world.tween(
                door,
                Tween::rotate_by(std::f32::consts::PI * 3.0)
                    .seconds(1.0)
                    .ease(Ease::LINEAR),
            );
            ctx.world
                .tween(door, Tween::material("roughness", 0.0).seconds(1.0).ease(Ease::LINEAR));
        });
    let rough = *world.resource::<f32>();
    assert_eq!(world.query::<&d3::PointLight>().iter().next().unwrap().intensity, 7.0);
    let turned = world.query::<&d3::Transform>().iter().next().unwrap().rotation;
    let wanted = Quat::from_rotation_y(std::f32::consts::PI * 1.5);
    assert!(turned.dot(wanted).abs() > 0.9999, "{turned}");
    assert!((rough - 0.5).abs() < 1e-3, "{rough}");
}

/// What `ponko::tween` in `ponko.hpp` writes for the tween below.
#[cfg(feature = "3d")]
const FROM_CPP: &str = r#"{"steps":[{"change":"scale","to":1.39999998,"at":0,"seconds":0.0799999982,"ease":"back_out"},{"change":"alpha","to":0,"at":0.0799999982,"seconds":0.150000006,"ease":"out","from":1},{"change":"position","by":[0,-8],"at":0.0799999982,"seconds":0.25,"ease":[0.200000003,0,0,1]},{"change":{"field":"PointLight.intensity"},"to":5,"at":0.329999983,"seconds":0.25,"ease":"out"},{"change":{"material":"roughness"},"to":0.5,"at":0.579999983,"seconds":0.25,"ease":"out"},{"change":"wait","at":0.829999983,"seconds":0.100000001,"ease":"out"}],"times":2,"there_and_back":true,"then_despawn":true,"name":"coin"}"#;

#[cfg(feature = "3d")]
#[test]
fn a_file_and_the_cpp_header_say_the_same_tween() {
    let read: Tween = serde_json::from_str(FROM_CPP).unwrap();
    let made = Tween::scale(1.4)
        .seconds(0.08)
        .ease(Ease::BACK_OUT)
        .then(Tween::alpha(0.0).from(1.0).seconds(0.15))
        .with(Tween::move_by(vec2(0.0, -8.0)).ease(Ease::bezier(0.2, 0.0, 0.0, 1.0)))
        .then(Tween::field("PointLight.intensity", 5.0))
        .then(Tween::material("roughness", 0.5))
        .then(Tween::wait(0.1))
        .there_and_back()
        .times(2)
        .then_despawn()
        .named("coin");
    let json = |t: &Tween| serde_json::to_value(t).unwrap();
    assert_eq!(json(&read), json(&made));
    assert!(serde_json::from_str::<Tween>(r#"{"steps": [{"change": "scale", "to": 2, "ease": "bouncy"}]}"#).is_err());
}
