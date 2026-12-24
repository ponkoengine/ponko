//! Planets without a window: which patches the quadtree draws from orbit
//! and near the ground, what they keep in memory, moving the origin, heights
//! and picking, and the hand-over's cameras keeping a place on screen.
#![cfg(feature = "3d")]

use ponko::math::{DQuat, DVec3};
use ponko::planet::{
    GlobeCamera, GlobePose, Handover, LatLon, MapProjection, PatchSamples, Planet, PlanetDesc, PlanetPatch,
};
use ponko::prelude::*;

const RADIUS: f64 = 1_000_000.0;

/// Rolling ground with detail at a few scales, from the direction only.
fn height(d: DVec3) -> f32 {
    let mut h = 0.0;
    let (mut freq, mut amp) = (6.0, 4000.0);
    for k in 0..6 {
        let a = f64::from(k) * 1.7;
        h += (d.x * freq + a).sin() * (d.y * freq * 1.3 - a).cos() * (d.z * freq * 0.7 + a).sin() * amp;
        freq *= 2.1;
        amp *= 0.5;
    }
    h as f32
}

fn fill(patch: &PlanetPatch, out: &mut PatchSamples) {
    let n = patch.count();
    for j in 0..n {
        for i in 0..n {
            out.heights[j * n + i] = height(patch.direction(i, j));
        }
    }
}

fn desc() -> PlanetDesc {
    PlanetDesc::new(RADIUS)
        .with_resolution(17)
        .with_levels(10)
        .with_max_uploads(64)
        .with_max_loading(16)
        // Coarse colours: the counts below are about the ground's error.
        .with_max_point_spacing(16.0)
}

fn settle(planet: &mut Planet, ctx: &mut Ctx) {
    for _ in 0..60_000 {
        planet.update(ctx);
        if planet.is_settled() {
            return;
        }
        // Wait for the workers, at most a minute.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the planet didn't settle");
}

/// Puts the camera over `place` at `altitude`, looking down, with planes
/// that suit it.
fn look_down(ctx: &mut Ctx, planet: &PlanetDesc, place: LatLon, altitude: f64) {
    let mut camera = GlobeCamera::new(place, altitude);
    camera.update(&mut ctx.scene3d.camera, planet, ctx.gfx.world_origin(), 0.0);
}

/// The drawn patches cover each face once: their areas add up to the face
/// and none lies inside another.
fn assert_covers_once(planet: &Planet) {
    let patches: Vec<PlanetPatch> = planet.drawn_patches().collect();
    for face in 0..6 {
        let mine: Vec<_> = patches.iter().filter(|p| p.face() == face).collect();
        let area: f64 = mine.iter().map(|p| 0.25f64.powi(p.level() as i32)).sum();
        assert!((area - 1.0).abs() < 1e-12, "face {face}: {area}");
        for (k, a) in mine.iter().enumerate() {
            for b in &mine[k + 1..] {
                let (fine, coarse) = if a.level() >= b.level() { (a, b) } else { (b, a) };
                let shift = fine.level() - coarse.level();
                let (fx, fy) = fine.index();
                assert!(
                    (fx >> shift, fy >> shift) != coarse.index(),
                    "{:?} lies in {:?}",
                    fine.index(),
                    coarse.index()
                );
            }
        }
    }
}

#[test]
fn from_orbit_the_planet_is_coarse_and_whole() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut planet = Planet::new(desc(), material, fill);
        look_down(ctx, planet.desc(), LatLon::new(20.0, 30.0), RADIUS * 3.0);
        settle(&mut planet, ctx);
        assert_covers_once(&planet);
        let stats = planet.stats();
        assert!(stats.drawn >= 6, "{stats:?}");
        assert!(stats.finest_level <= 4, "{stats:?}");
        assert!(stats.gpu_bytes > 0 && stats.cpu_bytes > 0);
    });
}

