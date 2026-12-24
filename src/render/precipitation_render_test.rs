//! Rain and snow round the camera (`SceneSettings::precipitation`), drawn
//! through a game's own frame with the offscreen renderer over a black
//! flat sky: particles show where it falls and nowhere without it, a cover
//! grid keeps them out from under it, fog tints them, night dims them, and
//! a camera 1,000 km out sees what one at zero does. Skips without a GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::ctx::Ctx;
use crate::prelude::*;
use crate::render::{Precipitation, PrecipitationCover, PrecipitationMap, Weather};
use crate::three::Camera3D;

const SIZE: (u32, u32) = (96, 64);

/// The frame with `setup` applied to a dark scene looking along -Z from
/// 2 m up, its precipitation (if any) falling at its full intensity.
fn frame(setup: impl FnOnce(&mut Ctx)) -> Option<Image> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.post.bloom = 0.0;
    ctx.gfx.clear_color = Color::BLACK;
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(0.0, 2.0, 0.0);
    camera.far = 500.0;
    camera.look_at(vec3(0.0, 2.0, -10.0));
    ctx.scene3d.camera = camera;
    setup(&mut ctx);
    if let Some(p) = ctx.scene3d.precipitation.clone() {
        let p = p.with_fade(0.0);
        ctx.scene3d.weather.advance(Some(&p), 1.0 / 60.0);
    }
    ctx.render_frame();
    let path = std::env::temp_dir().join(format!(
        "ponko-precipitation-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let image = Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    };
    keep_image(&image);
    Some(image)
}

/// Big bright flakes, easy to see in a small frame.
fn snow() -> Precipitation {
    Precipitation::snow()
        .with_size(vec2(0.08, 0.08))
        .with_color(Color::WHITE)
}

/// Whether a pixel shows a particle over the black sky.
fn lit(p: [u8; 4]) -> bool {
    p[0].max(p[1]).max(p[2]) > 24
}

fn all(image: &Image) -> f32 {
    image.fraction(0..SIZE.0, 0..SIZE.1, lit)
}

/// The mean colour of the lit pixels.
fn mean_lit(image: &Image) -> [f32; 3] {
    let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let p = image.pixel(x, y);
            if lit(p) {
                for c in 0..3 {
                    sum[c] += f32::from(p[c]);
                }
                n += 1.0;
            }
        }
    }
    sum.map(|s| s / n.max(1.0))
}

#[test]
fn snow_falls_round_the_camera_and_nothing_without_it() {
    let Some(falling) = frame(|ctx| ctx.scene3d.precipitation = Some(snow())) else {
        return;
    };
    let shown = all(&falling);
    assert!(shown > 0.03, "flakes cover part of the frame: {shown}");
    // Spread over the whole view, not in one place.
    let left = falling.fraction(0..SIZE.0 / 2, 0..SIZE.1, lit);
    let right = falling.fraction(SIZE.0 / 2..SIZE.0, 0..SIZE.1, lit);
    assert!(left > 0.01 && right > 0.01, "both halves: {left} {right}");
    // The negative controls: no precipitation, and precipitation at zero
    // intensity, draw nothing at all.
    let none = frame(|_| {}).unwrap();
    assert_eq!(all(&none), 0.0, "nothing falls without precipitation");
    let calm = frame(|ctx| ctx.scene3d.precipitation = Some(snow().with_intensity(0.0))).unwrap();
    assert_eq!(all(&calm), 0.0, "nothing falls at zero intensity");
    // Half the intensity, about half the flakes.
    let half = all(&frame(|ctx| ctx.scene3d.precipitation = Some(snow().with_intensity(0.5))).unwrap());
    assert!(
        half > shown * 0.3 && half < shown * 0.8,
        "half the intensity: {half} of {shown}"
    );
}

#[test]
fn rain_shows_and_nothing_without_it() {
    let rain = || {
        Precipitation::rain()
            .with_color(Color::rgba(1.0, 1.0, 1.0, 0.9))
            .with_size(vec2(0.03, 0.8))
    };
    let Some(still) = frame(|ctx| ctx.scene3d.precipitation = Some(rain())) else {
        return;
    };
    assert!(all(&still) > 0.01, "rain shows: {}", all(&still));
    assert_eq!(all(&frame(|_| {}).unwrap()), 0.0, "the control: no rain, nothing");
}

