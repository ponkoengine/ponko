//! Heap allocations per steady-state frame, scene by scene: an empty game,
//! a 2D scene with sprites, physics and a tile map, a UI screen with text,
//! particles, sounds playing and an animated skinned 3D scene. Each runs
//! whole headless frames (simulation, frame systems, UI and the draw
//! lists; no window, no GPU) under the counting allocator, and its count
//! per frame is held to a bound so a new allocation in a hot path shows
//! up here. The reference games' walk-throughs are in
//! `tests/frame_allocs_games.rs`, the 3D scenes (UI panels, instance
//! batches, terrain, water) in `tests/frame_allocs_3d.rs`; the renderer's
//! own frame (GPU) is in `src/render/frame_alloc_render_test.rs`.
//!
//! The numbers are the whole process's, so this file has a single test and
//! nothing else runs while it counts. The guide's "Allocations per frame"
//! (`book/src/performance.md`) has the table these bounds come from.
#![cfg(feature = "physics")]

use ponko::d2::{Collider, ParticleEmitter, ParticleSettings, ParticleShape, RigidBody, Sprite, Transform};
use ponko::perf::{CountingAllocator, PerfReport};
use ponko::prelude::*;
use std::fmt::Write as _;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Frames run before counting: caches, pools and tables fill.
const WARMUP: u64 = 120;
/// Frames counted.
const FRAMES: u64 = 240;

/// Allocations per frame (average and worst) of a scene's steady state.
#[derive(Debug, Clone, Copy)]
struct Count {
    average: f32,
    worst: u32,
}

fn measure(game: Game, setup: impl FnOnce(&mut Ctx) + 'static) -> (Count, PerfReport) {
    let (_world, report) = game.headless_frames(true).profile_headless_with(WARMUP, FRAMES, setup);
    let allocs = report.allocs.expect("the counting allocator is installed");
    let count = Count {
        average: allocs.per_frame,
        worst: allocs.max_per_frame,
    };
    (count, report)
}

/// A texture of `size` x `size` white pixels.
fn white(ctx: &mut Ctx, size: u32) -> Texture {
    ctx.gfx
        .create_texture(size, size, &vec![255; (size * size * 4) as usize])
}

// ---- The scenes -------------------------------------------------------------

fn empty() -> (Count, PerfReport) {
    measure(Game::new("empty", 320, 240), |_| {})
}

#[derive(Component)]
struct Drift(Vec2);

fn drift(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    ctx.world.query::<(&mut Transform, &Drift)>().for_each(|(t, d)| {
        t.position += d.0 * dt;
        if t.position.x > 800.0 {
            t.position.x -= 800.0;
        }
    });
}

/// 2 000 drifting sprites, 200 bodies falling on a floor, a 64 x 64 tile map.
fn scene_2d() -> (Count, PerfReport) {
    let game = Game::new("2d", 800, 600).physics(vec2(0.0, 980.0)).sim_system(drift);
    measure(game, |ctx| {
        let tex = white(ctx, 8);
        let mut rng = Rng::new(3);
        ctx.world.spawn_batch((0..2_000).map(|_| {
            let at = vec2(rng.range(0.0, 800.0), rng.range(0.0, 600.0));
            (
                Transform::at(at),
                Sprite::new(tex),
                Drift(vec2(rng.range(10.0, 40.0), 0.0)),
            )
        }));
        ctx.world.spawn((
            Transform::at(vec2(400.0, 590.0)),
            RigidBody::fixed(),
            Collider::rect(vec2(800.0, 20.0)),
        ));
        for i in 0..200 {
            let at = vec2(20.0 + (i % 40) as f32 * 19.0, 100.0 + (i / 40) as f32 * 30.0);
            ctx.world.spawn((
                Transform::at(at),
                Sprite::new(tex),
                RigidBody::dynamic(),
                Collider::circle(6.0),
            ));
        }
        let tiles = ponko::sheet::SpriteSheet::new(white(ctx, 64), 16, 16);
        let mut map = ponko::tilemap::TileMap::new(tiles, 64, 64);
        for y in 0..64 {
            for x in 0..64 {
                map.set(x, y, Some(((x + y) % 4) as u16));
            }
        }
        ctx.world.spawn((Transform::default(), map));
    })
}

#[derive(Default)]
struct Hud {
    score: Option<ponko::ui::UiId>,
    line: String,
}