#[test]
fn near_the_ground_the_patches_under_the_camera_are_finest() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut planet = Planet::new(desc(), material, fill);
        let place = LatLon::new(-12.0, 140.0);
        look_down(ctx, planet.desc(), place, 3_000.0);
        settle(&mut planet, ctx);
        assert_covers_once(&planet);
        let stats = planet.stats();
        assert_eq!(stats.finest_level, 9, "{stats:?}");
        // The finest patches are under the camera; over the horizon they
        // stay coarse.
        let under = planet.drawn_patches().max_by_key(PlanetPatch::level).unwrap();
        let middle = under.lat_lon(under.count() / 2, under.count() / 2);
        assert!(middle.distance_to(place, RADIUS) < 20_000.0, "{middle:?}");
        let far_side = planet
            .drawn_patches()
            .filter(|p| p.lat_lon(p.count() / 2, p.count() / 2).distance_to(place, RADIUS) > RADIUS * 2.0)
            .map(|p| p.level())
            .max()
            .unwrap();
        assert!(far_side <= 1, "{far_side}");
        // Loaded patches stay about a thousand, not the 1.5 million of
        // the finest level.
        assert!(stats.loaded < 1500, "{stats:?}");
    });
}

#[test]
fn memory_stays_bounded_while_flying_round_the_planet() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut planet = Planet::new(desc(), material, fill);
        let mut most = 0;
        for step in 0..12 {
            let place = LatLon::new(10.0 * (f64::from(step) * 0.7).sin(), f64::from(step) * 30.0 - 180.0);
            look_down(ctx, planet.desc(), place, 5_000.0);
            settle(&mut planet, ctx);
            most = most.max(planet.stats().loaded);
        }
        let stats = planet.stats();
        assert!(most < 1500, "{most} loaded at most");
        assert!(stats.builds > 300, "{stats:?}");
        assert!(stats.mean_build_ms > 0.0);
    });
}

#[test]
fn heights_and_picks_come_from_the_finest_loaded_patch() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut planet = Planet::new(desc(), material, fill);
        assert_eq!(planet.height_at(LatLon::new(0.0, 0.0)), None, "nothing loaded yet");
        let place = LatLon::new(33.0, -71.0);
        look_down(ctx, planet.desc(), place, 2_000.0);
        settle(&mut planet, ctx);
        let h = planet.height_at(place).unwrap();
        let exact = height(place.direction());
        // The finest patches' points are under 200 m apart here.
        assert!((h - exact).abs() < 60.0, "{h} vs {exact}");
        // A ray straight down from above the place hits it.
        let above = planet.desc().point(place, 50_000.0);
        let hit = planet.pick(above, -place.direction()).unwrap();
        assert!(hit.distance_to(place, RADIUS) < 1e-3, "{hit:?}");
        // A slanted ray lands on the ground, not on sea level.
        let from = planet.desc().point(LatLon::new(33.0, -71.2), 9_000.0);
        let to = planet.desc().point(place, f64::from(h));
        let hit = planet.pick(from, (to - from).normalize()).unwrap();
        assert!(
            hit.distance_to(place, RADIUS) < 100.0,
            "{}",
            hit.distance_to(place, RADIUS)
        );
        // Under the middle of the screen: what the camera looks at.
        let center = ctx.scene3d.camera.viewport() * 0.5;
        let picked = planet.pick_screen(ctx, center).unwrap();
        assert!(picked.distance_to(place, RADIUS) < 5.0, "{picked:?}");
    });
}