#[test]
fn a_cover_keeps_the_particles_out_from_under_it() {
    // Covered everywhere left of x = 0, 100 m up: the left half of the
    // view has no flakes, the right half keeps them.
    let covered = |ctx: &mut Ctx| {
        let (columns, rows) = (40u32, 40u32);
        let heights: Vec<f32> = (0..rows)
            .flat_map(|_| (0..columns).map(|x| if x < columns / 2 { 100.0 } else { f32::NEG_INFINITY }))
            .collect();
        let cover = PrecipitationCover::new(vec2(-40.0, -40.0), 2.0, columns, heights);
        ctx.scene3d.precipitation = Some(snow().with_cover(cover));
    };
    let Some(image) = frame(covered) else { return };
    // Away from the middle (flakes near x = 0 straddle it).
    let left = image.fraction(0..SIZE.0 / 2 - 8, 0..SIZE.1, lit);
    let right = image.fraction(SIZE.0 / 2 + 8..SIZE.0, 0..SIZE.1, lit);
    assert!(right > 0.02, "uncovered side keeps its flakes: {right}");
    assert!(left < right * 0.05, "covered side is clear: {left} vs {right}");
    // The control: the same grid with nothing overhead covers nothing.
    let open = frame(|ctx| {
        let cover = PrecipitationCover::new(vec2(-40.0, -40.0), 2.0, 40, vec![f32::NEG_INFINITY; 1600]);
        ctx.scene3d.precipitation = Some(snow().with_cover(cover));
    })
    .unwrap();
    let open_left = open.fraction(0..SIZE.0 / 2 - 8, 0..SIZE.1, lit);
    assert!(open_left > 0.02, "an open grid covers nothing: {open_left}");
    // A ceiling below the camera: nothing falls where it can be seen above it.
    let low = frame(|ctx| ctx.scene3d.precipitation = Some(snow().with_top(-20.0))).unwrap();
    assert_eq!(all(&low), 0.0, "nothing falls from above the top");
}

#[test]
fn fog_tints_and_night_dims_the_flakes() {
    let Some(clear) = frame(|ctx| ctx.scene3d.precipitation = Some(snow())) else {
        return;
    };
    let [r, g, _] = mean_lit(&clear);
    assert!((r - g).abs() < r * 0.25, "white flakes under white light: {r} {g}");
    // Red distance fog from 1 m: the flakes take its colour.
    let fogged = frame(|ctx| {
        ctx.scene3d.precipitation = Some(snow());
        ctx.scene3d.sky.fog_color = Color::rgb(1.0, 0.0, 0.0);
        ctx.scene3d.sky.fog_start = 0.5;
        ctx.scene3d.sky.fog_end = 1.5;
    })
    .unwrap();
    let [fr, fg, _] = mean_lit(&fogged);
    assert!(fr > fg * 3.0, "fogged flakes are red: {fr} {fg}");
    // At night (no sun, a dim sky) they are darker than by day.
    let night = frame(|ctx| {
        ctx.scene3d.precipitation = Some(snow());
        ctx.scene3d.lighting.sun_intensity = 0.0;
        ctx.scene3d.lighting.ambient_intensity = 0.05;
    })
    .unwrap();
    let day: f32 = mean_lit(&clear).iter().sum::<f32>() * all(&clear);
    let dark: f32 = mean_lit(&night).iter().sum::<f32>() * all(&night);
    assert!(dark < day * 0.6, "night dims the snow: {dark} vs {day}");
}

#[test]
fn a_camera_far_from_the_origin_sees_what_one_at_zero_does() {
    let Some(home) = frame(|ctx| ctx.scene3d.precipitation = Some(snow())) else {
        return;
    };
    // 300 km out, a whole number of the field's 32 m boxes away: the same
    // particles round the camera as at zero, so the same picture, with
    // camera-relative rendering and without it (the CPU wraps in f64).
    let far = |relative: bool| {
        frame(|ctx| {
            ctx.scene3d.precipitation = Some(snow());
            ctx.gfx.set_camera_relative(relative);
            let mut camera = ctx.scene3d.camera;
            camera.position = vec3(300_000.0, 2.0, -150_016.0);
            camera.look_at(camera.position + vec3(0.0, 0.0, -10.0));
            ctx.scene3d.camera = camera;
        })
        .unwrap()
    };
    let differs = |a: &Image, b: &Image| {
        let mut n = 0;
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let (p, q) = (a.pixel(x, y), b.pixel(x, y));
                n += usize::from((0..3).any(|c| p[c].abs_diff(q[c]) > 40));
            }
        }
        n as f32 / (SIZE.0 * SIZE.1) as f32
    };
    assert!(all(&home) > 0.03);
    for relative in [true, false] {
        let out = far(relative);
        let d = differs(&home, &out);
        assert!(
            d < 0.02,
            "camera-relative {relative}: {d} of the pixels differ from the frame at zero"
        );
    }
    // The negative control: a camera half a box over sees other particles.
    let other = frame(|ctx| {
        ctx.scene3d.precipitation = Some(snow());
        ctx.scene3d.camera.position.x += 16.0;
    })
    .unwrap();
    assert!(differs(&home, &other) > 0.03, "another place, another picture");
}

