//! Particle effects that play once (`Ctx::play_effect`) and emitters that
//! go when they are over (`then_despawn`). One test: it counts allocations,
//! which are the whole process's.
#![cfg(feature = "3d")]

use ponko::perf::CountingAllocator;
use ponko::prelude::*;
use ponko::{d2, d3};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn dust2d() -> d2::ParticleSettings {
    d2::ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(12)
        .with_lifetime(0.2, 0.5)
}

fn dust3d() -> d3::ParticleSettings {
    d3::ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(12)
        .with_lifetime(0.2, 0.5)
}

/// Emitters in the world.
fn effects(world: &mut World) -> usize {
    world.query::<&d2::ParticleEmitter>().count() + world.query::<&d3::ParticleEmitter>().count()
}

#[test]
fn effects_play_once_and_leave_nothing_behind() {
    a_thousand_effects_allocate_only_at_the_beginning();
    an_effect_follows_its_entity_and_outlives_it();
    a_looping_effect_plays_one_duration_and_a_stopped_emitter_goes();
}

fn a_thousand_effects_allocate_only_at_the_beginning() {
    // The counter sees every thread of the process, so on a busy computer a
    // thread that starts late lands in a run. What effects allocate is in
    // every run: the quietest of three counts.
    let more = (0..3)
        .map(|_| allocations_of_a_thousand_effects())
        .fold(f64::INFINITY, f64::min);
    assert!(more <= 0.1, "{more} more allocations in a frame than without effects");
}

/// What a frame with new effects allocates more than one without.
fn allocations_of_a_thousand_effects() -> f64 {
    let (dust, sparks) = (dust2d(), dust3d());
    let (mut world, report) = Game::new("t", 1, 1)
        .headless_frames(true)
        .sim_system(move |ctx: &mut Ctx| {
            // 100 a second for ten seconds, then none.
            let tick = ctx.time.sim_tick();
            if tick < 600 {
                ctx.play_effect(&dust, vec2(tick as f32, 0.0));
                if !tick.is_multiple_of(3) {
                    ctx.play_effect(&sparks, Vec3::ZERO).facing(Vec3::X);
                }
            }
        })
        .profile_headless_with(120, 540, |_| {});
    assert_eq!(effects(&mut world), 0);
    let allocs = report.allocs.expect("the counting allocator is installed");
    let (_, idle) = Game::new("t", 1, 1)
        .headless_frames(true)
        .profile_headless_with(120, 540, |_| {});
    let idle = idle.allocs.expect("the counting allocator is installed");
    f64::from(allocs.per_frame) - f64::from(idle.per_frame)
}

fn an_effect_follows_its_entity_and_outlives_it() {
    #[derive(Component)]
    struct Torch;
    let mut world = Game::new("t", 1, 1)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            let torch = ctx.world.query::<(Entity, &Torch)>().iter().next().map(|(e, _)| e);
            if let Some(t) = torch.and_then(|e| ctx.world.get_mut::<d3::Transform>(e)) {
                t.position.x += 1.0;
            }
            if ctx.time.sim_tick() == 10 {
                ctx.world.despawn(torch.unwrap());
            }
        })
        .run_headless_with(20, |ctx| {
            let torch = ctx.world.spawn((d3::Transform::default(), Torch));
            let smoke = dust3d().with_lifetime(1.0, 1.0);
            ctx.play_effect(&smoke, Vec3::Y).attached_to(torch);
        });
    let at = world
        .query::<(&d3::Transform, &d3::ParticleEmitter)>()
        .iter()
        .next()
        .map(|(t, e)| (t.position, e.live_count()));
    assert_eq!(at, Some((vec3(10.0, 1.0, 0.0), 12)), "where the torch last was");
}

fn a_looping_effect_plays_one_duration_and_a_stopped_emitter_goes() {
    let flames = d2::ParticleSettings::default()
        .with_rate(50.0)
        .with_duration(0.5)
        .with_lifetime(0.1, 0.2);
    let left = |ticks| {
        let flames = flames.clone();
        let mut world = Game::new("t", 1, 1)
            .sim_system(|ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 60 {
                    ctx.world
                        .query::<&mut d2::ParticleEmitter>()
                        .for_each(|emitter| emitter.stop());
                }
            })
            .run_headless_with(ticks, move |ctx| {
                ctx.play_effect(&flames, Vec2::ZERO);
                let looping = d2::ParticleEmitter::new(flames).then_despawn();
                ctx.world.spawn((d2::Transform::default(), looping));
            });
        effects(&mut world)
    };
    // The effect: 0.5 s, 0.2 s for the last particle and a little more.
    assert_eq!((left(30), left(55), left(90)), (2, 1, 0));
}