#[test]
fn patches_follow_the_engine_origin_exactly() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let desc = desc().with_center(DVec3::new(0.0, -RADIUS, 0.0));
        let mut planet = Planet::new(desc, material, fill);
        look_down(ctx, &desc, LatLon::new(90.0, 0.0), 10_000.0);
        settle(&mut planet, ctx);
        let builds = planet.stats().builds;
        let before: Vec<(Entity, Vec3)> = ctx
            .world
            .query::<(Entity, &ponko::d3::Transform, &Model)>()
            .iter()
            .map(|(e, t, _)| (e, t.position))
            .collect();
        // An odd shift that f32 positions far from zero can't follow exactly.
        let shift = vec3(3.3, 6_123_456.7, -1.1);
        ponko::origin::shift(ctx, shift);
        planet.update(ctx);
        assert_eq!(planet.stats().builds, builds, "nothing rebuilt");
        let origin = ctx.gfx.world_origin().position();
        for (entity, was) in before {
            let now = ctx.world.get::<ponko::d3::Transform>(entity).unwrap().position;
            // Placed from f64: the old place (as exact as f32 kept it) less
            // the shift, within f32 rounding of the new numbers.
            let expected = was.as_dvec3() - origin;
            let ulp = (now.abs().max_element().max(1.0) * f32::EPSILON) as f64;
            assert!(
                (now.as_dvec3() - expected).abs().max_element() < 2.0 * ulp + 0.5,
                "{now} vs {expected}"
            );
        }
    });
}

#[test]
fn clearing_frees_every_patch_and_the_air() {
    Game::new("t", 640, 360).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut planet = Planet::new(desc(), material, fill);
        planet.set_atmosphere(ctx, Some(ponko::planet::PlanetAtmosphere::default()));
        look_down(ctx, planet.desc(), LatLon::new(0.0, 0.0), RADIUS);
        settle(&mut planet, ctx);
        assert!(ctx.world.query::<&Model>().iter().count() > 6);
        planet.clear(ctx);
        assert_eq!(ctx.world.query::<&Model>().iter().count(), 0);
        assert_eq!(planet.stats().loaded, 0);
    });
}

#[test]
fn a_bad_description_is_refused() {
    Game::new("t", 64, 64).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        for bad in [
            PlanetDesc::new(0.0),
            PlanetDesc::new(RADIUS).with_resolution(20),
            PlanetDesc::new(RADIUS).with_levels(0),
            PlanetDesc::new(RADIUS).with_levels(25),
            PlanetDesc::new(RADIUS).with_max_screen_error(0.0),
            PlanetDesc::new(RADIUS).with_max_point_spacing(-1.0),
            PlanetDesc::new(RADIUS).with_center(DVec3::NAN),
        ] {
            let err = Planet::try_new(bad, material, |_, _| {}).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Invalid, "{bad:?}");
        }
    });
}

#[test]
#[should_panic(expected = "a patch's resolution is one more than a power of two")]
fn new_names_a_bad_resolution() {
    Game::new("t", 64, 64).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let _ = Planet::new(PlanetDesc::new(RADIUS).with_resolution(10), material, |_, _| {});
    });
}

// ---- The hand-over ----------------------------------------------------------

const EARTH: f64 = 6_371_000.0;

/// Where `point` shows through a camera at `pose`, `fov_y` radians tall,
/// on a `width` × `height` screen: f64 all the way.
fn project(pose: &GlobePose, point: DVec3, fov_y: f64, width: f64, height: f64) -> (f64, f64) {
    let local = pose.rotation.inverse() * (point - pose.position);
    let slope = (fov_y * 0.5).tan();
    let x = local.x / -local.z / (slope * width / height);
    let y = local.y / -local.z / slope;
    ((x + 1.0) * 0.5 * width, (1.0 - y) * 0.5 * height)
}

