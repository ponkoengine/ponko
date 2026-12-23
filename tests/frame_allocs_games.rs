//! Heap allocations per frame of the three reference games on their
//! scripted walk-throughs (the packaged smoke tests' players), and of an
//! animated skinned 3D scene built from Shard Grove's characters. Whole
//! headless frames under the counting allocator; see `tests/frame_allocs.rs`
//! for the smaller scenes and why this file has a single test.
#![cfg(all(feature = "physics", feature = "navmesh", feature = "physics3d"))]
// Coin Dash and Ember Hop each include the examples' shared layout helper
// (`examples/common/fit2d.rs`) as a module of their own.
#![allow(clippy::duplicate_mod)]

#[path = "../examples/coin_dash/game.rs"]
mod coin_dash;
#[path = "../examples/ember_hop/game.rs"]
mod ember_hop;
#[path = "../examples/shard_grove/game.rs"]
mod shard_grove;

use ponko::anim::Animator;
use ponko::perf::{CountingAllocator, PerfReport};
use ponko::prelude::*;
use std::fmt::Write as _;
use std::path::PathBuf;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// A fresh data folder for one walk-through.
fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-frame-allocs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Allocations per frame over a whole walk-through: screens, rounds,
/// saving and loading included, so it is an average over play, not a
/// steady state; `worst` is the busiest frame (a level loading).
fn walk_through(game: Game, ticks: u64, setup: impl FnOnce(&mut Ctx) + 'static) -> PerfReport {
    let (_world, report) = game.headless_frames(true).profile_headless_with(60, ticks, setup);
    report
}

fn coin_dash() -> PerfReport {
    use coin_dash::smoke::*;
    let dir = data_dir("coin-dash");
    let game = smoke_game(Game::new("coin dash", 800, 600).data_dir(&dir));
    let report = walk_through(game, MAX_TICKS, |ctx| setup_smoke(ctx, None, "headless"));
    let _ = std::fs::remove_dir_all(&dir);
    report
}

fn ember_hop() -> PerfReport {
    use ember_hop::smoke::*;
    let dir = data_dir("ember-hop");
    let game = smoke_game(Game::new("ember hop", 960, 540).data_dir(&dir));
    let report = walk_through(game, MAX_TICKS, |ctx| setup_smoke(ctx, None, "test"));
    let _ = std::fs::remove_dir_all(&dir);
    report
}

fn shard_grove() -> PerfReport {
    use shard_grove::smoke::*;
    let dir = data_dir("shard-grove");
    let game = smoke_game(Game::new("shard grove", 1280, 720).data_dir(&dir));
    let report = walk_through(game, MAX_TICKS, |ctx| setup_smoke(ctx, None, "test"));
    let _ = std::fs::remove_dir_all(&dir);
    report
}

/// Twelve wardens walking in place: skinned glTF meshes posed every frame
/// by their animation state machines.
fn skinned_3d() -> PerfReport {
    use shard_grove::{WARDEN, warden_anim, warden_graph};
    fn walk(ctx: &mut Ctx) {
        ctx.world
            .query::<&mut Animator>()
            .for_each(|a| a.set_float(warden_anim::SPEED, 3.0));
    }
    let game = Game::new("skinned", 800, 600).system(walk).headless_frames(true);
    let (_world, report) = game.profile_headless_with(120, 240, |ctx| {
        let skeleton = ctx.gfx.load_skeleton(WARDEN);
        let graph = warden_graph(&skeleton, &mut |name| ctx.gfx.load_clip(WARDEN, name));
        let mesh = ctx.gfx.load_mesh(WARDEN);
        for i in 0..12 {
            let at = vec3((i % 4) as f32 * 2.0, 0.0, (i / 4) as f32 * 2.0);
            ctx.world.spawn((
                ponko::d3::Transform::at(at),
                Model::new(mesh),
                skeleton.clone(),
                Animator::new(graph.clone()),
            ));
        }
        ctx.scene3d.camera.position = vec3(3.0, 4.0, 12.0);
        ctx.scene3d.camera.look_at(vec3(3.0, 1.0, 2.0));
    });
    report
}

/// Each run's most allocations per frame, on average over the whole run,
/// and where the rest come from. The walk-throughs load levels, save and
/// change screens, so their averages include that; the runs are seeded and
/// headless, so the counts barely move between runs (the margin is for
/// the physics engines' worker threads).
const BOUNDS: [(&str, f32, &str); 4] = [
    (
        "animated skinned 3D scene",
        0.25,
        "none; another thread of the process now and then (the count is the whole process's)",
    ),
    (
        "Coin Dash walk-through",
        9.0,
        "the HUD's lines (`Strings::format` into new strings, in a new list each frame), the smoke player",
    ),
    (
        "Ember Hop walk-through",
        39.0,
        "loading levels (map files, sprites), saving at braziers (JSON), the HUD's lines, rapier's step",
    ),
    (
        "Shard Grove walk-through",
        57.0,
        "rapier's contact manifolds, navmesh-rs's queries (each builds its node pools: the crawlers and the smoke \
         player), the HUD's screens and notices (cloned and formatted each frame)",
    ),
];

#[test]
fn walk_throughs_stay_within_their_allocation_bounds() {
    type Run = fn() -> PerfReport;
    let runs: [Run; 4] = [skinned_3d, coin_dash, ember_hop, shard_grove];
    let mut table = String::new();
    let mut over = Vec::new();
    for ((name, bound, why), run) in BOUNDS.into_iter().zip(runs) {
        let report = run();
        let allocs = report.allocs.expect("the counting allocator is installed");
        let _ = writeln!(
            table,
            "| {name} | {} frames | {:.2} | {} |",
            report.frames, allocs.per_frame, allocs.max_per_frame
        );
        let mut systems: Vec<_> = report.systems.iter().filter(|s| s.allocs_per_frame > 0.0).collect();
        systems.sort_by(|a, b| b.allocs_per_frame.total_cmp(&a.allocs_per_frame));
        for s in systems {
            let _ = writeln!(table, "|   system {} | {:.3} |", s.name, s.allocs_per_frame);
        }
        if allocs.per_frame > bound {
            over.push(format!(
                "{name}: {:.2} per frame, at most {bound} ({why})",
                allocs.per_frame
            ));
        }
    }
    eprintln!("allocations per frame (frames | average | worst):\n{table}");
    assert!(
        over.is_empty(),
        "allocating more per frame than before:\n{}\n{table}",
        over.join("\n")
    );
}
