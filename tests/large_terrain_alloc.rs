//! A large terrain under a still camera allocates nothing per frame: its
//! update, ray picks, ground and profile queries, and region requests (with
//! 3D physics, its colliders too). The count is the system's own, made on
//! its thread, so another test running meanwhile doesn't change it.
//!
//! Its own binary: it replaces the global allocator.
#![cfg(feature = "3d")]

use std::cell::RefCell;

use ponko::perf::CountingAllocator;
use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion, TerrainSample};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn height(x: f32, z: f32) -> f32 {
    (x * 0.01).sin() * 20.0 + (z * 0.013).cos() * 15.0 + (x * 0.07 + z * 0.05).sin() * 2.0
}

fn fill(region: &TerrainRegion, out: &mut [f32]) {
    let n = region.count();
    for (k, h) in out.iter_mut().enumerate() {
        let p = region.point(k % n, k / n);
        *h = height(p.x, p.y);
    }
}

/// The terrain, the eye it is seen from, and the profile buffer a game
/// keeps from frame to frame.
struct Ground {
    terrain: LargeTerrain,
    eye: Vec3,
    profile: Vec<TerrainSample>,
}

thread_local! {
    /// The game's thread runs the setup and the system; a terrain isn't
    /// `Sync`, so it isn't a resource.
    static GROUND: RefCell<Option<Ground>> = const { RefCell::new(None) };
}

/// What a building tool does every frame: keep the region it works on
/// wanted, update the terrain, pick the ground under the cursor, and ask
/// for the ground at a point and along a segment.
fn use_terrain(ctx: &mut Ctx) {
    GROUND.with_borrow_mut(|ground| {
        let ground = ground.as_mut().expect("the setup made the terrain");
        let eye = ground.eye;
        let (min, max) = (vec2(-100.0, -100.0), vec2(300.0, 200.0));
        ground.terrain.request_region(ctx, min, max);
        ground.terrain.update_from(ctx, eye);
        assert!(ground.terrain.is_region_ready(min, max));
        let hit = ground.terrain.cast_ray(eye, vec3(0.3, -1.0, 0.2), 1_000.0);
        let hit = hit.expect("the ground is under the eye");
        let under = ground.terrain.ground_at(hit.point.x, hit.point.z);
        assert!(under.is_some());
        let at = vec2(hit.point.x, hit.point.z);
        assert!(ground.terrain.profile(at, at + vec2(200.0, 50.0), &mut ground.profile));
    });
}

#[test]
fn a_still_camera_updates_picks_and_queries_without_allocating() {
    let game = Game::new("t", 320, 240).headless_frames(true).system(use_terrain);
    let (_world, report) = game.profile_headless_with(30, 120, |ctx| {
        let desc = LargeTerrainDesc::new(vec2(-4_096.0, -4_096.0), 8_192.0, 7);
        let mut terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), fill);
        #[cfg(feature = "physics3d")]
        {
            use ponko::d3::{ColliderFocus, Transform};
            use ponko::terrain::LargeTerrainColliders;
            terrain = terrain.with_colliders(LargeTerrainColliders::default());
            ctx.world
                .spawn((Transform::at(vec3(20.0, 0.0, 10.0)), ColliderFocus::new(80.0, 120.0)));
        }
        let eye = vec3(0.0, height(0.0, 0.0) + 40.0, 0.0);
        // Everything round the eye loaded, and the region the tool asks
        // for, before the frames are counted.
        for _ in 0..60_000 {
            terrain.request_region(ctx, vec2(-100.0, -100.0), vec2(300.0, 200.0));
            terrain.update_from(ctx, eye);
            if terrain.is_settled() && terrain.is_region_ready(vec2(-100.0, -100.0), vec2(300.0, 200.0)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(terrain.is_settled(), "the terrain didn't settle");
        #[cfg(feature = "physics3d")]
        assert!(terrain.stats().colliders > 0);
        let profile = Vec::with_capacity(4096);
        GROUND.set(Some(Ground { terrain, eye, profile }));
    });
    let system = report.system("use_terrain").expect("the system ran");
    assert_eq!(system.allocs_per_frame, 0.0, "{report}");
}
