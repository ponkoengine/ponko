//! A rolled back world walks its navmesh crowd on exactly as one that never
//! went back: past carving and blocking obstacles, over links, with searches
//! under way. And a snapshot costs the same however large the navmesh is.
#![cfg(feature = "navmesh")]

use ponko::d3::{NavAgent, NavLink, NavMesh, NavObstacle, Transform};
use ponko::nav::{NavArea, NavBakeSettings, NavRules, NavSource, NavZone};
use ponko::prelude::*;
use ponko::render::MeshData;
use ponko::systems::step_navmesh3d;
use ponko_ecs::WorldSnapshot;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Bytes this thread has allocated and not freed.
    static HELD: Cell<isize> = const { Cell::new(0) };
}
struct Counting;
// SAFETY: every call goes unchanged to System.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = HELD.try_with(|n| n.set(n.get() + layout.size() as isize));
        // SAFETY: the caller supplies a valid layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = HELD.try_with(|n| n.set(n.get() - layout.size() as isize));
        // SAFETY: the allocation and its layout come from the caller.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

const TICKS: u32 = 240;

const MUD: NavArea = NavArea::new(1);

fn block(at: Vec3, size: Vec3) -> NavSource {
    let mut t = Transform::at(at);
    t.scale = size;
    NavSource::from_mesh(&MeshData::cube(1.0), t)
}

/// Ground of `half` metres each way with rows of walls, open in turn at one end
/// and the other: a long way from top to bottom, over many small tiles.
fn level(half: f32) -> NavMesh {
    let mut sources = vec![NavSource::from_mesh(&MeshData::plane(half * 2.0), Transform::default())];
    for i in -2..=2 {
        let side = if i % 2 == 0 { 3.0 } else { -3.0 };
        sources.push(block(vec3(side, 1.0, i as f32 * 5.0), vec3(24.0, 2.0, 0.5)));
    }
    sources.push(NavSource::zone(
        NavZone::cuboid(vec3(0.0, 0.0, 2.5), vec3(6.0, 2.0, 3.0), MUD).unwrap(),
    ));
    let settings = NavBakeSettings::default().with_carving(true).with_tile_size(16);
    NavMesh::bake(&sources, settings).unwrap()
}

#[derive(Component, Clone, Copy)]
struct Crate(u32);

/// What moves the crates (and the gate, crate 0) is the tick alone.
fn crate_at(id: u32, tick: u32) -> NavObstacle {
    let t = tick as f32 * DT + id as f32;
    let mut o = match id {
        // Shuts the whole width between two walls and the tiles it is on, and
        // opens it again.
        0 if (tick / 40).is_multiple_of(2) => NavObstacle::cuboid(vec3(0.0, 0.5, -2.5), vec3(4.0, 1.0, 6.0)),
        0 => NavObstacle::cuboid(vec3(0.0, 40.0, 0.0), Vec3::ONE),
        _ => {
            let row = (id % 6) as f32 * 5.0 - 12.5;
            NavObstacle::cuboid(vec3(wave(t * 0.7) * 9.0, 0.5, row), vec3(1.5, 1.0, 1.5))
        }
    };
    o.carve = id % 3 != 2;
    o
}

/// A triangle wave: no sine, so the test is the same everywhere.
fn wave(t: f32) -> f32 {
    ((t * 0.5).rem_euclid(2.0) - 1.0).abs() * 2.0 - 1.0
}

const DT: f32 = 1.0 / 60.0;

fn fill(ctx: &mut Ctx, half: f32) {
    ctx.world.insert_resource(level(half));
    for id in 0..8 {
        ctx.world.spawn((Crate(id), crate_at(id, 0)));
    }
    ctx.world
        .spawn((NavLink::jump(vec3(-5.0, 0.0, 1.0), vec3(-5.0, 0.0, -1.0)).both_ways(),));
    for i in 0..60 {
        let at = vec3((i % 12) as f32 * 1.4 - 7.7, 0.0, if i % 2 == 0 { 12.5 } else { -12.5 });
        let mut a = NavAgent {
            speed: 2.0 + (i % 5) as f32 * 0.5,
            avoidance: i % 7 != 0,
            destination: Some(vec3(-at.x, 0.0, -at.z)),
            ..Default::default()
        };
        if i % 3 == 0 {
            a.rules = NavRules::default().with_cost(MUD, 5.0);
        }
        ctx.world.spawn((Transform::at(at), a));
    }
}

fn tick(ctx: &mut Ctx, tick: u32) -> Vec<[u32; 3]> {
    ctx.world
        .query::<(&Crate, &mut NavObstacle)>()
        .for_each(|(c, o)| *o = crate_at(c.0, tick));
    if tick % 50 == 49 {
        ctx.world.query::<&mut NavAgent>().for_each(|a| {
            a.destination = a.destination.map(|to| vec3(to.z * 0.6, 0.0, -to.x));
        });
    }
    step_navmesh3d(ctx);
    let mut places = Vec::new();
    ctx.world
        .query::<(&Transform, &NavAgent)>()
        .for_each(|(t, _)| places.push(t.position.to_array().map(f32::to_bits)));
    places
}

/// Runs `play` in the first tick of a headless game.
fn game(play: impl FnOnce(&mut Ctx) + 'static) {
    let mut play = Some(play);
    Game::new("nav rollback", 1, 1)
        .fixed_hz(60)
        .sim_system(move |ctx: &mut Ctx| {
            if let Some(play) = play.take() {
                play(ctx);
            }
        })
        .run_headless(2);
}

#[test]
fn a_crowd_among_moving_obstacles_walks_on_after_a_rollback_as_if_there_was_none() {
    game(|ctx| {
        fill(ctx, 16.0);
        let mut start = WorldSnapshot::new();
        let once: Vec<_> = (0..TICKS).map(|t| tick(ctx, t)).collect();
        let moved = once[0].iter().zip(&once[TICKS as usize - 1]).filter(|(a, b)| a != b);
        assert_eq!(moved.count(), 60, "everybody is on the way");

        // The same from the start, in a world of its own that goes back
        // again and again, by as much as a game over the network does, and once
        // by a second.
        ctx.world.clear();
        fill(ctx, 16.0);
        let mut now = 0;
        while now < TICKS {
            ctx.world.save_snapshot(&mut start).unwrap();
            let back = if now == 88 { 60 } else { 1 + now % 8 };
            let until = (now + back).min(TICKS);
            for t in now..until {
                assert!(tick(ctx, t) == once[t as usize], "tick {t}, first time after {now}");
            }
            ctx.world.restore_snapshot(&start).unwrap();
            for t in now..until {
                assert!(tick(ctx, t) == once[t as usize], "tick {t}, again from {now}");
            }
            now = until;
        }
    });
}

#[test]
fn a_snapshot_is_as_small_on_a_large_navmesh() {
    game(|ctx| {
        let mut sizes = Vec::new();
        for half in [16.0, 64.0] {
            ctx.world.clear();
            fill(ctx, half);
            for t in 0..30 {
                tick(ctx, t);
            }
            let mut saved = WorldSnapshot::new();
            let before = HELD.get();
            ctx.world.save_snapshot(&mut saved).unwrap();
            sizes.push(HELD.get() - before);
        }
        let (small, large) = (sizes[0], sizes[1]);
        println!("a snapshot allocates {small} bytes on a small level, {large} on one 16 times as large");
        assert!(large < small + small / 10, "{small} bytes, then {large}");
    });
}