/// A frame system writing a counter into a label and drawing text, the
/// way a HUD does, into a string it keeps.
fn hud(ctx: &mut Ctx) {
    let frame = ctx.time.frame();
    let (ui, gfx) = (&mut ctx.ui, &mut ctx.gfx);
    ctx.world.resource_scope::<Hud, _>(|_, hud| {
        hud.line.clear();
        let _ = write!(hud.line, "Score {}", frame % 1000);
        if let Some(id) = hud.score {
            ui.set_text(id, &hud.line);
        }
        gfx.draw_text(&hud.line, vec2(10.0, 10.0), 24.0, Color::WHITE);
        gfx.draw_text("A line that stays the same", vec2(10.0, 40.0), 16.0, Color::WHITE);
    });
}

/// A retained menu (title, ten buttons, a label whose text changes every
/// frame) and immediate text drawn every frame.
fn ui_text() -> (Count, PerfReport) {
    let game = Game::new("ui", 800, 600).system(hud);
    measure(game, |ctx| {
        let root = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).id();
        ctx.ui.label(root, "Main menu");
        for i in 0..10 {
            ctx.ui.button(root, format!("Option {i}"));
        }
        let score = ctx.ui.label(root, "Score 0").id();
        ctx.ui.push_modeless(root);
        ctx.world.insert_resource(Hud {
            score: Some(score),
            line: String::with_capacity(64),
        });
    })
}

/// Three emitters of a few hundred living particles each.
fn particles() -> (Count, PerfReport) {
    measure(Game::new("particles", 800, 600), |ctx| {
        let soft = white(ctx, 16);
        for (i, rate) in [120.0, 300.0, 60.0].into_iter().enumerate() {
            let settings = ParticleSettings::default()
                .with_rate(rate)
                .with_lifetime(1.0, 2.0)
                .with_speed(20.0, 80.0)
                .with_shape(ParticleShape::Circle { radius: 10.0 })
                .with_texture(soft);
            ctx.world.spawn((
                Transform::at(vec2(200.0 + 200.0 * i as f32, 300.0)),
                ParticleEmitter::new(settings),
            ));
        }
    })
}

/// A looping song, a looping ambience and a short sound started every
/// half second.
fn audio() -> (Count, PerfReport) {
    fn tone(rate: u32, seconds: f32, hz: f32) -> Vec<f32> {
        let n = (rate as f32 * seconds) as usize;
        (0..n)
            .map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.2)
            .collect()
    }
    struct Blip(ponko::audio::Sound);
    fn blip(ctx: &mut Ctx) {
        if ctx.time.frame().is_multiple_of(30) {
            let sound = ctx.world.resource::<Blip>().0;
            ctx.audio.play(sound);
        }
    }
    let game = Game::new("audio", 320, 240).system(blip);
    measure(game, |ctx| {
        let rate = 44_100;
        let looping = SoundParams::default().with_looping(true);
        let song = ctx.audio.create(rate, &tone(rate, 2.0, 220.0));
        ctx.audio.play_ex(song, looping);
        let wind = ctx.audio.create(rate, &tone(rate, 1.0, 90.0));
        ctx.audio.play_ex(wind, looping);
        let short = ctx.audio.create(rate, &tone(rate, 0.1, 880.0));
        ctx.world.insert_resource(Blip(short));
    })
}

/// Each scene's most allocations per frame, on average over its steady
/// frames, and why it isn't zero. The count is the whole process's, so a
/// scene that allocates nothing still sees another thread's allocation now
/// and then: 0.25 per frame is 60 over the run, where allocating every
/// frame is at least 240.
const BOUNDS: [(&str, f32, &str); 5] = [
    ("empty game", 0.25, "none"),
    (
        "2D: sprites, physics, tile map",
        1.2,
        "rapier's own step: the bodies falling asleep, and its debug-build checks",
    ),
    (
        "UI screen with text",
        2.25,
        "taffy's flexbox lays the menu out again for the label that changed: its item and line vectors",
    ),
    ("particles", 0.25, "none"),
    ("audio playing", 0.25, "none"),
];

#[test]
fn steady_frames_stay_within_their_allocation_bounds() {
    type Scene = fn() -> (Count, PerfReport);
    let scenes: [Scene; 5] = [empty, scene_2d, ui_text, particles, audio];
    let mut table = String::new();
    let mut over = Vec::new();
    for ((name, bound, why), scene) in BOUNDS.into_iter().zip(scenes) {
        let (count, report) = scene();
        let _ = writeln!(
            table,
            "| {name} | {} frames, {} entities | {:.2} | {} |",
            report.frames, report.entities, count.average, count.worst
        );
        for s in report.systems.iter().filter(|s| s.allocs_per_frame > 0.0) {
            let _ = writeln!(table, "|   system {} | {:.2} | |", s.name, s.allocs_per_frame);
        }
        if count.average > bound {
            over.push(format!(
                "{name}: {:.2} per frame, at most {bound} ({why})",
                count.average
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
