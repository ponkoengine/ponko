//! A procedural planet the size of the Earth, seen from orbit, that hands
//! over to a flat map up close. The globe is a `Planet` (noise heights,
//! coloured by height and latitude, city lights on its night side, a glint
//! on its seas and a rim of air); the flat map is a `LargeTerrain` 400 km
//! across over the same ground, laid out by a Lambert conformal conic
//! projection. A `GlobeCamera` spins and zooms; between 120 km and 40 km up
//! the `Handover` cross-fades from the globe to the map, the place in the
//! middle of the screen staying put.
//!
//!   `cargo run --release --example planet --features 3d`
//!
//! Drag to spin the globe, right-drag to turn and tilt, scroll to zoom,
//! click to fly to a place, Space to zoom down to the map and back by
//! itself. `SHOT=prefix` saves `prefix-orbit.png`, `prefix-fade.png` and
//! `prefix-flat.png` on the way down and quits.
//!
//! `BENCH=1` holds the camera still in orbit, then in the middle of the
//! fade, then over the map, for `BENCH_FRAMES` frames each (default 600),
//! and prints each one's frame times, the planet's memory and patch build
//! times, and quits.

use ponko::camera::RenderLayers;
use ponko::math::{DVec2, DVec3};
use ponko::planet::{
    GlobeCamera, Handover, LatLon, MapProjection, PatchSamples, Planet, PlanetAtmosphere, PlanetDesc, PlanetLook,
    PlanetPatch, planet_material,
};
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData, ModelFade, RenderTarget, TargetCamera};
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};

const RADIUS: f64 = 6_371_000.0;
/// The region the flat map covers, and its width.
const HOME: LatLon = LatLon::new(46.0, 9.0);
const MAP: f32 = 400_000.0;
const GLOBE: RenderLayers = RenderLayers::layer(1);
const FLAT: RenderLayers = RenderLayers::layer(2);
const FADE: RenderLayers = RenderLayers::layer(3);

// ---- The ground: the same function on both sides ------------------------------

fn hash(i: i64, j: i64, k: i64) -> f64 {
    let h = (i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263) ^ k.wrapping_mul(1_440_662_683)) as u64;
    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h >> 11) & 0xFF_FFFF) as f64 / f64::from(1u32 << 24)
}

/// Smooth value noise in 3D, 0 to 1.
fn noise(p: DVec3) -> f64 {
    let f = p.floor();
    let (i, j, k) = (f.x as i64, f.y as i64, f.z as i64);
    let t = p - f;
    let s = t * t * (DVec3::splat(3.0) - 2.0 * t);
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let mut layer = [0.0; 2];
    for (dz, out) in layer.iter_mut().enumerate() {
        let k = k + dz as i64;
        let a = lerp(hash(i, j, k), hash(i + 1, j, k), s.x);
        let b = lerp(hash(i, j + 1, k), hash(i + 1, j + 1, k), s.x);
        *out = lerp(a, b, s.y);
    }
    lerp(layer[0], layer[1], s.z)
}

/// What the ground is at a direction from the centre: height (sea level
/// 0, seas flat), colour, night lights and water.
struct Ground {
    height: f32,
    color: Color,
    night: f32,
    water: f32,
}

