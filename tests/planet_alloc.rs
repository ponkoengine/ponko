//! A regression check for a planet seen by a still camera: its update
//! allocates nothing.
//!
//! One test per binary, and a thread-local counter: only the thread running
//! the game counts, so the planet's worker threads (idle here) and other
//! threads in the process can't disturb the zero-allocation assertion.
#![cfg(feature = "3d")]
use ponko::planet::{GlobeCamera, LatLon, PatchSamples, Planet, PlanetAtmosphere, PlanetDesc, PlanetPatch};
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

#[test]
fn a_settled_planet_updates_without_allocating() {
    Game::new("allocations", 1280, 720).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let desc = PlanetDesc::new(1_000_000.0).with_resolution(17).with_levels(10);
        let mut planet = Planet::new(desc, material, |patch: &PlanetPatch, out: &mut PatchSamples| {
            let n = patch.count();
            for (k, h) in out.heights.iter_mut().enumerate() {
                *h = (patch.direction(k % n, k / n).x * 40.0).sin() as f32 * 3000.0;
            }
        });
        planet.set_atmosphere(ctx, Some(PlanetAtmosphere::default()));
        let mut camera = GlobeCamera::new(LatLon::new(30.0, 40.0), 20_000.0);
        camera.tilt = 50.0;
        camera.update(&mut ctx.scene3d.camera, &desc, ctx.gfx.world_origin(), 0.0);
        for _ in 0..60_000 {
            planet.update(ctx);
            if planet.is_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(planet.is_settled());
        // A few updates more: the scratch lists reach their size.
        for _ in 0..4 {
            planet.update(ctx);
        }
        ALLOCS.set(0);
        TRACK.set(true);
        for _ in 0..200 {
            planet.update(ctx);
            camera.update(&mut ctx.scene3d.camera, &desc, ctx.gfx.world_origin(), 1.0 / 60.0);
            std::hint::black_box(planet.height_at(LatLon::new(30.0, 40.0)));
            std::hint::black_box(planet.pick_screen(ctx, vec2(640.0, 360.0)));
        }
        TRACK.set(false);
        assert_eq!(ALLOCS.get(), 0, "allocations in 200 still updates");
        assert!(planet.stats().drawn > 0);
    });
}
