//! Ambient sound at world scale, without a device (`audio-world/...`):
//! thousands of looping sources scattered over a 40 × 40 km world (each
//! heard up to 100–600 m away), a listener driving through it at 30 m/s,
//! the mix rendered offline at 48 kHz.
//!
//! - `audio-world/sources-<n>-frame`: `n` entity sources
//!   (`d3::AudioSource`), the game side of one frame.
//! - `audio-world/sources-<n>-mix`: mixing that frame's 1/60 s.
//! - `audio-world/ambient-<n>-frame` and `-mix`: the same world as `n`
//!   ambient emitters (`Audio::add_ambient`).
//!
//! Each prints the voices heard and virtual, the heap the sources took and
//! the allocations per frame.
use std::time::{Duration, Instant};

use ponko::audio::{AmbientEmitter, AmbientShape};
use ponko::d3::{AudioListener, AudioSettings, AudioSource, Transform};
use ponko::math::DVec3;
use ponko::prelude::*;

use crate::{Bench, alloc, report};

const WARMUP: usize = 30;
const FRAMES: usize = 300;
const DT: f32 = 1.0 / 60.0;
const RATE: u32 = 48_000;
/// The world's side, metres.
const SIDE: f32 = 40_000.0;

/// What a run measured.
struct Measured {
    frames: Vec<Duration>,
    mixes: Vec<Duration>,
    real: u32,
    virtualized: u32,
    setup_bytes: i64,
    setup: Duration,
    allocs: u64,
}

/// A deterministic random number in 0..1.
fn rng(seed: &mut u64) -> f32 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*seed >> 40) as f32 / (1u64 << 24) as f32
}

/// Eight different hums, a second each.
fn hums(ctx: &mut Ctx) -> Vec<Sound> {
    (0..8)
        .map(|k| {
            let hz = 110.0 * (k + 1) as f32;
            let samples: Vec<f32> = (0..RATE)
                .map(|i| (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 0.05)
                .collect();
            ctx.audio.create(RATE, &samples)
        })
        .collect()
}

/// The listener at `frame`: driving east at 30 m/s through the middle.
fn listener_at(frame: usize) -> Vec3 {
    vec3(-2_000.0 + frame as f32 * DT * 30.0, 1.7, 150.0)
}

fn report_run(b: &mut Bench, prefix: &str, m: Measured) {
    let Measured {
        mut frames,
        mut mixes,
        real,
        virtualized,
        setup_bytes,
        setup,
        allocs,
    } = m;
    let mut sorted = frames.clone();
    sorted.sort();
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or_default();
    eprintln!(
        "{prefix}: {real} heard, {virtualized} virtual, frame median {:.2} us, setup {:.1} ms, {:.2} MiB kept, {:.2} allocs/frame",
        median.as_secs_f64() * 1e6,
        setup.as_secs_f64() * 1e3,
        setup_bytes as f64 / (1024.0 * 1024.0),
        allocs as f64 / FRAMES as f64
    );
    let frame_name = format!("{prefix}-frame");
    if !b.skips(&frame_name) {
        let mut record = report::Record::new(&frame_name, report::Kind::Steady, WARMUP, &mut frames);
        record.world_bytes = Some(setup_bytes.max(0) as usize);
        record.set_allocs(
            alloc::Counts {
                count: allocs,
                bytes: 0,
            },
            FRAMES,
        );
        b.report(record);
    }
    let mix_name = format!("{prefix}-mix");
    if !b.skips(&mix_name) {
        b.report(report::Record::new(&mix_name, report::Kind::Steady, WARMUP, &mut mixes));
    }
}

/// Places `n` sources the way `kind` says, then drives through them.
fn measure(n: usize, kind: Kind) -> Measured {
    let mut world = Game::new("audio world bench", 1, 1).run_headless_with(0, move |ctx| {
        ctx.audio.open_offline(RATE);
        let hums = hums(ctx);
        let mut seed = 11u64;
        let before = alloc::live_bytes();
        let start = Instant::now();
        for i in 0..n {
            let (x, z) = (rng(&mut seed) * SIDE - SIDE / 2.0, rng(&mut seed) * SIDE - SIDE / 2.0);
            let settings = AudioSettings::default()
                .with_sound(SoundParams::default().with_looping(true))
                .with_max_distance(100.0 + rng(&mut seed) * 500.0);
            let hum = hums[i % hums.len()];
            match kind {
                Kind::Sources => {
                    ctx.world
                        .spawn((Transform::at(vec3(x, 0.0, z)), AudioSource::new(hum, settings)));
                }
                Kind::Ambient => {
                    let at = DVec3::new(f64::from(x), 0.0, f64::from(z));
                    ctx.audio
                        .add_ambient(AmbientEmitter::new(hum, AmbientShape::point(at)).with_settings(settings));
                }
            }
        }
        // The first frame starts every entity source.
        ctx.audio.set_listener(Some(AudioListener {
            position: listener_at(0),
            rotation: Quat::IDENTITY,
        }));
        ctx.bench_audio_frame(DT);
        let setup = start.elapsed();
        let setup_bytes = alloc::live_bytes() - before;
        let (mut frames, mut mixes) = (Vec::with_capacity(FRAMES), Vec::with_capacity(FRAMES));
        let mut allocs = 0;
        for frame in 0..WARMUP + FRAMES {
            ctx.audio.set_listener(Some(AudioListener {
                position: listener_at(frame),
                rotation: Quat::IDENTITY,
            }));
            let counted = alloc::Counts::now();
            let start = Instant::now();
            ctx.bench_audio_frame(DT);
            let game = start.elapsed();
            let counted = alloc::Counts::now().since(counted);
            let start = Instant::now();
            std::hint::black_box(ctx.audio.render_offline(DT));
            let mix = start.elapsed();
            if frame >= WARMUP {
                frames.push(game);
                mixes.push(mix);
                allocs += counted.count;
            }
        }
        let count = ctx.audio.voice_count();
        if kind == Kind::Ambient {
            let stats = ctx.audio.ambient_stats();
            eprintln!(
                "audio-world/ambient-{n}: {} pieces checked in the last frame, {} in earshot",
                stats.checked, stats.in_range
            );
        }
        ctx.world.insert_resource(Measured {
            frames,
            mixes,
            real: count.real,
            virtualized: count.virtualized,
            setup_bytes,
            setup,
            allocs,
        });
    });
    world.remove_resource::<Measured>().expect("the measurements")
}

/// How the sources are placed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Entities with `d3::AudioSource`: every one a voice, followed every
    /// frame.
    Sources,
    /// Ambient emitters: a voice only in earshot.
    Ambient,
}

pub fn run(b: &mut Bench) {
    for (kind, name) in [(Kind::Sources, "sources"), (Kind::Ambient, "ambient")] {
        for n in [10_000usize, 100_000] {
            let prefix = format!("audio-world/{name}-{n}");
            if b.skips(&format!("{prefix}-frame")) && b.skips(&format!("{prefix}-mix")) {
                continue;
            }
            let m = measure(n, kind);
            report_run(b, &prefix, m);
        }
    }
}