/// 0 below `edge`, 1 above it, going over from one to the other within
/// `soft` either side.
fn above(edge: f64, soft: f64, x: f64) -> f32 {
    let t = ((x - edge) / (2.0 * soft) + 0.5).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// `spacing` is how far apart the points are that ask, as an angle in
/// radians. What is finer than that is left out, and a coast, a snow line or
/// the edge of a desert goes over about one of them: a point that is all sea
/// beside one that is all land would draw the coast in steps.
fn ground(dir: DVec3, spacing: f64) -> Ground {
    // Continents: a few broad octaves; mountains: ridged detail on land.
    let mut land = 0.0;
    let (mut scale, mut amp) = (1.6, 1.0);
    for _ in 0..15 {
        // An octave fades out where its waves come down to two points.
        if scale * spacing >= 0.5 {
            break;
        }
        land += (noise(dir * scale + 37.0) - 0.5) * amp * (2.0 - 4.0 * scale * spacing).clamp(0.0, 1.0);
        scale *= 2.0;
        amp *= 0.5;
    }
    let coast = land + 0.08;
    let mut detail = 0.0;
    let (mut scale, mut amp) = (40.0, 1.0);
    for _ in 0..10 {
        // What an octave comes to on average stands in for a faded one.
        let seen = (2.0 - 4.0 * scale * spacing).clamp(0.0, 1.0);
        let n = if seen > 0.0 {
            1.0 - (noise(dir * scale - 5.0) - 0.5).abs() * 2.0
        } else {
            0.0
        };
        detail += (0.62 + (n * n - 0.62) * seen) * amp;
        scale *= 2.03;
        amp *= 0.5;
    }
    let lat = dir.y.asin().to_degrees().abs();
    // How far each border spreads: a little by itself, and a point at least.
    let wide = 1.5 * spacing;
    let dry = above(0.0, wide.max(0.00003), coast);
    let inland = (coast * 8.0).clamp(0.0, 1.0);
    // Lowlands, with ranges of mountains standing in them.
    let range = f64::from(above(
        0.56,
        0.12,
        noise(dir * 5.0 + 21.0) * 0.7 + noise(dir * 13.0 - 9.0) * 0.3,
    ));
    let height = (inland * 150.0 + detail * inland * (180.0 + 2300.0 * range)) as f32;
    let degrees = wide.to_degrees();

    // The sea: lighter where it is shallow, ice at the poles.
    let shallow = 1.0 - (-coast * 6.0).clamp(0.0, 1.0) as f32;
    let ice = above(78.0, degrees.max(0.5), lat);
    let sea = Color::rgb(0.02 + 0.04 * shallow, 0.08 + 0.12 * shallow, 0.22 + 0.15 * shallow)
        .lerp(Color::rgb(0.9, 0.93, 0.97), ice);

    // The land, one ground over the other.
    let up = f64::from(height);
    let soft = 60.0 + spacing * 60_000.0;
    let cold = above(55.0, degrees.max(3.0), lat);
    let desert = (1.0 - above(9.0, degrees.max(2.0), (lat - 24.0).abs())) * above(0.45, 0.04, noise(dir * 6.0 + 3.0));
    let rock = above(1800.0, soft * 3.0, up);
    let beach = 1.0 - above(0.0009, wide.max(0.0003), coast);
    let snow_line = 2600.0 - (lat - 40.0).max(0.0) * 40.0;
    let snow = above(snow_line, soft * 2.0, up).max(above(70.0, degrees.max(1.0), lat));
    let color = Color::rgb(0.25, 0.42, 0.18)
        .lerp(Color::rgb(0.22, 0.32, 0.2), cold)
        .lerp(Color::rgb(0.42, 0.38, 0.34), rock)
        .lerp(Color::rgb(0.78, 0.62, 0.4), desert)
        .lerp(Color::rgb(0.76, 0.7, 0.52), beach)
        .lerp(Color::rgb(0.92, 0.94, 0.97), snow);
    // Towns: clusters on low land, fewer in deserts and the cold.
    let town = noise(dir * 900.0 + 7.0) * noise(dir * 90.0 - 2.0);
    let settled = dry * (1.0 - snow) * (1.0 - desert) * (1.0 - above(1200.0, soft, up));
    Ground {
        height,
        color: sea.lerp(color, dry),
        night: ((town - 0.42) * 8.0).clamp(0.0, 1.0) as f32 * settled,
        water: (1.0 - dry) * (1.0 - ice),
    }
}

fn fill_patch(patch: &PlanetPatch, out: &mut PatchSamples) {
    let n = patch.count();
    let spacing = patch
        .direction(n / 2, n / 2)
        .distance(patch.direction(n / 2 + 1, n / 2));
    for k in 0..n * n {
        let g = ground(patch.direction(k % n, k / n), spacing);
        out.heights[k] = g.height;
        out.colors[k] = g.color;
        out.night[k] = g.night;
        out.water[k] = g.water;
    }
}

// ---- The scene -----------------------------------------------------------------

/// The two scenes, the camera and the cross-fade's picture.
struct World {
    planet: Planet,
    terrain: LargeTerrain,
    handover: Handover,
    globe: GlobeCamera,
    /// The flat side drawn here during the fade, and shown in front of the
    /// globe on a quad in its material, dithered in by a `ModelFade`.
    fade_target: RenderTarget,
    fade_quad: Entity,
    /// Space: zooming down (true) or up by itself.
    auto: Option<bool>,
    /// Where the left button went down: a click if it comes up there.
    press: Option<Vec2>,
}

fn setup(ctx: &mut Ctx) -> World {
    ctx.gfx.set_camera_relative(true);
    // The planet stands HOME upright, the flat map lying on top of it.
    let desc = PlanetDesc::new(RADIUS)
        .with_rotation(PlanetDesc::upright_at(HOME))
        .with_center(DVec3::new(0.0, -RADIUS, 0.0))
        .with_levels(15)
        // The coasts are drawn by the points' colours: from orbit they want
        // more of them than the ground's shape does.
        .with_max_point_spacing(5.0)
        .with_max_loading(16);
    let look = planet_material(ctx, PlanetLook::default());
    let mut planet = Planet::new(desc, look, fill_patch);
    planet.set_layers(ctx, GLOBE);
    planet.set_atmosphere(ctx, Some(PlanetAtmosphere::default()));

    let projection = MapProjection::lambert_conformal_conic(RADIUS, HOME, HOME.lat - 3.0, HOME.lat + 3.0);
    let handover = Handover::new(&desc, projection.clone()).with_fade(120_000.0, 40_000.0);
    let levels = LargeTerrainDesc::levels_for(MAP, 65, 25.0);
    let flat = LargeTerrainDesc::new(vec2(-MAP / 2.0, -MAP / 2.0), MAP, levels)
        .with_max_loading(16)
        .with_shadows(false);
    let ground_material = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::WHITE).with_roughness(0.9));
    let (heights, colors) = (projection.clone(), projection);
    let place = |projection: &MapProjection, x: f32, z: f32| {
        projection.to_geo(DVec2::new(f64::from(x), -f64::from(z))).direction()
    };
    let mut terrain = LargeTerrain::new(flat, ground_material, move |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        let spacing = f64::from(region.spacing()) / RADIUS;
        for (k, h) in out.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            *h = ground(place(&heights, p.x, p.y), spacing).height;
        }
    })
    .with_colors(256, move |region: &TerrainRegion, out: &mut [u8]| {
        let n = region.count();
        let spacing = f64::from(region.spacing()) / RADIUS;
        for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            let c = ground(place(&colors, p.x, p.y), spacing).color;
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
            *pixel = [byte(c.r), byte(c.g), byte(c.b), 255];
        }
    });
    terrain.set_layers(ctx, FLAT);

    // The fade: the flat map drawn into a target, shown on a quad in front
    // of the globe camera. A `ModelFade` draws the share of its pixels the
    // blend says: no material update per frame.
    let size = ctx.window_size().as_uvec2().max(UVec2::ONE);
    let fade_target = ctx.gfx.create_render_target(size.x, size.y);
    let fade_desc = MaterialDesc::color(Color::BLACK)
        .with_emissive(Color::WHITE)
        .with_emissive_map(Some(fade_target.texture()))
        .with_unlit(true);
    let fade_material = ctx.gfx.create_material(fade_desc);
    let quad = MeshData {
        positions: vec![
            vec3(-1.0, -1.0, 0.0),
            vec3(1.0, -1.0, 0.0),
            vec3(1.0, 1.0, 0.0),
            vec3(-1.0, 1.0, 0.0),
        ],
        normals: vec![Vec3::Z; 4],
        uvs: vec![vec2(0.0, 1.0), vec2(1.0, 1.0), vec2(1.0, 0.0), vec2(0.0, 0.0)],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..MeshData::default()
    };
    let quad_mesh = ctx.gfx.create_mesh(&quad, fade_material);
    let fade_quad = ctx.world.spawn((
        ponko::d3::Transform::default(),
        Model::new(quad_mesh),
        FADE,
        ponko::render::ShadowMesh(None),
        ModelFade(0.0),
    ));

    let mut globe = GlobeCamera::new(HOME, 2.2e7);
    globe.min_distance = 2_000.0;
    globe.max_distance = 6.0e7;
    globe.heading = 0.0;
    // The sun over the afternoon side: HOME lit, the terminator in view.
    ctx.scene3d.lighting.sun_direction = -desc.to_world(LatLon::new(8.0, 60.0).direction()).as_vec3();
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.post.bloom = 0.04;
    World {
        planet,
        terrain,
        handover,
        globe,
        fade_target,
        fade_quad,
        auto: None,
        press: None,
    }
}

