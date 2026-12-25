//! What `ctx.rewind` costs: the copy of the game before each tick, going
//! back once, and the memory of one tick, for a small and a large world of
//! things with a sprite, and for heaps of 3D boxes. The numbers of the
//! guide's chapter Rewind.
use std::sync::{Arc, Mutex};

use ponko::d2::Transform;
use ponko::d3;
use ponko::prelude::*;

use crate::Bench;

/// What moves in the game, and how much of it there is.
#[derive(Clone, Copy)]
enum Of {
    Things(usize),
    Boxes(usize),
}

#[derive(Component, Clone)]
struct Health(#[allow(dead_code)] i32);
#[derive(Component, Clone)]
struct Speed(Vec2);

fn setup(ctx: &mut Ctx, of: Of) {
    let texture = ctx.gfx.create_texture(1, 1, &[255; 4]);
    let mut rng = Rng::new(3);
    match of {
        Of::Things(n) => {
            for _ in 0..n {
                let at = vec2(rng.range(0.0, 2000.0), rng.range(0.0, 2000.0));
                let speed = Speed(vec2(rng.range(-50.0, 50.0), rng.range(-50.0, 50.0)));
                ctx.world
                    .spawn((Transform::at(at), Sprite::new(texture), Health(5), speed));
            }
        }
        Of::Boxes(n) => {
            let ground = d3::Collider::cuboid(vec3(200.0, 1.0, 200.0));
            let at = d3::Transform::at(vec3(0.0, -0.5, 0.0));
            ctx.world.spawn((at, d3::RigidBody::fixed(), ground));
            let side = (n as f32 / 4.0).sqrt().ceil() as usize;
            for i in 0..n {
                let (x, y, z) = (i % side, i / (side * side), i / side % side);
                let at = vec3(x as f32 * 1.1, 0.5 + y as f32 * 1.05, z as f32 * 1.1);
                let cube = d3::Collider::cuboid(Vec3::ONE);
                ctx.world.spawn((d3::Transform::at(at), d3::RigidBody::dynamic(), cube));
            }
        }
    }
}

pub fn run(b: &mut Bench) {
    let kinds = [
        ("things-60", Of::Things(60)),
        ("things-10000", Of::Things(10_000)),
        ("boxes-60", Of::Boxes(60)),
        ("boxes-2000", Of::Boxes(2000)),
    ];
    for (name, of) in kinds {
        let name = format!("rewind/{name}");
        if b.skips(&name) {
            continue;
        }
        let bytes = Arc::new(Mutex::new(0));
        let into = bytes.clone();
        let (_, report) = Game::new("rewind", 1, 1)
            .physics3d(vec3(0.0, -9.8, 0.0))
            .sim_system(|ctx: &mut Ctx| {
                ctx.world
                    .query::<(&mut Transform, &Speed)>()
                    .for_each(|(t, speed)| t.position += speed.0 / 60.0);
            })
            .sim_system(move |ctx: &mut Ctx| {
                if let Some(ticks) = ctx.rewind.ticks() {
                    let kept = ticks.end() - ticks.start() + 1;
                    *into.lock().expect("one thread") = ctx.rewind.bytes() / kept as usize;
                }
                if ctx.time.sim_tick() % 40 == 39 {
                    ctx.rewind.back(20);
                }
            })
            .profile_headless_with(300, 600, move |ctx| {
                ctx.rewind.keep_seconds(1.0);
                ctx.rewind.memory_limit(1 << 30);
                setup(ctx, of);
            });
        let ms = |scope: &str| report.scope(scope).map_or(f32::NAN, |s| s.avg_ms / s.calls_per_frame);
        println!(
            "{name}: keep {:.3} ms a tick, {:.0} KB a tick; back {:.3} ms",
            ms("rewind/keep"),
            *bytes.lock().expect("one thread") as f32 / 1000.0,
            ms("rewind/load"),
        );
    }
}
