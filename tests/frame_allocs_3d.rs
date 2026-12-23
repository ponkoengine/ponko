//! Heap allocations per steady-state frame of 3D scenes: retained UI on
//! panels in the world, instance batches, heightfield terrain with a lake
//! from the water kit, and the water kit's three bodies with crates
//! floating on them. Whole headless frames under the counting allocator,
//! as in `tests/frame_allocs.rs` (the 2D scenes, UI, particles and audio),
//! which explains why each file has a single test.
#![cfg(feature = "physics3d")]

#[path = "../examples/terrain/scene.rs"]
#[allow(dead_code)]
mod terrain;
#[path = "../examples/water/game.rs"]
#[allow(dead_code)]
mod water;

use ponko::d3::{Transform, UiPanel};
use ponko::perf::{CountingAllocator, PerfReport};
use ponko::prelude::*;
use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
use ponko::ui::{UiEvent, UiLayout};
use std::fmt::Write as _;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Frames run before counting: caches, pools and tables fill.
const WARMUP: u64 = 120;
/// Frames counted.
const FRAMES: u64 = 240;

fn measure(game: Game, setup: impl FnOnce(&mut Ctx) + 'static) -> PerfReport {
    game.headless_frames(true)
        .profile_headless_with(WARMUP, FRAMES, setup)
        .1
}

// ---- The scenes -------------------------------------------------------------

/// Four terminals in a row, each a panel with a title and a button, aimed
/// at with the middle of the screen: every frame each panel's UI gets its
/// input and is laid out.
fn ui_panels() -> PerfReport {
    fn aim(ctx: &mut Ctx) {
        let (eye, forward) = (ctx.scene3d.camera.position, ctx.scene3d.camera.forward());
        ctx.ui.set_pointer_ray(Some((eye, forward)));
        ctx.world.query::<&mut UiPanel>().for_each(|panel| {
            if let Some(buy) = panel.ui.events().filter_map(UiEvent::clicked).last() {
                panel.ui.set_text(buy, "Bought");
            }
        });
    }
    measure(Game::new("panels", 800, 600).system(aim), |ctx| {
        ctx.scene3d.camera.position = vec3(0.0, 1.6, 1.0);
        ctx.scene3d.camera.look_at(vec3(0.0, 1.5, -2.0));
        for i in 0..4 {
            let (mut panel, model) = ctx.gfx.create_ui_panel(600, 400, vec2(1.2, 0.8));
            let ui = &mut panel.ui;
            let root = ui.root().layout(UiLayout::fill().padding(20.0).gap(12.0)).id();
            ui.label(root, "Shop");
            ui.button(root, "Buy").layout(UiLayout::fixed(200.0, 60.0));
            ui.push_modeless(root);
            let at = vec3(i as f32 * 1.5 - 2.25, 1.5, -2.0);
            ctx.world.spawn((Transform::at(at), model, panel));
        }
    })
}

/// Four batches of a thousand cubes, the camera turning over them.
fn instance_batches() -> PerfReport {
    fn turn(ctx: &mut Ctx) {
        let t = ctx.time.elapsed() as f32;
        ctx.scene3d.camera.position = vec3(40.0 + 30.0 * t.cos(), 15.0, -20.0 + 30.0 * t.sin());
        ctx.scene3d.camera.look_at(vec3(40.0, 0.0, -20.0));
    }
    measure(Game::new("instances", 800, 600).system(turn), |ctx| {
        let material = ctx.gfx.create_material(MaterialDesc::default());
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        for b in 0..4 {
            let at: Vec<Mat4> = (0..1000)
                .map(|i| Mat4::from_translation(vec3((i % 40) as f32 * 2.0, b as f32 * 3.0, (i / 40) as f32 * -2.0)))
                .collect();
            ctx.gfx
                .create_instance_batch(cube, &at, InstanceBatchOptions::default());
        }
    })
}

/// The terrain example's 5 x 5 tiles and its lake, the camera flying.
fn terrain_and_lake() -> PerfReport {
    fn fly(ctx: &mut Ctx) {
        let mut state = *ctx.world.resource::<terrain::Terrain>();
        terrain::update(ctx, &mut state);
        *ctx.world.resource_mut::<terrain::Terrain>() = state;
        ctx.scene3d.camera.position.x += 0.5;
    }
    let game = Game::new("terrain", 800, 600)
        .plugin(ponko::water::WaterPlugin)
        .system(fly);
    measure(game, |ctx| {
        let state = terrain::setup(ctx, "", 16.0);
        ctx.world.insert_resource(state);
    })
}

/// The water example: a lake, a river and the sea, with crates floating
/// on all three (buoyancy forces every frame, 3D physics).
fn floating_bodies() -> PerfReport {
    let game = Game::new("water", 800, 600)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .plugin(water::WaterDemo);
    measure(game, |_| {})
}

/// Each scene's most allocations per frame, on average over its steady
/// frames, and why it isn't zero. The count is the whole process's: 0.25
/// per frame is 60 over the run, where allocating every frame is 240.
const BOUNDS: [(&str, f32, &str); 4] = [
    ("UI on four 3D panels", 0.25, "none"),
    ("instance batches", 0.25, "none"),
    ("terrain and a lake", 0.25, "none"),
    (
        "water with floating crates",
        6.5,
        "rapier's own step: the bodies the forces touch (its modified list is taken, not cleared, every step), \
         its solver's stage sync and, in builds with debug assertions, its contact graph checks",
    ),
];

#[test]
fn steady_3d_frames_stay_within_their_allocation_bounds() {
    type Scene = fn() -> PerfReport;
    let scenes: [Scene; 4] = [ui_panels, instance_batches, terrain_and_lake, floating_bodies];
    let mut table = String::new();
    let mut over = Vec::new();
    for ((name, bound, why), scene) in BOUNDS.into_iter().zip(scenes) {
        let report = scene();
        let allocs = report.allocs.expect("the counting allocator is installed");
        let _ = writeln!(
            table,
            "| {name} | {} frames, {} entities | {:.2} | {} |",
            report.frames, report.entities, allocs.per_frame, allocs.max_per_frame
        );
        for s in report.systems.iter().filter(|s| s.allocs_per_frame > 0.0) {
            let _ = writeln!(table, "|   system {} | {:.2} | |", s.name, s.allocs_per_frame);
        }
        if allocs.per_frame > bound {
            over.push(format!(
                "{name}: {:.2} per frame, at most {bound} ({why})",
                allocs.per_frame
            ));
        }
    }
    eprintln!("allocations per frame (average | worst):\n{table}");
    assert!(
        over.is_empty(),
        "allocating more per frame than before:\n{}\n{table}",
        over.join("\n")
    );
}