/// How far apart (pixels) a place `offset` metres east and north of the
/// camera's target shows on the globe and on the map, for a camera at
/// `altitude` with `heading` and `tilt`, through `handover`'s flat camera
/// or, with `naive`, a flat camera moved over without the projection's
/// turn and scale.
fn drift(handover: &Handover, target: LatLon, altitude: f64, heading: f64, tilt: f64, naive: bool) -> f64 {
    let earth = PlanetDesc::new(EARTH);
    let mut camera = GlobeCamera::new(target, altitude);
    camera.heading = heading;
    camera.tilt = tilt;
    let views = handover.views(&camera);
    let flat = if naive {
        // East to +X, north to -Z, up to +Y, without the map's convergence.
        let [e, n, u] = target.east_north_up();
        let turn = ponko::math::DMat3::from_cols(DVec3::X, DVec3::NEG_Z, DVec3::Y)
            * ponko::math::DMat3::from_cols(e, n, u).transpose();
        let at = earth.point(target, 0.0);
        GlobePose {
            position: handover.flat_point(target, 0.0) + turn * (views.globe.position - at),
            rotation: DQuat::from_mat3(&turn) * views.globe.rotation,
        }
    } else {
        views.flat
    };
    let fov = 60f64.to_radians();
    let mut worst: f64 = 0.0;
    for (east, north) in [(4000.0, 0.0), (0.0, 4000.0), (-3000.0, 2500.0), (2500.0, -3500.0)] {
        // The place `east`, `north` metres from the target on the ground.
        let [e, n, _] = target.east_north_up();
        let dir = (target.direction() * EARTH + e * east + n * north).normalize();
        let place = LatLon::from_direction(dir);
        let (gx, gy) = project(&views.globe, earth.point(place, 0.0), fov, 1280.0, 720.0);
        let (fx, fy) = project(&flat, handover.flat_point(place, 0.0), fov, 1280.0, 720.0);
        worst = worst.max((gx - fx).hypot(gy - fy));
    }
    worst
}

#[test]
fn the_handover_keeps_places_near_the_anchor_within_a_pixel() {
    let earth = PlanetDesc::new(EARTH);
    let map = MapProjection::lambert_conformal_conic(EARTH, LatLon::new(52.0, 10.0), 35.0, 65.0);
    let handover = Handover::new(&earth, map).with_flat_origin(DVec3::new(500.0, 0.0, 250.0));
    // Far from the central meridian, where the meridians lean by degrees.
    let target = LatLon::new(41.0, 31.0);
    for (heading, tilt) in [(0.0, 0.0), (40.0, 30.0), (200.0, 55.0)] {
        let good = drift(&handover, target, 30_000.0, heading, tilt, false);
        assert!(good < 1.0, "heading {heading} tilt {tilt}: {good} px");
        // The negative control: the same camera moved over without the
        // map's convergence lands the places tens of pixels away.
        let naive = drift(&handover, target, 30_000.0, heading, tilt, true);
        assert!(naive > 20.0, "heading {heading} tilt {tilt}: {naive} px");
    }
}

#[test]
fn the_handover_works_for_an_equirectangular_map_up_to_its_shear() {
    let earth = PlanetDesc::new(EARTH);
    // True to scale at the standard parallel only: near it, the camera
    // keeps the place; 10 degrees off, the map's shear shows.
    let map = MapProjection::equirectangular(EARTH, LatLon::new(45.0, 0.0), 45.0);
    let handover = Handover::new(&earth, map);
    let near = drift(&handover, LatLon::new(45.2, 3.0), 30_000.0, 0.0, 0.0, false);
    assert!(near < 1.0, "{near}");
    let off = drift(&handover, LatLon::new(55.0, 3.0), 30_000.0, 0.0, 0.0, false);
    assert!(off > near, "{off} {near}");
}

#[test]
fn zooming_down_through_the_fade_keeps_the_target_in_the_middle_of_both_views() {
    let earth = PlanetDesc::new(EARTH);
    let map = MapProjection::lambert_conformal_conic(EARTH, LatLon::new(52.0, 10.0), 35.0, 65.0);
    let handover = Handover::new(&earth, map).with_fade(200_000.0, 50_000.0);
    let target = LatLon::new(48.1, 11.6);
    let mut camera = GlobeCamera::new(target, 2.0e7);
    let mut last = 0.0;
    while camera.distance > 10_000.0 {
        camera.zoom(1.0);
        let views = handover.views(&camera);
        assert!(views.blend >= last, "the blend only grows on the way down");
        last = views.blend;
        for (pose, at) in [
            (views.globe, earth.point(target, 0.0)),
            (views.flat, handover.flat_point(target, 0.0)),
        ] {
            let (x, y) = project(&pose, at, 1.0, 1280.0, 720.0);
            assert!((x - 640.0).abs() < 1e-3 && (y - 360.0).abs() < 1e-3, "{x} {y}");
        }
    }
    assert_eq!(last, 1.0);
}