/// Allocations of whole drawn frames on the game's thread, after a warm-up,
/// with the camera moving, turning and climbing (from drops round it to the
/// distant layer and back) and the wind changing every frame, through the
/// main view, a window view and a target camera: rain with a cover grid
/// and a map against the same scene and views without it. The graphics
/// library's own allocations are in both; what precipitation adds must be
/// nothing.
#[test]
fn falling_rain_allocates_nothing_per_frame() {
    use crate::perf::GpuTiming;
    use crate::render::{FrameStatus, MaterialDesc, MeshData, Model};
    use crate::time::FrameTiming;
    let per_frame = |rain: bool| -> Option<(f64, usize, usize)> {
        let mut ctx = offscreen_ctx(SIZE)?;
        if let Some(r) = ctx.gfx.renderer.as_mut() {
            r.gpu_timing_pinned = false;
        }
        ctx.perf.set_gpu_timing(GpuTiming::Off);
        let material = ctx.gfx.create_material(MaterialDesc::default().with_weathering(1.0));
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        // A window view and a target camera, both drawing every frame.
        ctx.scene3d.camera.rect = crate::camera::Viewport::split(2, 0);
        let mut second = ctx.scene3d.camera;
        second.rect = crate::camera::Viewport::split(2, 1);
        second.position = vec3(40.0, 2.0, 0.0);
        ctx.scene3d.views.push(crate::d3::View::new(second));
        let target = ctx.gfx.create_render_target(32, 32);
        let mut seen = ctx.scene3d.camera;
        seen.rect = crate::camera::Viewport::FULL;
        seen.position = vec3(-40.0, 2.0, 0.0);
        ctx.scene3d
            .passes
            .target_cameras
            .push(crate::render::TargetCamera::new(seen, target));
        // In front of the camera all along, so both runs draw the 3D frame.
        let shown = ctx
            .world
            .spawn((crate::d3::Transform::at(vec3(0.0, 0.0, -5.0)), Model::new(cube)));
        // And one in front of the window view: it draws its frame in both runs.
        let shown_too = ctx
            .world
            .spawn((crate::d3::Transform::at(vec3(40.0, 2.0, -5.0)), Model::new(cube)));
        if rain {
            let cover = PrecipitationCover::new(vec2(-10.0, -10.0), 1.0, 20, vec![f32::NEG_INFINITY; 400]);
            let map = PrecipitationMap::new(vec2(-500.0, -500.0), 50.0, 21, vec![0.7; 441]);
            ctx.scene3d.precipitation = Some(
                Precipitation::rain()
                    .with_cover(cover)
                    .with_map(map)
                    .with_fade(0.5)
                    // Soaked at once: the steady state, where the frame
                    // uniforms' weather no longer changes every frame.
                    .with_build_up(0.0)
                    .with_intensity(1.0),
            );
        }
        let mut n = 0u32;
        let mut frame = |ctx: &mut Ctx| {
            n += 1;
            ctx.begin_frame(FrameTiming {
                dt: 1.0 / 60.0,
                seconds: 1.0 / 60.0,
                fixed_steps: 0,
                alpha: 0.0,
                game: 1.0 / 60.0,
            });
            let t = n as f32 / 60.0;
            let height = 2.0 + 200.0 * (t * 0.7).sin().max(0.0);
            ctx.scene3d.camera.position = vec3(t.sin() * 30.0, height, t * 5.0);
            ctx.scene3d.views[0].camera.position.z = t * 3.0;
            if let Some(at) = ctx.world.get_mut::<crate::d3::Transform>(shown_too) {
                at.position.z = t * 3.0 - 5.0;
            }
            ctx.scene3d.passes.target_cameras[0].camera.position.z = -t * 3.0;
            ctx.scene3d.camera.rotation = Quat::from_rotation_y(t * 3.0);
            let ahead = ctx.scene3d.camera.position + ctx.scene3d.camera.forward() * 5.0;
            if let Some(at) = ctx.world.get_mut::<crate::d3::Transform>(shown) {
                at.position = ahead;
            }
            if let Some(p) = &mut ctx.scene3d.precipitation {
                p.wind = vec2(t.cos() * 4.0, 1.0);
            }
            crate::systems::update_particles(ctx);
            assert_eq!(ctx.render_frame(), FrameStatus::Offscreen);
            let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
            let _ = renderer.texture_for_test(0).0.poll(wgpu::PollType::wait_indefinitely());
            ctx.gfx.discard_draws();
            ctx.input.end_frame();
        };
        // Wet ground is smooth: reflections would be drawn only in the rain.
        ctx.scene3d.post.ssr = 0.0;
        for _ in 0..60 {
            frame(&mut ctx);
        }
        assert!(!rain || ctx.scene3d.weather.intensity > 0.0, "it rains");
        let ((), [all, entered, own]) = crate::three::test_alloc::count_marked_allocations(|| {
            for _ in 0..120 {
                frame(&mut ctx);
            }
        });
        Some((all as f64 / 120.0, entered, own))
    };
    let Some((with, entered, own)) = per_frame(true) else {
        return;
    };
    let (without, _, _) = per_frame(false).unwrap();
    eprintln!(
        "allocations per drawn frame: {with:.2} with rain, {without:.2} without; the pass's own: {own} in {entered} calls"
    );
    // The pass itself (its uniforms, the cover grid, the map's window)
    // allocates nothing; the frame's other work is the same with or
    // without rain, but for wgpu's own work for each view's draw: staging
    // the uniform's write and recording the draw (measured: 7 a frame for
    // the three views here, about 2 per view).
    // The main view, the window view and the target camera, every frame.
    assert!(entered >= 360, "the pass ran for every view every frame: {entered}");
    assert_eq!(own, 0, "the pass allocates nothing per frame");
    assert!(
        with <= without + 3.0 * 3.0,
        "rain adds allocations: {with:.2} vs {without:.2} per frame"
    );
}

