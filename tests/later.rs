//! `ctx.later`: work for the whole game, asked for in a loop over entities
//! or events and done right after the system.

use ponko::d2::{ParticleEmitter, ParticleSettings, Transform};
use ponko::prelude::*;

#[derive(Component)]
struct Foe {
    health: f32,
}

struct Hit(f32);

/// What happened, in order.
#[derive(Default, Debug, PartialEq)]
struct Log(Vec<&'static str>);

fn log(ctx: &mut Ctx, what: &'static str) {
    ctx.world.resource_mut::<Log>().0.push(what);
}

fn burst() -> ParticleSettings {
    ParticleSettings::default().with_rate(0.0).with_burst(3)
}

/// Where the effects play, in the order they were begun.
fn effects(world: &mut World) -> Vec<f32> {
    let mut all: Vec<(Entity, f32)> = world
        .query::<(Entity, &Transform, &ParticleEmitter)>()
        .iter()
        .map(|(e, t, _)| (e, t.position.x))
        .collect();
    all.sort_unstable_by_key(|(e, _)| *e);
    all.into_iter().map(|(_, x)| x).collect()
}

#[test]
fn a_loop_over_entities_plays_effects_and_shakes_the_camera_before_the_next_system() {
    let burn = |ctx: &mut Ctx| {
        let smoke = burst();
        for (t, foe) in ctx.world.query::<(&Transform, &mut Foe)>().iter() {
            foe.health -= 1.0;
            ctx.later.shake_camera(0.3);
            ctx.later.play_effect(&smoke, t.position);
            ctx.later.play_effect(&smoke, t.position + Vec2::X);
        }
        assert!(effects(&mut ctx.world).is_empty(), "not while the system runs");
    };
    Game::new("t", 1, 1)
        .sim_system(burn)
        .sim_system(|ctx: &mut Ctx| {
            assert_eq!(effects(&mut ctx.world), [5.0, 6.0]);
            assert!(ctx.world.get_resource::<ponko::camera::CameraShake>().is_some());
            log(ctx, "seen");
        })
        .run_headless_with(1, |ctx| {
            ctx.world.insert_resource(Log::default());
            ctx.world.spawn((Transform::at(vec2(5.0, 0.0)), Foe { health: 2.0 }));
        });
}

#[test]
fn work_comes_after_the_commands_in_the_order_asked_for_and_may_ask_for_more() {
    let world = Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            // No copy of the events, which needn't be `Clone`.
            for hit in ctx.events.read::<Hit>() {
                let damage = hit.0;
                ctx.later.run(move |ctx| {
                    log(ctx, if damage > 1.0 { "hard" } else { "soft" });
                    ctx.later.run(|ctx| log(ctx, "nested"));
                });
            }
            ctx.later.run(|ctx| {
                assert_eq!(ctx.world.query::<&Foe>().count(), 1, "the command is done");
                // Commands of the work itself are for the work after it.
                ctx.commands.spawn((Foe { health: 1.0 },));
            });
            ctx.later.run(|ctx| assert_eq!(ctx.world.query::<&Foe>().count(), 2));
            ctx.commands.spawn((Foe { health: 1.0 },));
        })
        .sim_system(|ctx: &mut Ctx| log(ctx, "next system"))
        .run_headless_with(1, |ctx| {
            ctx.world.insert_resource(Log::default());
            ctx.events.send(Hit(1.0));
            ctx.events.send(Hit(3.0));
        });
    assert_eq!(
        world.resource::<Log>().0,
        ["soft", "hard", "nested", "nested", "next system"]
    );
}

#[test]
fn events_are_read_as_by_the_system_that_asked() {
    let world = Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            let first = ctx.events.read::<Hit>().len();
            ctx.later.run(move |ctx| {
                let again = ctx.events.read::<Hit>().len();
                *ctx.world.resource_mut::<(usize, usize)>() = (first, again);
            });
        })
        .run_headless_with(1, |ctx| {
            ctx.world.insert_resource((0usize, 0usize));
            ctx.events.send(Hit(1.0));
        });
    assert_eq!(*world.resource::<(usize, usize)>(), (1, 0));
}

#[test]
fn work_that_asks_for_itself_does_not_hang_the_game() {
    fn again(ctx: &mut Ctx) {
        *ctx.world.resource_mut::<u32>() += 1;
        ctx.later.run(again);
    }
    let world = Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 0 {
                ctx.later.run(again);
            }
        })
        .run_headless_with(3, |ctx| ctx.world.insert_resource(0u32));
    assert!(*world.resource::<u32>() >= 10_000);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "ctx.later")]
fn a_system_that_declares_its_access_may_not_ask_for_the_whole_game() {
    let shakes = |ctx: &mut Ctx| ctx.later.shake_camera(0.1);
    Game::new("t", 1, 1)
        .sim_system(shakes.access(ponko::access::SystemAccess::new()))
        .run_headless(1);
}