// ---- Refreshing a region ------------------------------------------------------

/// Ground a game can dig into: [`height`] with craters, each a direction,
/// an angular radius in radians and a depth.
#[derive(Clone, Default)]
struct Diggable {
    craters: std::sync::Arc<std::sync::RwLock<Vec<(DVec3, f64, f32)>>>,
}

impl Diggable {
    fn height(&self, d: DVec3) -> f32 {
        let mut h = height(d);
        for &(at, radius, depth) in self.craters.read().unwrap().iter() {
            let angle = at.angle_between(d);
            if angle < radius {
                h -= depth * (1.0 - angle / radius) as f32;
            }
        }
        h
    }

    fn dig(&self, at: LatLon, radius: f64, depth: f32) {
        self.craters
            .write()
            .unwrap()
            .push((at.direction(), radius / RADIUS, depth));
    }

    fn planet(&self, ctx: &mut Ctx, desc: PlanetDesc) -> Planet {
        let ground = self.clone();
        Planet::new(
            desc,
            ctx.gfx.default_material(),
            move |patch: &PlanetPatch, out: &mut PatchSamples| {
                let n = patch.count();
                for j in 0..n {
                    for i in 0..n {
                        out.heights[j * n + i] = ground.height(patch.direction(i, j));
                    }
                }
            },
        )
    }
}

/// The largest difference between the heights the planet answers at its
/// drawn patches' points (every 4th) and `ground`'s there.
fn worst_drawn_difference(planet: &Planet, ground: &Diggable) -> f32 {
    let mut worst = 0.0f32;
    for patch in planet.drawn_patches() {
        let n = patch.count();
        for j in (1..n - 1).step_by(4) {
            for i in (1..n - 1).step_by(4) {
                let drawn = planet.height_at(patch.lat_lon(i, j)).unwrap();
                worst = worst.max((drawn - ground.height(patch.direction(i, j))).abs());
            }
        }
    }
    worst
}

/// The box `metres` round `place`, in degrees.
fn around(place: LatLon, metres: f64) -> (LatLon, LatLon) {
    let lat = (metres / RADIUS).to_degrees();
    let lon = lat / place.lat.to_radians().cos();
    (
        LatLon::new(place.lat - lat, place.lon - lon),
        LatLon::new(place.lat + lat, place.lon + lon),
    )
}

#[test]
fn a_refresh_rebuilds_the_patches_that_read_its_region_and_swaps_them_in_together() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let mut planet = ground.planet(ctx, desc());
        let place = LatLon::new(-12.0, 140.0);
        look_down(ctx, planet.desc(), place, 3_000.0);
        settle(&mut planet, ctx);
        let outside = [
            LatLon::new(-12.0, 140.05),
            LatLon::new(-12.04, 140.0),
            LatLon::new(-11.0, 141.0),
        ];
        let before: Vec<Option<f32>> = outside.iter().map(|&p| planet.height_at(p)).collect();
        let old = planet.height_at(place).unwrap();
        let stats = planet.stats();

        ground.dig(place, 500.0, 300.0);
        let (min, max) = around(place, 500.0);
        planet.refresh_region(min, max);
        // The old patches draw until the new ones swap in, all in one update.
        assert_eq!(planet.height_at(place), Some(old));
        assert!(!planet.is_settled());
        let mut swaps = Vec::new();
        for _ in 0..60_000 {
            planet.update(ctx);
            let now = planet.stats();
            if now.swaps > 0 {
                swaps.push(now.swaps);
            } else if swaps.is_empty() {
                assert_eq!(planet.height_at(place), Some(old), "old until the swap");
            }
            assert_eq!(now.frees, 0);
            if planet.is_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(planet.is_settled());
        let after = planet.stats();
        assert_eq!(after.refreshing, 0);
        let rebuilt = after.builds - stats.builds;
        assert_eq!(swaps, vec![rebuilt as u32], "every patch swapped in together");
        assert!(
            rebuilt > 0 && rebuilt < stats.loaded as u64 / 10,
            "{rebuilt} of {} loaded patches rebuilt",
            stats.loaded
        );
        // Between points ~190 m apart, the crater's tip is cut off a little.
        let new = planet.height_at(place).unwrap();
        assert!(new < old - 200.0, "{old} dug to {new}");
        let worst = worst_drawn_difference(&planet, &ground);
        assert!(worst < 0.05, "the drawn patches have the new ground: {worst}");
        let after: Vec<Option<f32>> = outside.iter().map(|&p| planet.height_at(p)).collect();
        assert_eq!(after, before, "the ground outside the region stays");
        assert_covers_once(&planet);
    });
}

