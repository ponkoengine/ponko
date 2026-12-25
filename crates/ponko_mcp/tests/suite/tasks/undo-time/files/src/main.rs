//! A runner collects coins on the way to the right.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// `assets/run.json`.
#[derive(Serialize, Deserialize)]
struct Settings {
    /// Pixels per second.
    speed: f32,
    /// Where the coins lie, from left to right.
    coins: Vec<f32>,
}

#[derive(Component, Serialize, Deserialize)]
struct Runner;

#[derive(Component, Serialize, Deserialize)]
struct Coin;

/// Coins collected.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Score {
    coins: u32,
}

fn main() {
    Game::new("undo", 800, 600)
        .control_endpoint(true)
        .input_injection(true)
        .sim_system(run)
        .run_headless_with(u64::MAX, |ctx| {
            ctx.assets.load_resource::<Settings>(&mut ctx.world, "run.json");
            ctx.world.reflect_resource::<Settings>();
            ctx.world.insert_resource(Score::default());
            ctx.world.reflect_resource::<Score>();
            for x in ctx.world.resource::<Settings>().coins.clone() {
                ctx.world.spawn((Coin, d2::Transform::at(vec2(x, 300.0))));
            }
            ctx.world.spawn((Runner, d2::Transform::at(vec2(100.0, 300.0))));
        });
}

/// Sim system: the runner runs to the right and takes the coins it reaches.
fn run(ctx: &mut Ctx) {
    let step = ctx.world.resource::<Settings>().speed * ctx.time.dt();
    let mut at = Vec2::ZERO;
    ctx.world
        .query::<&mut d2::Transform>()
        .filter::<With<Runner>>()
        .for_each(|t| {
            t.position.x += step;
            at = t.position;
        });
    let mut reached = Vec::new();
    ctx.world
        .query::<(Entity, &d2::Transform)>()
        .filter::<With<Coin>>()
        .for_each(|(coin, t)| {
            if t.position.distance(at) < 10.0 {
                reached.push(coin);
            }
        });
    for coin in reached {
        ctx.world.despawn(coin);
        ctx.world.resource_mut::<Score>().coins += 1;
    }
}
