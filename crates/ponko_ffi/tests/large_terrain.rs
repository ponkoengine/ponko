//! Large terrain through the C API: heights from a C callback on worker
//! threads, updates until settled, ground queries, stats, the origin, and
//! the errors.
#![allow(deprecated)] // also covers the fixed-layout forms ABI 3 removes (#390)
use ponko_ffi::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};

use PonkoStatus::*;

fn height(x: f64, z: f64) -> f32 {
    ((x * 0.01).sin() * 30.0 + (z * 0.013).cos() * 20.0) as f32
}

/// Fills a region; counts its calls in `user` (an `AtomicUsize`).
unsafe extern "C" fn fill(user: *mut c_void, region: *const PonkoTerrainRegion, out: *mut f32, count: usize) {
    unsafe {
        let calls = &*user.cast::<AtomicUsize>();
        calls.fetch_add(1, Ordering::Relaxed);
        let r = &*region;
        let n = r.count as usize;
        assert_eq!(count, n * n);
        let out = std::slice::from_raw_parts_mut(out, count);
        for (k, h) in out.iter_mut().enumerate() {
            let (i, j) = ((k % n) as f64, (k / n) as f64);
            *h = height(r.corner_x + i * r.spacing, r.corner_z + j * r.spacing);
        }
    }
}

fn desc(levels: u32) -> PonkoLargeTerrainDesc {
    let mut d: PonkoLargeTerrainDesc = unsafe { std::mem::zeroed() };
    (d.struct_size, d.version) = (
        size_of::<PonkoLargeTerrainDesc>() as u32,
        PONKO_LARGE_TERRAIN_DESC_VERSION,
    );
    let corner = PonkoVec2 { x: -4096.0, y: -4096.0 };
    assert_eq!(
        unsafe { ponko_large_terrain_desc(corner, 8192.0, levels, &mut d) },
        PONKO_OK
    );
    d.resolution = 17;
    d.max_uploads = 64;
    d
}

fn stats(t: *mut PonkoLargeTerrain) -> (PonkoLargeTerrainStats, bool) {
    let mut s: PonkoLargeTerrainStats = unsafe { std::mem::zeroed() };
    (s.struct_size, s.version) = (
        size_of::<PonkoLargeTerrainStats>() as u32,
        PONKO_LARGE_TERRAIN_STATS_VERSION,
    );
    let mut settled = false;
    assert_eq!(unsafe { ponko_large_terrain_stats(t, &mut s, &mut settled) }, PONKO_OK);
    (s, settled)
}

unsafe extern "C" fn ground(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let calls = &*user.cast::<AtomicUsize>();
        let mut material = PonkoMaterial::default();
        let white = PonkoColor {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        assert_eq!(
            ponko_ctx_create_material(ctx, &ponko_material_desc(white), &mut material),
            PONKO_OK
        );
        let d = desc(6);
        let t = ponko_large_terrain_new(&d, material, Some(fill), user);
        assert!(!t.is_null());
        let eye = PonkoVec3 {
            x: 100.0,
            y: 80.0,
            z: 100.0,
        };
        let mut settled = false;
        for _ in 0..60_000 {
            assert_eq!(ponko_large_terrain_update(t, ctx, eye), PONKO_OK);
            if stats(t).1 {
                settled = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(settled);
        assert!(calls.load(Ordering::Relaxed) > 0);
        let (s, _) = stats(t);
        assert!(s.drawn > 0 && s.loaded >= s.drawn && s.gpu_bytes > 0);
        assert_eq!(s.finest_level, 5);

        // The ground under the eye, at full resolution (heights 16 m apart).
        let (mut found, mut h, mut n) = (false, 0.0, PonkoVec3::default());
        assert_eq!(
            ponko_large_terrain_height_at(t, 96.0, 112.0, &mut found, &mut h, &mut n),
            PONKO_OK
        );
        assert!(found && (h - height(96.0, 112.0)).abs() < 1e-3 && n.y > 0.0);
        let mut tile = PonkoLargeTerrainTile::default();
        assert_eq!(
            ponko_large_terrain_finest_tile(t, 96.0, 112.0, &mut found, &mut tile),
            PONKO_OK
        );
        assert!(found);
        assert_eq!((tile.level, tile.size, tile.count), (5, 256.0, 17 * 17));
        assert!(!tile.heights.is_null());
        assert_eq!(
            ponko_large_terrain_height_at(t, 9000.0, 0.0, &mut found, null_mut(), null_mut()),
            PONKO_OK
        );
        assert!(!found, "outside the terrain");

        // An offset of its own moves the ground, rebuilding nothing.
        let offset = PonkoVec3 {
            x: 1000.0,
            y: 0.0,
            z: 0.0,
        };
        assert_eq!(ponko_large_terrain_set_offset(t, ctx, offset), PONKO_OK);
        let mut moved = 0.0;
        assert_eq!(
            ponko_large_terrain_height_at(t, -904.0, 112.0, &mut found, &mut moved, null_mut()),
            PONKO_OK
        );
        assert!(found && moved == h);

        // Errors: no terrain, an output without a header, a material from elsewhere.
        assert_eq!(ponko_large_terrain_update(null_mut(), ctx, eye), PONKO_INVALID_ARGUMENT);
        let mut bare: PonkoLargeTerrainStats = std::mem::zeroed();
        assert_eq!(
            ponko_large_terrain_stats(t, &mut bare, null_mut()),
            PONKO_INVALID_ARGUMENT
        );
        let other = ponko_large_terrain_new(&d, PonkoMaterial { id: 999 }, Some(fill), user);
        assert_eq!(ponko_large_terrain_update(other, ctx, eye), PONKO_INVALID_ARGUMENT);
        ponko_large_terrain_free(other);

        assert_eq!(ponko_large_terrain_clear(t, ctx), PONKO_OK);
        assert_eq!(stats(t).0.loaded, 0);
        ponko_large_terrain_free(t);
    }
}

#[test]
fn large_terrain_streams_from_a_c_callback() {
    let calls = AtomicUsize::new(0);
    unsafe {
        let g = ponko_game_new(c"large".as_ptr(), 640, 360);
        let mut world = null_mut();
        let user = (&raw const calls).cast_mut().cast();
        assert_eq!(ponko_game_run_headless(g, 1, Some(ground), user, &mut world), PONKO_OK);
        ponko_world_free(world);
    }
    assert!(
        calls.load(Ordering::Relaxed) > 10,
        "the system ran and the tiles were filled"
    );
}

#[test]
fn bad_large_terrain_descriptions_are_refused() {
    let calls = AtomicUsize::new(0);
    let user = (&raw const calls).cast_mut().cast();
    unsafe {
        // No callback, no description, a resolution off the powers of two,
        // a header from a newer library.
        assert!(ponko_large_terrain_new(&desc(4), PonkoMaterial::default(), None, user).is_null());
        assert!(ponko_large_terrain_new(null(), PonkoMaterial::default(), Some(fill), user).is_null());
        let mut d = desc(4);
        d.resolution = 20;
        assert!(ponko_large_terrain_new(&d, PonkoMaterial::default(), Some(fill), user).is_null());
        let mut d = desc(4);
        d.version = PONKO_LARGE_TERRAIN_DESC_VERSION + 1;
        assert!(ponko_large_terrain_new(&d, PonkoMaterial::default(), Some(fill), user).is_null());
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}