/// Space and black, or a day sky with haze: whichever side the main camera
/// shows.
fn set_sky(ctx: &mut Ctx, space: bool) {
    let sky = &mut ctx.scene3d.sky;
    sky.atmosphere = !space;
    sky.fog_density = if space { 0.0 } else { 0.000_004 };
    sky.fog_height = 3000.0;
    sky.fog_falloff = 3000.0;
    if space {
        ctx.gfx.clear(Color::BLACK);
        sky.sky_color = Color::BLACK;
        sky.ground_color = Color::BLACK;
        sky.equator_color = Some(Color::BLACK);
        sky.stars = 1.0;
    } else {
        sky.stars = 0.0;
    }
}

fn frame(world: &mut World, ctx: &mut Ctx) {
    let desc = *world.planet.desc();
    if !ctx.ui.wants_pointer() {
        world.globe.mouse_controls(&ctx.input, &ctx.scene3d.camera, &desc);
        let mouse = ctx.input.mouse_pos();
        if ctx.input.mouse_pressed(MouseButton::Left) {
            world.press = Some(mouse);
        }
        if ctx.input.mouse_released(MouseButton::Left)
            && world.press.take().is_some_and(|at| at.distance(mouse) < 4.0)
            && let Some(place) = pick(world, ctx, mouse)
        {
            world.globe.target = place;
        }
    }
    if ctx.input.key_pressed(Key::Space) {
        world.auto = Some(world.globe.distance > 100_000.0);
    }
    if let Some(down) = world.auto {
        world.globe.zoom(if down { 0.03 } else { -0.03 });
        // Each way ends at its own end: it starts farther out than the way up stops.
        let arrived = if down {
            world.globe.distance <= 8_000.0
        } else {
            world.globe.distance >= 2.0e7
        };
        if arrived {
            world.auto = None;
        }
    }
    // The ground's height under the target, from whichever side has it.
    if let Some(h) = world.planet.height_at(world.globe.target) {
        world.globe.target_height = f64::from(h);
    }
    let dt = ctx.time.frame_dt();
    let origin = ctx.gfx.world_origin();
    let mut camera = ctx.scene3d.camera;
    world.globe.update(&mut camera, &desc, origin, dt);
    let views = world.handover.views(&world.globe);
    show(world, ctx, camera, views.blend, &views);
    // Under the hand-over the globe isn't drawn: it keeps what it has
    // rather than loading ever finer patches.
    if views.blend < 1.0 {
        world.planet.update(ctx);
    }
    // During the fade the target camera draws the map: its detail follows
    // that camera, so nothing changes when it takes over.
    if views.blend > 0.0 && views.blend < 1.0 {
        let mut flat = ctx.scene3d.camera;
        views.flat.apply(&mut flat, ctx.gfx.world_origin());
        world.terrain.update_for(ctx, &flat);
    } else {
        world.terrain.update(ctx);
    }
}

