//! A player joins a lockstep game whose peers draw water and stream ground,
//! each around its own camera: what the engine makes by itself is no part of
//! the world a joiner gets, and is there for it all the same.
#![cfg(feature = "3d")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ponko::net::Lockstep;
use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
use ponko::water::{FlowMap, Water, WaterDesc, WaterPlugin, WaterReflection, WaveSpectrum, Waves};
use serde::{Deserialize, Serialize};

/// Rides the water, and turns with the current.
#[derive(Serialize, Deserialize, Clone, Copy, Component)]
struct Leaf {
    at: Vec2,
    height: f32,
    age: u32,
}

const END: u64 = 260;

fn waters() -> [WaterDesc; 2] {
    let river = WaterDesc::river(Vec2::ZERO, vec2(60.0, 60.0), 1.0, Vec2::ZERO)
        .with_reflection(WaterReflection::Planar)
        .with_flow_map(FlowMap::from_fn(8, 8, 2.0, |uv| uv - 0.4));
    let sea = WaterDesc::sea(-3.0, vec2(4.0, 1.0), 1.0);
    let waves = Waves::spectrum(WaveSpectrum::new(vec2(5.0, 0.0), 1.0).with_tile(64.0, 64));
    [river, sea.with_waves(waves)]
}

fn drift(ctx: &mut Ctx) {
    let t = ctx.time.sim_time() as f32;
    let water: Vec<Water> = ctx.world.query::<&Water>().iter().cloned().collect();
    assert_eq!(water.len(), 2, "the water is there from the first tick on");
    let mut gone = Vec::new();
    ctx.world.query::<(Entity, &mut Leaf)>().for_each(|(e, leaf)| {
        let river = water[0].sample(leaf.at, t);
        leaf.at += vec2(river.velocity.x, river.velocity.z) / 60.0;
        leaf.height = river.height + water[1].height_at(leaf.at, t);
        leaf.age += 1;
        if leaf.age > 40 {
            gone.push(e);
        }
    });
    for e in gone {
        ctx.world.despawn(e);
    }
    for p in 0..ctx.net.lockstep.players() {
        if let Some(b) = ctx.net.lockstep.input::<u8>(p)
            && b % 3 == 0
        {
            let at = vec2(f32::from(b) * 0.2 - 25.0, p as f32);
            ctx.world.spawn((Leaf {
                at,
                height: 0.0,
                age: 0,
            },));
        }
    }
}

/// What a peer has at the end: the world's hash, and how many surfaces of
/// water and entities of its own it draws.
type End = (u64, usize, usize);

fn peer(me: usize, net: Lockstep, progress: Arc<AtomicU64>) -> End {
    let end = Arc::new(Mutex::new((0, 0, 0)));
    let (at_end, out) = (end.clone(), end.clone());
    let mut ground: Option<LargeTerrain> = None;
    Game::new("join", 320, 180)
        .headless_frames(true)
        .lockstep(net)
        .plugin(WaterPlugin)
        .sim_system(|ctx: &mut Ctx| {
            let byte = (ctx.time.sim_tick() as usize * 7 + ctx.net.lockstep.player() * 13) as u8;
            ctx.net.lockstep.set_input(&byte);
        })
        .sim_system(drift)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let terrain = ground.get_or_insert_with(|| {
                let desc = LargeTerrainDesc::new(vec2(-4_000.0, -4_000.0), 8_000.0, 4 + me as u32);
                let flat = |_: &TerrainRegion, out: &mut [f32]| out.fill(-9.0);
                LargeTerrain::new(desc, ctx.gfx.default_material(), flat)
            });
            let camera = vec3(me as f32 * 900.0, 20.0, tick as f32 * 10.0);
            ctx.scene3d.camera.position = camera;
            terrain.update_from(ctx, camera);
            if tick + 1 == END {
                at_end.lock().unwrap().0 = ponko::reflect::world_hash(&ctx.world);
            }
            if me == 0 {
                progress.store(tick, Ordering::Relaxed);
            }
            if tick < 160 || me < 2 {
                thread::sleep(Duration::from_millis(2));
            }
        })
        .add(Phase::Draw, move |ctx: &mut Ctx| {
            if out.lock().unwrap().0 == 0 {
                return;
            }
            let mut surfaces = Vec::new();
            ctx.world
                .query::<&Water>()
                .for_each(|w| surfaces.push(w.mesh().expect("it is drawn")));
            let mut own = 0;
            let mut shown = 0;
            ctx.world.query::<(Entity, &Model)>().for_each(|(e, m)| {
                own += usize::from(e.is_derived());
                shown += usize::from(surfaces.contains(&m.mesh));
            });
            let mut end = out.lock().unwrap();
            (end.1, end.2) = (shown, own);
            ctx.quit();
        })
        .run_headless_with(u64::MAX, |ctx| {
            ctx.world.reflect::<Leaf>();
            for desc in waters() {
                Water::spawn(ctx, desc);
            }
        });
    let end = *end.lock().unwrap();
    end
}

#[test]
fn a_player_joins_where_there_is_water_and_ground_that_streams() {
    let mut nets = Lockstep::loopback(3);
    let joiner = nets.pop().unwrap();
    let guest = nets.pop().unwrap();
    let host = nets.pop().unwrap().start_with(2);
    let progress = Arc::new(AtomicU64::new(0));
    let start = |me, net| {
        let progress = progress.clone();
        thread::spawn(move || peer(me, net, progress))
    };
    let mut peers = vec![start(0, host), start(1, guest)];
    for _ in 0..60_000 {
        if progress.load(Ordering::Relaxed) >= 80 {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    peers.push(start(2, joiner));
    let ends: Vec<End> = peers.into_iter().map(|p| p.join().unwrap()).collect();
    let [host, guest, joiner] = ends[..] else {
        unreachable!()
    };
    assert_ne!(host.0, 0, "the game got to its end");
    assert_eq!((guest.0, joiner.0), (host.0, host.0), "one world for all");
    for (_, surfaces, own) in ends {
        assert_eq!(surfaces, 2, "each draws the river and the sea");
        assert!(own > 2, "and ground of its own");
    }
}