/// The window split into the main view (left) and a window view (right),
/// with a target camera too, each looking along -Z from its own place.
struct Views {
    ctx: Ctx,
    target: crate::render::RenderTarget,
}

/// The window's size: two square halves.
const VIEWS: (u32, u32) = (128, 64);
/// The render target's side.
const TARGET: u32 = 64;

impl Views {
    /// The views, the target camera's made by `target` from its camera.
    fn new(target: impl FnOnce(Camera3D, crate::render::RenderTarget) -> crate::render::TargetCamera) -> Option<Self> {
        let mut ctx = offscreen_ctx(VIEWS)?;
        ctx.scene3d.sky.atmosphere = false;
        ctx.scene3d.lighting.shadows = false;
        ctx.scene3d.post.bloom = 0.0;
        ctx.gfx.clear_color = Color::BLACK;
        let camera = |x: f32, rect| {
            let mut camera = ctx.scene3d.camera;
            camera.position = vec3(x, 2.0, 0.0);
            camera.far = 500.0;
            camera.look_at(vec3(x, 2.0, -10.0));
            camera.rect = rect;
            camera
        };
        let (main, second) = (
            camera(0.0, crate::camera::Viewport::split(2, 0)),
            camera(100.0, crate::camera::Viewport::split(2, 1)),
        );
        let seen_by_target = camera(-100.0, crate::camera::Viewport::FULL);
        ctx.scene3d.camera = main;
        ctx.scene3d.views.push(crate::d3::View::new(second));
        let render_target = ctx.gfx.create_render_target(TARGET, TARGET);
        let camera = target(seen_by_target, render_target);
        ctx.scene3d.passes.target_cameras.push(camera);
        Some(Self {
            ctx,
            target: render_target,
        })
    }

    /// Draws a frame of `p` (at its full intensity), and returns the
    /// window and the render target (its linear HDR light clamped and
    /// encoded as sRGB).
    fn frame(&mut self, p: Option<Precipitation>) -> (Image, Image) {
        self.ctx.scene3d.precipitation = p.map(|p| p.with_fade(0.0));
        if let Some(p) = &self.ctx.scene3d.precipitation {
            self.ctx.scene3d.weather.advance(Some(p), 1.0 / 60.0);
        }
        let path = std::env::temp_dir().join(format!(
            "ponko-precipitation-views-{}-{:?}.png",
            std::process::id(),
            std::thread::current().id()
        ));
        self.ctx.gfx.queue_screenshot(path.clone(), 0, None);
        assert_eq!(self.ctx.render_frame(), crate::render::FrameStatus::Offscreen);
        let shot = image::open(&path).expect("the frame was captured").to_rgba8();
        let _ = std::fs::remove_file(&path);
        let window = Image {
            width: shot.width(),
            height: shot.height(),
            rgba: shot.into_raw(),
        };
        keep_image(&window);
        let renderer = self.ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
        let bytes = renderer
            .read_texture(self.target.texture().id)
            .expect("the render target");
        let encode = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        let rgba = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .flat_map(|p| {
                let c = |i: usize| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32();
                [encode(c(0)), encode(c(1)), encode(c(2)), 255]
            })
            .collect();
        let target = Image {
            width: TARGET,
            height: TARGET,
            rgba,
        };
        keep_image(&target);
        (window, target)
    }
}

/// The lit share of the window's left (main) and right (window view)
/// halves, and of the render target.
fn shares((window, target): &(Image, Image)) -> [f32; 3] {
    let half = VIEWS.0 / 2;
    [
        window.fraction(0..half, 0..VIEWS.1, lit),
        window.fraction(half..VIEWS.0, 0..VIEWS.1, lit),
        target.fraction(0..TARGET, 0..TARGET, lit),
    ]
}

