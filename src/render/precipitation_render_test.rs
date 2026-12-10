//! Rain and snow round the camera (`SceneSettings::precipitation`), drawn
//! through a game's own frame with the offscreen renderer over a black
//! flat sky: particles show where it falls and nowhere without it, a cover
//! grid keeps them out from under it, fog tints them, night dims them, and
//! a camera 300 km out sees as many as one at zero. Skips without a GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::ctx::Ctx;
use crate::prelude::*;
use crate::render::{Precipitation, PrecipitationCover};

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
/// with the camera moving and turning and the intensity changing every
/// frame: rain with a cover grid against the same scene without it. The
/// graphics library's own allocations are in both; what precipitation adds
/// must be nothing.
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
        let material = ctx.gfx.create_material(MaterialDesc::default());
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        // In front of the camera all along, so both runs draw the 3D frame.
        let shown = ctx
            .world
            .spawn((crate::d3::Transform::at(vec3(0.0, 0.0, -5.0)), Model::new(cube)));
        if rain {
            let cover = PrecipitationCover::new(vec2(-10.0, -10.0), 1.0, 20, vec![f32::NEG_INFINITY; 400]);
            ctx.scene3d.precipitation = Some(
                Precipitation::rain()
                    .with_cover(cover)
                    .with_fade(1.0)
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
            });
            let t = n as f32 / 60.0;
            ctx.scene3d.camera.position = vec3(t.sin() * 30.0, 2.0, t * 5.0);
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
        for _ in 0..60 {
            frame(&mut ctx);
        }
        assert!(!rain || ctx.scene3d.weather.intensity > 0.0, "it rains");
        let ((), [all, entered, own]) = crate::three::lights::tests::count_marked_allocations(|| {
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
    // The pass itself (its uniform, the cover grid, the batch's copy)
    // allocates nothing; the frame's other work is the same with or
    // without rain, but for wgpu's recording of the uniform's copy.
    assert!(entered >= 120, "the pass ran every frame: {entered}");
    assert_eq!(own, 0, "the pass allocates nothing per frame");
    assert!(
        with <= without + 1.5,
        "rain adds allocations: {with:.2} vs {without:.2} per frame"
    );
}