/// The place under the mouse: on the globe, or on the flat map's ground
/// when the main camera shows it.
fn pick(world: &World, ctx: &Ctx, mouse: Vec2) -> Option<LatLon> {
    if ctx.scene3d.camera.layers == FLAT {
        let (from, dir) = ctx.scene3d.camera.screen_ray(mouse);
        let level = world.globe.target_height as f32;
        if dir.y >= 0.0 {
            return None;
        }
        let ground = from + dir * ((level - from.y) / dir.y);
        let absolute = ctx.gfx.world_origin().to_absolute(ground);
        return Some(world.handover.flat_place(absolute).0);
    }
    world.planet.pick_screen(ctx, mouse)
}

/// Points the main camera (and, in the fade, the target camera) at the
/// globe and the flat map as the blend says.
fn show(
    world: &mut World,
    ctx: &mut Ctx,
    globe_camera: ponko::d3::Camera,
    blend: f32,
    views: &ponko::planet::HandoverViews,
) {
    let origin = ctx.gfx.world_origin();
    let mut flat_camera = globe_camera;
    views.flat.apply(&mut flat_camera, origin);
    flat_camera.far = flat_camera.far.min(600_000.0);
    ctx.scene3d.passes.target_cameras.clear();
    if blend >= 1.0 {
        ctx.scene3d.camera = flat_camera;
        ctx.scene3d.camera.layers = FLAT;
        set_sky(ctx, false);
        return;
    }
    ctx.scene3d.camera = globe_camera;
    ctx.scene3d.camera.layers = GLOBE;
    set_sky(ctx, true);
    if blend <= 0.0 {
        return;
    }
    // The flat map in the target, in front of the globe by the blend.
    flat_camera.layers = FLAT;
    ctx.scene3d
        .passes
        .target_cameras
        .push(TargetCamera::new(flat_camera, world.fade_target));
    ctx.scene3d.camera.layers = RenderLayers(GLOBE.0 | FADE.0);
    let cam = ctx.scene3d.camera;
    let depth = cam.near * 2.0;
    let half_h = depth * (cam.fov_y * 0.5).tan();
    let half_w = half_h * cam.viewport().x / cam.viewport().y.max(1.0);
    if let Some(t) = ctx.world.get_mut::<ponko::d3::Transform>(world.fade_quad) {
        t.position = cam.position + cam.forward() * depth;
        t.rotation = cam.rotation;
        t.scale = vec3(half_w, half_h, 1.0);
    }
    if let Some(fade) = ctx.world.get_mut::<ModelFade>(world.fade_quad) {
        *fade = ModelFade::incoming(blend);
    }
}