#[test]
fn a_window_view_and_a_target_camera_each_see_snow_round_their_own_camera() {
    let Some(mut views) = Views::new(crate::render::TargetCamera::new) else {
        return;
    };
    let [main, view, target] = shares(&views.frame(Some(snow())));
    assert!(main > 0.03, "the main view: {main}");
    assert!(view > 0.03, "the window view: {view}");
    assert!(target > 0.03, "the target camera: {target}");
    // The negative control: nothing falls, nothing is drawn anywhere.
    let none = shares(&views.frame(None));
    assert_eq!(none, [0.0; 3], "no precipitation");
    // Each draws round its own camera: with a cover over the main camera
    // alone, the main view is clear and the others aren't.
    let cover = PrecipitationCover::new(vec2(-20.0, -20.0), 40.0, 1, vec![100.0]);
    let [main, view, target] = shares(&views.frame(Some(snow().with_cover(cover))));
    assert_eq!(main, 0.0, "covered round the main camera");
    assert!(view > 0.03 && target > 0.03, "the others aren't: {view} {target}");
    // And with a map that is dry only where the target camera is.
    let map = PrecipitationMap::new(vec2(-150.0, -50.0), 50.0, 6, {
        let row = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        row.repeat(3)
    });
    let [main, view, target] = shares(&views.frame(Some(snow().with_map(map))));
    assert!(main > 0.03 && view > 0.03, "where it falls: {main} {view}");
    assert_eq!(target, 0.0, "the target camera is where the map is dry");
}

#[test]
fn a_target_camera_without_particles_draws_no_precipitation() {
    let Some(mut views) =
        Views::new(|camera, target| crate::render::TargetCamera::new(camera, target).with_particles(false))
    else {
        return;
    };
    let [main, _, target] = shares(&views.frame(Some(snow())));
    assert!(main > 0.03, "the main view still has it: {main}");
    assert_eq!(target, 0.0, "a camera that draws no particles draws no snow");
}

#[test]
fn the_map_thins_the_snow_out_where_it_is_dry() {
    // Dry for x < -4 m, snowing for x > 4 m, points 8 m apart (the camera
    // at x = 0 looks along -Z: the left of the view is dry).
    let half_dry = |ctx: &mut Ctx| {
        let row = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let map = PrecipitationMap::new(vec2(-28.0, -28.0), 8.0, 8, row.repeat(8));
        ctx.scene3d.precipitation = Some(snow().with_map(map));
    };
    let Some(image) = frame(half_dry) else { return };
    let left = image.fraction(0..SIZE.0 / 2 - 8, 0..SIZE.1, lit);
    let right = image.fraction(SIZE.0 / 2 + 8..SIZE.0, 0..SIZE.1, lit);
    assert!(right > 0.02, "where it snows: {right}");
    assert!(left < right * 0.25, "where the map is dry: {left} vs {right}");
    // The control: the same map all at 1 falls everywhere, and one at 0.5
    // about half as thick.
    let everywhere = frame(|ctx| {
        let map = PrecipitationMap::new(vec2(-28.0, -28.0), 8.0, 8, vec![1.0; 64]);
        ctx.scene3d.precipitation = Some(snow().with_map(map));
    })
    .unwrap();
    let full = all(&everywhere);
    assert!(everywhere.fraction(0..SIZE.0 / 2 - 8, 0..SIZE.1, lit) > 0.02);
    let half = all(&frame(|ctx| {
        let map = PrecipitationMap::new(vec2(-28.0, -28.0), 8.0, 8, vec![0.5; 64]);
        ctx.scene3d.precipitation = Some(snow().with_map(map));
    })
    .unwrap());
    assert!(
        half > full * 0.3 && half < full * 0.8,
        "half the amount: {half} of {full}"
    );
}

/// A camera `height` metres up, looking down at 45 degrees, under rain
/// from a cloud base 400 m up.
fn from_above(height: f32, rain: Precipitation) -> Option<Image> {
    frame(move |ctx| {
        let mut camera = ctx.scene3d.camera;
        camera.position = vec3(0.0, height, 0.0);
        camera.far = 20_000.0;
        camera.look_at(vec3(0.0, 0.0, -height));
        ctx.scene3d.camera = camera;
        ctx.scene3d.precipitation = Some(rain.with_top(400.0));
    })
}

#[test]
fn a_high_camera_sees_the_rain_below_it_as_distant_streaks() {
    let rain = || {
        Precipitation::rain()
            .with_color(Color::rgba(1.0, 1.0, 1.0, 0.9))
            .with_size(vec2(0.03, 0.8))
    };
    let Some(high) = from_above(1200.0, rain()) else { return };
    // Faint at this size (most are thinner than a pixel), but there.
    let streaks = all(&high);
    assert!(streaks > 0.004, "streaks below a camera 1.2 km up: {streaks}");
    // The negative control: without the distant layer, a camera that high
    // sees nothing (the drops round it are gone, and it is above the cloud
    // base anyway).
    let none = from_above(1200.0, rain().with_distant_radius(0.0)).unwrap();
    assert_eq!(all(&none), 0.0, "no distant layer, nothing");
    // And near the ground the drops round the camera show (more of the
    // frame), not the distant layer: it isn't drawn there at all.
    let low = frame(|ctx| ctx.scene3d.precipitation = Some(rain())).unwrap();
    let low_no_distant = frame(|ctx| ctx.scene3d.precipitation = Some(rain().with_distant_radius(0.0))).unwrap();
    assert!(all(&low) > 0.01);
    assert_eq!(
        all(&low),
        all(&low_no_distant),
        "the distant layer isn't drawn near the ground"
    );
}

