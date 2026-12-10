//! A regression check for the ambient emitters' per-frame path: with
//! 10,000 emitters registered, a listener walking and an emitter moving
//! every frame, the frames allocate nothing once no voice starts or stops.
//!
//! One test per binary, and a thread-local counter: only the thread running
//! the game counts, so other threads in the process can't disturb the
//! zero-allocation assertion.
// Ranking real and virtual voices needs the mixer.
#![cfg(all(feature = "3d", feature = "audio"))]

use ponko::audio::{AmbientEmitter, AmbientId, AmbientShape};
use ponko::d3::{AudioListener, AudioSettings};
use ponko::math::DVec3;
use ponko::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountingAllocator;
thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}
fn record_allocation() {
    if TRACK.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
    }
}
// SAFETY: all allocation and deallocation operations delegate unchanged to System.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        // SAFETY: the allocator caller supplies a valid layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        // SAFETY: the allocator caller supplies a valid layout.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record_allocation();
        // SAFETY: the allocation and layout come from the allocator caller.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the allocation and layout come from the allocator caller.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Machine(AmbientId);

#[test]
fn ten_thousand_emitters_allocate_nothing_per_frame_in_steady_state() {
    let mut frame = 0u32;
    Game::new("allocations", 1, 1)
        .headless_frames(true)
        .setup(|ctx| {
            ctx.audio.open_offline(48_000);
            ctx.audio.set_voice_limit(4);
            let hum = ctx.audio.create(48_000, &[0.1; 48_000]);
            // Scattered over 40 x 40 km, mostly out of earshot.
            let mut seed = 3u64;
            let mut next = move || {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (seed >> 11) as f64 / (1u64 << 53) as f64
            };
            for _ in 0..10_000 {
                let at = DVec3::new(next() * 40_000.0 - 20_000.0, 0.0, next() * 40_000.0 - 20_000.0);
                let settings = AudioSettings::default().with_max_distance(100.0 + next() as f32 * 500.0);
                ctx.audio
                    .add_ambient(AmbientEmitter::new(hum, AmbientShape::point(at)).with_settings(settings));
            }
            // Around the listener: a forest, a stream and a machine, more
            // than the voice limit, so ranking and virtual voices run too.
            let near = AudioSettings::default().with_max_distance(400.0).with_min_distance(5.0);
            ctx.audio.add_ambient(
                AmbientEmitter::new(
                    hum,
                    AmbientShape::region(DVec3::new(-200.0, 0.0, -200.0), DVec3::new(200.0, 30.0, 200.0)),
                )
                .with_settings(near),
            );
            ctx.audio.add_ambient(
                AmbientEmitter::new(
                    hum,
                    AmbientShape::polyline(vec![
                        DVec3::new(-300.0, 0.0, 20.0),
                        DVec3::new(0.0, 0.0, 40.0),
                        DVec3::new(300.0, 0.0, 10.0),
                    ]),
                )
                .with_settings(near),
            );
            for x in [-30.0, -10.0, 10.0, 30.0] {
                ctx.audio.add_ambient(
                    AmbientEmitter::new(hum, AmbientShape::point(DVec3::new(x, 0.0, -25.0))).with_settings(near),
                );
            }
            let machine = ctx.audio.add_ambient(
                AmbientEmitter::new(hum, AmbientShape::point(DVec3::new(5.0, 0.0, 5.0))).with_settings(near),
            );
            ctx.world.insert_resource(Machine(machine));
        })
        .system(move |ctx: &mut Ctx| {
            frame += 1;
            if frame == 10 {
                ALLOCS.set(0);
                TRACK.set(true);
            }
            // Walking slowly inside one grid cell; the machine circling.
            let t = frame as f32 * 0.1;
            ctx.audio.set_listener(Some(AudioListener {
                position: vec3(10.0 + t, 1.7, 10.0 + t * 0.5),
                rotation: Quat::from_rotation_y(t * 0.05),
            }));
            let machine = ctx.world.resource::<Machine>().0;
            let angle = f64::from(t);
            ctx.audio.set_ambient_shape(
                machine,
                AmbientShape::point(DVec3::new(5.0 + angle.cos() * 3.0, 0.0, 5.0 + angle.sin() * 3.0)),
            );
            // The mix is the audio thread's work: rendered outside the count.
            TRACK.set(false);
            let mix = ctx.audio.render_offline(ctx.time.dt());
            drop(mix);
            if (10..40).contains(&frame) {
                TRACK.set(true);
            }
            if frame == 40 {
                let stats = ctx.audio.ambient_stats();
                let count = ctx.audio.voice_count();
                assert!(stats.in_range >= 7, "{stats:?}");
                assert_eq!(count.real, 4, "{count:?}");
                assert!(count.virtualized >= 3, "{count:?}");
                assert_eq!(ALLOCS.get(), 0, "allocations while the listener and an emitter moved");
            }
        })
        .run_headless(42);
}
