//! 3D particle simulation without a window (`particles3d/...`): emitters
//! spawn, move and expire particles, as `update_particles` does each frame,
//! after they have reached their steady particle count. The time is one
//! frame's simulation; emitters advance on all cores.
//!
//! - `100k-10`: ten emitters of about 10,000 living particles each, from a
//!   cone, with drag.
//! - `100k-1`: one emitter of about 100,000 living particles (one thread).
//! - `100k-1-random` and `100k-1-turbulence`: the same with every particle
//!   starting in a random direction, and with turbulence on (scrolling).
use std::hint::black_box;
use std::time::{Duration, Instant};

use ponko::d3::{ParticleDirection, ParticleEmitter, ParticleSettings, ParticleShape, ParticleTurbulence, Transform};
use ponko::prelude::*;

use crate::{Bench, report};

/// Frames until the pools are full (lifetimes are at most 1.5 s).
const WARMUP: usize = 120;
const FRAMES: usize = 200;
const DT: f32 = 1.0 / 60.0;

/// Every timed frame and the particles alive in the last one.
struct Times(Vec<Duration>, usize);

/// About `live` particles at once: `live` per second living 0.5–1.5 s.
fn settings(live: usize, seed: u64, kind: Kind) -> ParticleSettings {
    let base = ParticleSettings::default()
        .with_rate(live as f32)
        .with_lifetime(0.5, 1.5)
        .with_speed(1.0, 4.0)
        .with_shape(ParticleShape::Cone { angle: 0.6 })
        .with_drag(0.3)
        .with_max_particles(live * 3 / 2)
        .with_seed(seed);
    match kind {
        Kind::Plain => base,
        Kind::Random => base.with_direction(ParticleDirection::Random),
        Kind::Turbulence => base.with_turbulence(ParticleTurbulence::new(1.0, 0.5).with_scroll(vec3(0.5, 0.0, 0.0))),
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Plain,
    Random,
    Turbulence,
}

pub fn run(b: &mut Bench) {
    for (name, emitters, per, kind) in [
        ("particles3d/100k-10", 10, 10_000, Kind::Plain),
        ("particles3d/100k-1", 1, 100_000, Kind::Plain),
        ("particles3d/100k-1-random", 1, 100_000, Kind::Random),
        ("particles3d/100k-1-turbulence", 1, 100_000, Kind::Turbulence),
    ] {
        if b.skips(name) {
            continue;
        }
        let mut world = Game::new("particles bench", 1280, 720).run_headless_with(0, move |ctx| {
            for i in 0..emitters {
                let s = settings(per, i as u64 + 1, kind);
                ctx.world
                    .spawn((Transform::at(vec3(i as f32, 0.0, 0.0)), ParticleEmitter::new(s)));
            }
            let mut times = Vec::with_capacity(FRAMES);
            let mut live = 0;
            for frame in 0..WARMUP + FRAMES {
                let start = Instant::now();
                live = ctx.bench_particle3d_frame(DT);
                let took = start.elapsed();
                black_box(live);
                if frame >= WARMUP {
                    times.push(took);
                }
            }
            ctx.world.insert_resource(Times(times, live));
        });
        let Times(mut times, live) = world.remove_resource::<Times>().expect("the times");
        let expected = emitters * per;
        assert!(
            live > expected * 9 / 10 && live < expected * 11 / 10,
            "about {expected} particles alive, got {live}"
        );
        eprintln!("{name}: {live} particles in the last frame");
        b.report(report::Record::new(name, report::Kind::Steady, WARMUP, &mut times));
    }
}
