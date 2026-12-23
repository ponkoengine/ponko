//! A globe handing over to a flat map, its camera still in the middle of
//! the fade, allocates nothing per frame: the planet's update, the two
//! views, the flat terrain's detail from the flat camera and the
//! cross-fade's `ModelFade`, after a region of the planet was refreshed.
//! The count is the system's own, made on its thread, so another test
//! running meanwhile doesn't change it.
//!
//! Its own binary: it replaces the global allocator.
#![cfg(feature = "3d")]

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ponko::perf::CountingAllocator;
use ponko::planet::{GlobeCamera, Handover, LatLon, MapProjection, PatchSamples, Planet, PlanetDesc, PlanetPatch};
use ponko::prelude::*;
use ponko::render::ModelFade;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const RADIUS: f64 = 1_000_000.0;
const HOME: LatLon = LatLon::new(20.0, 30.0);

fn height(x: f32, z: f32) -> f32 {
    (x * 0.001).sin() * 200.0 + (z * 0.0013).cos() * 150.0
}

fn fill(region: &TerrainRegion, out: &mut [f32]) {
    let n = region.count();
    for (k, h) in out.iter_mut().enumerate() {
        let p = region.point(k % n, k / n);
        *h = height(p.x, p.y);
    }
}

/// What the game keeps from frame to frame.
struct Scene {
    planet: Planet,
    desc: PlanetDesc,
    terrain: LargeTerrain,
    handover: Handover,
    camera: GlobeCamera,
    quad: Entity,
}

thread_local! {
    /// The game's thread runs the setup and the system; the planet and the
    /// terrain aren't `Sync`, so they aren't resources.
    static SCENE: RefCell<Option<Scene>> = const { RefCell::new(None) };
}

/// One frame of the hand-over: both sides updated, the flat side's detail
/// from the flat camera, the cross-fade set by the blend.
fn hand_over(scene: &mut Scene, ctx: &mut Ctx, dt: f32) -> f32 {
    let origin = ctx.gfx.world_origin();
    scene.camera.update(&mut ctx.scene3d.camera, &scene.desc, origin, dt);
    let views = scene.handover.views(&scene.camera);
    scene.planet.update(ctx);
    let mut flat = ctx.scene3d.camera;
    views.flat.apply(&mut flat, origin);
    scene.terrain.update_for(ctx, &flat);
    if let Some(fade) = ctx.world.get_mut::<ModelFade>(scene.quad) {
        *fade = ModelFade::incoming(views.blend);
    }
    views.blend
}

fn each_frame(ctx: &mut Ctx) {
    SCENE.with_borrow_mut(|scene| {
        let scene = scene.as_mut().expect("the setup made the scene");
        let blend = hand_over(scene, ctx, 1.0 / 60.0);
        assert!(blend > 0.0 && blend < 1.0, "in the fade: {blend}");
    });
}

#[test]
fn a_hand_over_in_the_fade_allocates_nothing_per_frame() {
    let game = Game::new("t", 320, 240).headless_frames(true).system(each_frame);
    let (_world, report) = game.profile_headless_with(30, 120, |ctx| {
        let material = ctx.gfx.default_material();
        let desc = PlanetDesc::new(RADIUS).with_resolution(17).with_levels(8);
        let painted = Arc::new(AtomicBool::new(false));
        let paint = Arc::clone(&painted);
        let planet = Planet::new(desc, material, move |_: &PlanetPatch, out: &mut PatchSamples| {
            if paint.load(Ordering::Relaxed) {
                out.colors.fill(Color::rgb(0.8, 0.2, 0.1));
            }
        });
        let map = MapProjection::equirectangular(RADIUS, HOME, HOME.lat);
        let handover = Handover::new(&desc, map);
        let terrain_desc = LargeTerrainDesc::new(vec2(-100_000.0, -100_000.0), 200_000.0, 9);
        let terrain = LargeTerrain::new(terrain_desc, material, fill);
        // Half way down the fade: 2 % to 1 % of the radius.
        let camera = GlobeCamera::new(HOME, RADIUS * 0.015);
        let quad = ctx.world.spawn((ModelFade(0.0),));
        let mut scene = Scene {
            planet,
            desc,
            terrain,
            handover,
            camera,
            quad,
        };
        // Updates until both sides are loaded; how many patches swapped in.
        let settle = |scene: &mut Scene, ctx: &mut Ctx| {
            let mut swaps = 0;
            for _ in 0..60_000 {
                hand_over(scene, ctx, 0.0);
                swaps += scene.planet.stats().swaps;
                if scene.planet.is_settled() && scene.terrain.is_settled() {
                    return swaps;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            panic!("the scene didn't settle");
        };
        settle(&mut scene, ctx);
        // A region refreshed and swapped in before the frames are counted.
        painted.store(true, Ordering::Relaxed);
        scene
            .planet
            .refresh_region(LatLon::new(15.0, 25.0), LatLon::new(25.0, 35.0));
        assert!(settle(&mut scene, ctx) > 0, "the refresh swapped in");
        assert!(scene.planet.stats().drawn > 0 && scene.terrain.stats().drawn > 0);
        SCENE.set(Some(scene));
    });
    let system = report.system("each_frame").expect("the system ran");
    assert_eq!(system.allocs_per_frame, 0.0, "{report}");
}