#[test]
fn a_small_refresh_rebuilds_only_the_patches_with_points_inside_it() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let desc = desc();
        let mut planet = ground.planet(ctx, desc);
        let place = LatLon::new(-12.0, 140.0);
        look_down(ctx, &desc, place, 3_000.0);
        settle(&mut planet, ctx);
        // A point of a finest patch, one step in from two edges: a point of
        // no coarser level (theirs are every other one of the level below).
        let finest = planet.drawn_patches().max_by_key(PlanetPatch::level).unwrap();
        assert_eq!(finest.level(), desc.levels - 1);
        let at = finest.lat_lon(2, 2);
        let builds = planet.stats().builds;
        let small = (
            LatLon::new(at.lat - 1e-7, at.lon - 1e-7),
            LatLon::new(at.lat + 1e-7, at.lon + 1e-7),
        );
        planet.refresh_region(small.0, small.1);
        settle(&mut planet, ctx);
        let rebuilt = planet.stats().builds - builds;
        // That patch, and the neighbours whose ring of border points
        // reaches it: none of the levels above.
        assert!((1..=4).contains(&rebuilt), "{rebuilt}");
        // Negative control: the same place with a box as wide as a
        // level-4 patch reaches the coarse levels too.
        let builds = planet.stats().builds;
        let (min, max) = around(at, desc.spacing(4) * 2.0);
        planet.refresh_region(min, max);
        settle(&mut planet, ctx);
        let rebuilt = planet.stats().builds - builds;
        assert!(rebuilt > u64::from(desc.levels), "{rebuilt}");
        // Nothing loaded there: nothing rebuilt.
        let builds = planet.stats().builds;
        let far = LatLon::new(70.0, -40.0);
        let (min, max) = around(far, 10.0);
        planet.refresh_region(min, max);
        assert!(planet.is_settled(), "no patch reads it: nothing to do");
        settle(&mut planet, ctx);
        assert_eq!(planet.stats().builds, builds);
    });
}

#[test]
fn a_refresh_while_patches_load_ends_with_the_newest_data() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let desc = desc().with_max_uploads(2);
        let mut planet = ground.planet(ctx, desc);
        let place = LatLon::new(30.0, -20.0);
        look_down(ctx, &desc, place, 5_000.0);
        // Dig and refresh every few updates while the first patches still
        // load, and while the refreshed ones still build: the whole planet,
        // across the antimeridian.
        for k in 0..12 {
            for _ in 0..3 {
                planet.update(ctx);
            }
            ground.dig(LatLon::new(30.0, -20.0 + f64::from(k) * 0.01), 2_000.0, 50.0);
            planet.refresh_region(LatLon::new(-90.0, 10.0), LatLon::new(90.0, 9.0));
        }
        settle(&mut planet, ctx);
        assert_eq!(planet.stats().refreshing, 0);
        assert_covers_once(&planet);
        let worst = worst_drawn_difference(&planet, &ground);
        assert!(worst < 0.05, "the drawn patches have the newest ground: {worst}");
        // Negative control: the ground as it was before the last crater.
        let older = Diggable::default();
        for &c in &ground.craters.read().unwrap()[..11] {
            older.craters.write().unwrap().push(c);
        }
        assert!(worst_drawn_difference(&planet, &older) > 10.0);
    });
}
