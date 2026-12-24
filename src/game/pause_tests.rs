//! What follows the game's clock in a window's frames, and what doesn't.

use super::*;
use crate::d2;
use ponko_ecs::Entity;
use crate::sheet::{Animation, SpriteSheet};
use crate::texture::Texture;
use crate::time::RealTime;

/// Seconds an animation played and particles there are, for the entity in the
/// world and for the one in the pause menu.
fn seen(ctx: &Ctx, [world, menu]: [Entity; 2]) -> [(f32, usize); 2] {
    [world, menu].map(|e| {
        let animation = ctx.world.get::<Animation>(e).expect("spawned with one");
        let emitter = ctx.world.get::<d2::ParticleEmitter>(e).expect("spawned with one");
        (animation.time, emitter.particles.len())
    })
}

#[test]
fn the_games_clock_moves_the_world_and_not_the_pause_menu() {
    let mut game = Game::new("t", 1, 1);
    let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
    ctx.gfx.headless = true;
    let mut clock = Clock::new(60);
    let sheet = SpriteSheet::new(Texture::new(0, 64, 16), 16, 16);
    let smoke = d2::ParticleSettings::default()
        .with_rate(144.0)
        .with_lifetime(100.0, 100.0)
        .with_max_particles(10_000);
    let bundle = || {
        (
            d2::Transform::default(),
            sheet.sprite(0),
            Animation::new(sheet, 0..4, 0.01),
            d2::ParticleEmitter::new(smoke.clone()),
        )
    };
    let both = [ctx.world.spawn(bundle()), ctx.world.spawn(bundle())];
    ctx.world.insert(both[1], RealTime);
    let mut second = |ctx: &mut Ctx| {
        let before = seen(ctx, both);
        for _ in 0..144 {
            let timing = frame_timing(&mut clock, ctx, 1.0 / 144.0);
            ctx.begin_frame(timing);
            game.run_systems(ctx, timing.fixed_steps);
        }
        let after = seen(ctx, both);
        [0, 1].map(|i| (after[i].0 - before[i].0, after[i].1 - before[i].1))
    };
    let near = |(seconds, particles): (f32, usize), wanted: f32| {
        (seconds - wanted).abs() < 0.02 && (particles as f32 - wanted * 144.0).abs() < 3.0
    };

    let ran = second(&mut ctx);
    assert!(near(ran[0], 1.0) && near(ran[1], 1.0), "{ran:?}");
    ctx.time.set_speed(0.25);
    let slow = second(&mut ctx);
    assert!(near(slow[0], 0.25) && near(slow[1], 1.0), "{slow:?}");
    ctx.time.pause();
    let paused = second(&mut ctx);
    assert!(paused[0] == (0.0, 0) && near(paused[1], 1.0), "{paused:?}");
}