/// The mean of `image`'s pixels in `x` (all rows), as linear-ish 0 to 255
/// sRGB values.
fn mean(image: &Image, x: std::ops::Range<u32>) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let n = (x.end - x.start) * image.height;
    for y in 0..image.height {
        for x in x.clone() {
            let p = image.pixel(x, y);
            for c in 0..3 {
                sum[c] += f32::from(p[c]);
            }
        }
    }
    sum.map(|s| s / n as f32)
}

fn brightness(c: [f32; 3]) -> f32 {
    (c[0] + c[1] + c[2]) / 3.0
}

/// What the ground is drawn as: an ordinary model, the same mesh in an
/// instance batch, or a terrain tile.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ground {
    Model,
    Batch,
    Terrain,
}

/// A frame looking straight down at a flat brown ground of `kind` filling
/// the view (or, `wall`, straight at a brown wall), its material's
/// `weathering` set, under `weather` (no particles: only what lies).
fn surface(
    kind: Ground,
    wall: bool,
    weathering: f32,
    weather: Weather,
    map: Option<PrecipitationMap>,
) -> Option<Image> {
    surface_of(Color::rgb(0.35, 0.22, 0.12), kind, wall, weathering, weather, map)
}

/// [`surface`] of a ground or wall of `brown`.
fn surface_of(
    brown: Color,
    kind: Ground,
    wall: bool,
    weathering: f32,
    weather: Weather,
    map: Option<PrecipitationMap>,
) -> Option<Image> {
    use crate::render::{InstanceBatchOptions, MaterialDesc, MeshData, Model};
    frame(move |ctx| {
        // Low, from the side: no sun glint off wet ground in the view.
        ctx.scene3d.lighting.sun_direction = vec3(1.0, 0.5, 0.2).normalize();
        let mut camera = ctx.scene3d.camera;
        if wall {
            camera.position = vec3(0.0, 0.0, 6.0);
            camera.look_at(Vec3::ZERO);
        } else {
            camera.position = vec3(0.0, 6.0, 0.001);
            camera.look_at(Vec3::ZERO);
        }
        ctx.scene3d.camera = camera;
        let desc = MaterialDesc::color(brown)
            .with_roughness(0.9)
            .with_weathering(weathering);
        let ground = if wall {
            // A plane stood up, facing the camera.
            Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
        } else {
            Mat4::IDENTITY
        };
        match kind {
            Ground::Model | Ground::Batch => {
                let material = ctx.gfx.create_material(desc);
                let mesh = ctx.gfx.create_mesh(&MeshData::plane(40.0), material);
                if kind == Ground::Model {
                    let (_, rotation, _) = ground.to_scale_rotation_translation();
                    ctx.world.spawn((
                        crate::d3::Transform {
                            rotation,
                            ..Default::default()
                        },
                        Model::new(mesh),
                    ));
                } else {
                    let _ = ctx
                        .gfx
                        .create_instance_batch(mesh, &[ground], InstanceBatchOptions::default());
                }
            }
            Ground::Terrain => {
                use crate::terrain::{TerrainMaterialDesc, TextureKind};
                let c = brown.to_rgba8();
                let layers = ctx.gfx.create_texture_array(1, 1, &[&c], TextureKind::Color);
                let weights = ctx
                    .gfx
                    .create_texture_array(1, 1, &[&[255, 0, 0, 0]], TextureKind::Data);
                let desc = TerrainMaterialDesc::new(layers, weights, vec2(-20.0, -20.0), vec2(40.0, 40.0))
                    .with_roughness(0.9)
                    .with_weathering(weathering);
                let material = ctx.gfx.create_terrain_material(&desc);
                let tile = ctx.gfx.create_terrain_tile(&[0.0; 4], 40.0, material);
                ctx.world
                    .spawn((crate::d3::Transform::at(vec3(-20.0, 0.0, -20.0)), tile));
            }
        }
        ctx.scene3d.weather = weather;
        if map.is_some() {
            // The map's amounts, without particles (nothing falls now).
            ctx.scene3d.precipitation = Some(Precipitation::snow().with_intensity(0.0).with_map(map));
        }
    })
}

fn snowy(cover: f32) -> Weather {
    let mut w = Weather::default();
    w.snow_cover = cover;
    w
}

fn wet() -> Weather {
    let mut w = Weather::default();
    w.wetness = 1.0;
    w
}