// ---- Benchmark and screenshots -------------------------------------------------

fn percentile(sorted: &[f32], p: f32) -> f32 {
    sorted[((sorted.len() - 1) as f32 * p).round() as usize]
}

struct Stage {
    name: &'static str,
    distance: f64,
}

const STAGES: [Stage; 3] = [
    Stage {
        name: "orbit",
        distance: 2.0e7,
    },
    Stage {
        name: "fade",
        distance: 80_000.0,
    },
    Stage {
        name: "flat",
        distance: 20_000.0,
    },
];

fn main() {
    let bench = std::env::var("BENCH").is_ok();
    let per_stage: u64 = std::env::var("BENCH_FRAMES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(600);
    let shot = std::env::var("SHOT").ok();
    let mut world: Option<World> = None;
    let mut times: Vec<f32> = Vec::new();
    let mut last: Option<ponko::perf::Instant> = None;
    let mut stage = 0usize;
    let mut stage_start = 0u64;
    Game::new("Ponko: planet", 1280, 720)
        .vsync(!bench)
        .system(move |ctx: &mut Ctx| {
            if ctx.input.key_pressed(Key::Escape) {
                ctx.quit();
            }
            let world = world.get_or_insert_with(|| setup(ctx));
            let scripted = bench || shot.is_some();
            if scripted && stage < STAGES.len() {
                world.globe.distance = STAGES[stage].distance;
                world.globe.tilt = if stage == 0 { 0.0 } else { 35.0 };
                world.globe.snap();
            }
            frame(world, ctx);
            if !scripted {
                return;
            }
            if stage >= STAGES.len() {
                // A frame after the last stage, so its screenshot is saved.
                ctx.quit();
                return;
            }
            let frame_no = ctx.time.frame();
            // Each stage first waits for everything to load, then counts.
            let settled = world.planet.is_settled() && world.terrain.is_settled();
            if frame_no - stage_start < 30 || (!settled && frame_no - stage_start < 3000) {
                last = None;
                return;
            }
            let now = ponko::perf::Instant::now();
            if let Some(then) = last {
                times.push((now - then).as_secs_f32() * 1000.0);
            }
            last = Some(now);
            let done = if bench { times.len() as u64 >= per_stage } else { true };
            if !done {
                return;
            }
            let name = STAGES[stage].name;
            if let Some(prefix) = &shot {
                ctx.gfx.save_screenshot(format!("{prefix}-{name}.png"));
            }
            if bench {
                times.sort_by(f32::total_cmp);
                let p = world.planet.stats();
                let t = world.terrain.stats();
                let mb = |b: u64| b as f64 / f64::from(1u32 << 20);
                println!(
                    "{name}: frame ms p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}; altitude {:.0} m",
                    percentile(&times, 0.5),
                    percentile(&times, 0.95),
                    percentile(&times, 0.99),
                    times.last().copied().unwrap_or(0.0),
                    world.globe.altitude(world.planet.desc())
                );
                println!(
                    "  planet: {} patches loaded, {} drawn, finest level {}, CPU {:.1} MB, GPU {:.1} MB, update {:.3} ms, {} builds, {:.2} ms per patch build",
                    p.loaded,
                    p.drawn,
                    p.finest_level,
                    mb(p.cpu_bytes),
                    mb(p.gpu_bytes),
                    p.update_ms,
                    p.builds,
                    p.mean_build_ms
                );
                println!(
                    "  flat map: {} tiles loaded, {} drawn, CPU {:.1} MB, GPU {:.1} MB, update {:.3} ms",
                    t.loaded,
                    t.drawn,
                    mb(t.cpu_bytes),
                    mb(t.gpu_bytes),
                    t.update_ms
                );
                println!("  {:?}", ctx.perf.render_stats());
            }
            times.clear();
            stage += 1;
            stage_start = frame_no;
        })
        .run();
}