#[test]
fn snow_settles_on_upward_faces_of_models_batches_and_terrain() {
    for kind in [Ground::Model, Ground::Batch, Ground::Terrain] {
        let Some(dry) = surface(kind, false, 1.0, Weather::default(), None) else {
            return;
        };
        let dry = brightness(mean(&dry, 0..SIZE.0));
        let snowed = brightness(mean(&surface(kind, false, 1.0, snowy(1.0), None).unwrap(), 0..SIZE.0));
        assert!(dry > 10.0, "{kind:?}: the ground shows: {dry}");
        assert!(snowed > dry * 1.8, "{kind:?}: snow lies on it: {snowed} vs {dry}");
        // The negative control: the same snow on a material without
        // weathering changes nothing.
        let plain = brightness(mean(&surface(kind, false, 0.0, snowy(1.0), None).unwrap(), 0..SIZE.0));
        assert!(
            (plain - dry).abs() < 1.0,
            "{kind:?}: no weathering, no snow: {plain} vs {dry}"
        );
    }
    // A wall doesn't hold snow.
    let wall = brightness(mean(
        &surface(Ground::Model, true, 1.0, snowy(1.0), None).unwrap(),
        0..SIZE.0,
    ));
    let bare = brightness(mean(
        &surface(Ground::Model, true, 1.0, Weather::default(), None).unwrap(),
        0..SIZE.0,
    ));
    assert!(
        (wall - bare).abs() < bare * 0.05 + 1.0,
        "a wall stays bare: {wall} vs {bare}"
    );
    // Thin snow lies in patches: some of the ground white, some not.
    let thin = surface(Ground::Model, false, 1.0, snowy(0.45), None).unwrap();
    let white = thin.fraction(0..SIZE.0, 0..SIZE.1, |p| p[2] > 150);
    assert!(white > 0.1 && white < 0.9, "patches of thin snow: {white}");
}

#[test]
fn wet_ground_darkens_and_the_map_keeps_the_weather_where_it_falls() {
    // Light sand: its light is mostly diffuse, which wetting darkens (on a
    // dark ground the sky's reflection off the wet film can outweigh it).
    let sand = Color::rgb(0.75, 0.65, 0.5);
    let Some(dry_sand) = surface_of(sand, Ground::Model, false, 1.0, Weather::default(), None) else {
        return;
    };
    let dry_level = brightness(mean(&dry_sand, 0..SIZE.0));
    let wet_level = brightness(mean(
        &surface_of(sand, Ground::Model, false, 1.0, wet(), None).unwrap(),
        0..SIZE.0,
    ));
    assert!(
        wet_level < dry_level * 0.85,
        "wet ground is darker: {wet_level} vs {dry_level}"
    );
    let plain = brightness(mean(
        &surface_of(sand, Ground::Model, false, 0.0, wet(), None).unwrap(),
        0..SIZE.0,
    ));
    assert!((plain - dry_level).abs() < 1.0, "the control: no weathering: {plain}");
    let dry = surface(Ground::Model, false, 1.0, Weather::default(), None).unwrap();
    // Snow lies only where the map says it falls: for x < 0, which is the
    // right of the view (the camera looks down with +Z up the frame).
    let map = PrecipitationMap::new(
        vec2(-7.0, -7.0),
        2.0,
        8,
        [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0].repeat(8),
    );
    let half = surface(Ground::Model, false, 1.0, snowy(1.0), Some(map)).unwrap();
    let (left, right) = (
        brightness(mean(&half, 0..SIZE.0 / 2 - 12)),
        brightness(mean(&half, SIZE.0 / 2 + 12..SIZE.0)),
    );
    let dry_left = brightness(mean(&dry, 0..SIZE.0 / 2 - 12));
    assert!(
        (left - dry_left).abs() < 2.0,
        "no snow where the map is dry: {left} vs {dry_left}"
    );
    assert!(right > dry_left * 1.8, "snow where it falls: {right}");
}

/// Rain with its roof and wet ground, and snow lying in patches, 200 km and
/// 1,000 km out.
#[test]
fn rain_and_snow_with_a_roof_and_their_ground_look_the_same_far_out() {
    use crate::render::{MaterialDesc, MeshData, Model};
    // A whole number of rain's 36 m boxes, of snow's 32 m ones and of the
    // ground pattern's 1,024 m.
    const STEP: f32 = 9_216.0;
    let scene = |kind: Precipitation, at: Vec3, relative: bool| {
        frame(|ctx| {
            ctx.gfx.set_camera_relative(relative);
            ctx.scene3d.lighting.sun_direction = vec3(1.0, 0.5, 0.2).normalize();
            let mut camera = ctx.scene3d.camera;
            camera.position = at + vec3(0.0, 2.0, 0.0);
            camera.look_at(at + vec3(0.0, 1.0, -10.0));
            ctx.scene3d.camera = camera;
            let brown = MaterialDesc::color(Color::rgb(0.35, 0.22, 0.12)).with_weathering(1.0);
            let material = ctx.gfx.create_material(brown);
            let ground = ctx.gfx.create_mesh(&MeshData::plane(60.0), material);
            ctx.world.spawn((crate::d3::Transform::at(at), Model::new(ground)));
            // A roof over the left half of the view.
            let roof = PrecipitationCover::new(vec2(at.x - 20.0, at.z - 20.0), 0.5, 40, vec![6.0; 40 * 40]);
            ctx.scene3d.weather.wetness = 0.7;
            ctx.scene3d.weather.snow_cover = f32::from(u8::from(kind.kind == snow().kind)) * 0.45;
            ctx.scene3d.precipitation = Some(kind.with_cover(roof));
        })
    };
    let differs = |a: &Image, b: &Image| {
        let mut n = 0;
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let (p, q) = (a.pixel(x, y), b.pixel(x, y));
                n += usize::from((0..3).any(|c| p[c].abs_diff(q[c]) > 24));
            }
        }
        n as f32 / (SIZE.0 * SIZE.1) as f32
    };
    let rain = Precipitation::rain()
        .with_size(vec2(0.06, 0.5))
        .with_wind(vec2(3.0, 1.0))
        .with_color(Color::WHITE);
    for kind in [rain, snow()] {
        let Some(home) = scene(kind.clone(), Vec3::ZERO, true) else {
            return;
        };
        // It falls right of the roof's edge, and not under it.
        let sky = |x| home.fraction(x, 0..SIZE.1 / 3, lit);
        let (dry, falls) = (sky(0..SIZE.0 / 3), sky(SIZE.0 / 2 + 4..SIZE.0));
        assert!(
            falls > 0.02 && dry < falls * 0.5,
            "{:?}: {dry} under it, {falls} beside it",
            kind.kind
        );
        for steps in [22.0, 109.0] {
            let at = vec3(steps * STEP, 0.0, -steps * STEP);
            let near = differs(&home, &scene(kind.clone(), at, true).unwrap());
            // The negative control: drawn from zero.
            let from_zero = differs(&home, &scene(kind.clone(), at, false).unwrap());
            eprintln!(
                "{:?} {} km out: {near} differ, from zero {from_zero}",
                kind.kind,
                at.x / 1000.0
            );
            assert!(near < 0.02, "{:?} at {at}: {near} of the pixels differ", kind.kind);
            if steps > 100.0 {
                assert!(
                    from_zero > near * 2.0 + 0.005,
                    "{:?} at {at}: {from_zero} from zero",
                    kind.kind
                );
            }
        }
    }
}

#[test]
fn a_thousand_kilometres_out_views_see_what_they_see_at_zero() {
    // 1,000,448 m is a whole number of the snow's 32 m boxes and of the
    // weathering pattern's 1,024 m: the same picture as at zero.
    const FAR: f32 = 1_000_448.0;
    let place = |ctx: &mut Ctx, at: Vec3| {
        let mut camera = ctx.scene3d.camera;
        camera.position = at + vec3(0.0, 2.0, 0.0);
        camera.look_at(camera.position + vec3(0.0, 0.0, -10.0));
        ctx.scene3d.camera = camera;
        let row = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let map = PrecipitationMap::new(vec2(at.x - 28.0, at.z - 28.0), 8.0, 8, row.repeat(8));
        ctx.scene3d.precipitation = Some(snow().with_map(map));
    };
    let Some(home) = frame(|ctx| place(ctx, Vec3::ZERO)) else {
        return;
    };
    let differs = |a: &Image, b: &Image| {
        let mut n = 0;
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let (p, q) = (a.pixel(x, y), b.pixel(x, y));
                n += usize::from((0..3).any(|c| p[c].abs_diff(q[c]) > 40));
            }
        }
        n as f32 / (SIZE.0 * SIZE.1) as f32
    };
    assert!(all(&home) > 0.01);
    for relative in [true, false] {
        let out = frame(|ctx| {
            ctx.gfx.set_camera_relative(relative);
            place(ctx, vec3(FAR, 0.0, -FAR));
        })
        .unwrap();
        // Without camera-relative rendering the camera's place is an f32 out
        // there (6 cm steps), and a few particles at their map amount's edge
        // go the other way.
        let most = if relative { 0.02 } else { 0.04 };
        let d = differs(&home, &out);
        assert!(d < most, "camera-relative {relative}: {d} of the pixels differ");
    }
    // The negative control: the map moved by a point is another picture.
    let other = frame(|ctx| {
        place(ctx, Vec3::ZERO);
        if let Some(p) = &mut ctx.scene3d.precipitation {
            p.map.as_mut().unwrap().corner.x -= 16.0;
        }
    })
    .unwrap();
    assert!(differs(&home, &other) > 0.02, "another map, another picture");
}
