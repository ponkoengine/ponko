//! Offscreen GPU tests of changing running water (`crate::water`), on a
//! whole game context drawn by the production renderer: a colour set on a
//! running body shows the next frame as a body spawned with it draws, a
//! low-sun glint is dimmer and wider than the default under a low sun and
//! draws the very same picture under a high one, and a body rebuilt in
//! place with a planar mirror draws what a body spawned with one does.
//! `live_look_and_rebuild_cost` (ignored, run by hand in a release build)
//! measures what a setter and a rebuild cost a frame. Skips without a GPU.
use super::regression_stage::{luma, mean_color};
use super::render_test_support::Image;
use super::water_kit_render_test::{frame, image, offscreen};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};
use crate::water::{FlowMap, LowSunGlint, Water, WaterDesc, WaterGlint, WaterQuality, WaterReflection, rebuild_water};

/// The largest difference of any channel of any pixel between two images.
fn max_difference(a: &Image, b: &Image) -> u8 {
    a.rgba
        .iter()
        .zip(&b.rgba)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

/// Deep water (nothing under it) seen from above, its colour from
/// `scatter` given at spawn; `live`: changed to this colour on the running
/// body after the third frame. The fourth frame.
fn deep_lake(spawned: Color, live: Option<Color>, name: &str) -> Option<Image> {
    let mut ctx = offscreen((128, 128), None, false)?;
    ctx.scene3d.camera.position = vec3(0.0, 6.0, 0.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, 15.0));
    let lake = WaterDesc {
        ripples: false,
        underwater: false,
        ..WaterDesc::lake(vec2(0.0, 20.0), vec2(80.0, 80.0), 0.0).with_reflection(WaterReflection::Sky)
    };
    let absorption = lake.absorption;
    let e = Water::spawn(&mut ctx, lake.with_color(spawned, absorption));
    for _ in 0..3 {
        frame(&mut ctx);
    }
    if let Some(color) = live {
        ctx.world.get_mut::<Water>(e).unwrap().set_color(color, absorption);
    }
    Some(image(&mut ctx, name))
}

#[test]
fn a_colour_set_on_running_water_shows_the_next_frame() {
    let green = WaterDesc::lake(Vec2::ZERO, Vec2::ONE, 0.0).scatter;
    let dusk = Color::rgb(0.3, 0.06, 0.02);
    let Some(changed) = deep_lake(green, Some(dusk), "changed to dusk") else {
        return;
    };
    let (Some(spawned), Some(unchanged)) = (
        deep_lake(dusk, None, "spawned dusk"),
        deep_lake(green, None, "left green"),
    ) else {
        return;
    };
    // The water fills the lower half of the picture.
    let water = |image: &Image| mean_color(image, 64, 100, 20);
    let (changed_c, spawned_c, unchanged_c) = (water(&changed), water(&spawned), water(&unchanged));
    let off = max_difference(&changed, &spawned);
    eprintln!(
        "deep water: changed {changed_c:?}, spawned so {spawned_c:?}, left {unchanged_c:?}; \
         changed vs spawned: up to {off} of 255"
    );
    assert!(
        changed_c[0] > unchanged_c[0] + 20.0 && changed_c[1] < unchanged_c[1],
        "the new colour shows: {changed_c:?} vs {unchanged_c:?}"
    );
    assert!(
        off <= 2,
        "a colour set on running water draws as water spawned with it: up to {off} apart"
    );
    // The negative control: the unchanged water is far from the dusk one.
    assert!(
        max_difference(&unchanged, &spawned) > 30,
        "the two colours draw differently"
    );
}

/// A lake with its gentle waves under a low sun, its wind ripples at
/// `strength`.
fn windy_lake(strength: f32) -> Option<Image> {
    let mut ctx = offscreen((128, 128), None, false)?;
    ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.4, -0.9);
    ctx.scene3d.camera.position = vec3(0.0, 2.0, 0.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, 5.0));
    let lake = WaterDesc {
        ripples: false,
        underwater: false,
        wind_ripple_strength: strength,
        ..WaterDesc::lake(vec2(0.0, 20.0), vec2(80.0, 80.0), 0.0).with_reflection(WaterReflection::Sky)
    };
    Water::spawn(&mut ctx, lake);
    frame(&mut ctx);
    Some(image(&mut ctx, &format!("wind ripples {strength}")))
}

/// How much neighbouring pixels along the rows of the water differ.
fn grain(image: &Image) -> f32 {
    (80..120)
        .flat_map(|y| (8..119).map(move |x| (x, y)))
        .map(|(x, y)| (luma(mean_color(image, x + 1, y, 0)) - luma(mean_color(image, x, y, 0))).abs())
        .sum()
}

#[test]
fn wind_ripples_at_zero_leave_the_water_smooth() {
    let (Some(usual), Some(none), Some(broken)) = (windy_lake(1.0), windy_lake(0.0), windy_lake(f32::NAN)) else {
        return;
    };
    let (rough, smooth) = (grain(&usual), grain(&none));
    eprintln!("wind ripples: grain {rough} at 1, {smooth} at 0");
    assert!(rough > 100.0, "the usual water has ripples: {rough}");
    // What is left is the sun's soft reflection on the waves.
    assert!(smooth < rough * 0.3, "none at 0: {smooth} against {rough}");
    assert!(max_difference(&broken, &none) == 0, "not a number counts as none");
}

/// A lake under a sun `elevation` degrees up, ahead of the camera, which
/// looks at the point where the sun's mirror image is on the water; the
/// glint set on the running body after a frame (`None`: left as spawned).
fn sun_on_lake(elevation: f32, glint: Option<WaterGlint>, name: &str) -> Option<Image> {
    let mut ctx = offscreen((192, 192), None, false)?;
    let e = elevation.to_radians();
    ctx.scene3d.lighting.sun_direction = vec3(0.0, -e.sin(), -e.cos());
    ctx.scene3d.lighting.sun_intensity = 0.05;
    let height = 2.5;
    ctx.scene3d.camera.position = vec3(0.0, height, 0.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, height / e.tan()));
    let lake = WaterDesc {
        ripples: false,
        underwater: false,
        ..WaterDesc::lake(vec2(0.0, 30.0), vec2(100.0, 100.0), 0.0).with_reflection(WaterReflection::Sky)
    };
    let water = Water::spawn(&mut ctx, lake);
    frame(&mut ctx);
    if let Some(glint) = glint {
        ctx.world.get_mut::<Water>(water).unwrap().set_glint(glint);
    }
    frame(&mut ctx);
    Some(image(&mut ctx, name))
}

/// The glint's light in `image` over the same scene without it (`bare`):
/// the light it adds in all, its brightest pixel, and how many pixels it
/// brightens by more than a quarter of that (how wide it is).
fn glint_spread(image: &Image, bare: &Image) -> (f32, f32, usize) {
    let more: Vec<f32> = (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .map(|(x, y)| (luma(mean_color(image, x, y, 0)) - luma(mean_color(bare, x, y, 0))).max(0.0))
        .collect();
    let peak = more.iter().copied().fold(0.0, f32::max);
    let wide = more.iter().filter(|&&m| m > peak * 0.25).count();
    (more.iter().sum(), peak, wide)
}

#[test]
fn a_low_sun_glint_is_dimmer_and_wider_at_sunset_and_the_same_at_noon() {
    let low_sun = WaterGlint::default().with_low_sun(LowSunGlint::default());
    let none = WaterGlint::new(0.0, 600.0);
    // The sun 4 degrees up: the low-sun glint is most of the way to its
    // horizon values.
    let Some(bare) = sun_on_lake(4.0, Some(none), "sunset, no glint") else {
        return;
    };
    let (Some(default), Some(soft)) = (
        sun_on_lake(4.0, None, "sunset, default glint"),
        sun_on_lake(4.0, Some(low_sun), "sunset, low-sun glint"),
    ) else {
        return;
    };
    let (full, eased) = (glint_spread(&default, &bare), glint_spread(&soft, &bare));
    // The sun 40 degrees up: above where the low-sun glint starts.
    let (Some(noon_bare), Some(noon_default), Some(noon_soft)) = (
        sun_on_lake(40.0, Some(none), "noon, no glint"),
        sun_on_lake(40.0, None, "noon, default glint"),
        sun_on_lake(40.0, Some(low_sun), "noon, low-sun glint"),
    ) else {
        return;
    };
    let noon = glint_spread(&noon_default, &noon_bare);
    eprintln!(
        "glint light (total, peak, pixels over a quarter of the peak): sunset default {full:?}, \
         low-sun {eased:?}; noon default {noon:?}"
    );
    assert!(full.1 > 40.0, "the default glint burns at sunset: {full:?}");
    assert!(
        eased.1 < full.1 * 0.5,
        "the low-sun glint is dimmer at its peak: {eased:?} vs {full:?}"
    );
    assert!(
        eased.2 > full.2 * 2,
        "and spread over a wider patch: {eased:?} vs {full:?}"
    );
    // The negative control: with the sun high the low-sun setting changes
    // nothing at all, on water that does show a glint.
    assert!(noon.1 > 20.0, "the glint shows at noon: {noon:?}");
    assert!(
        noon_soft.rgba == noon_default.rgba,
        "with the sun high the low-sun glint draws the default's picture: up to {} apart",
        max_difference(&noon_soft, &noon_default)
    );
}

/// A lake with a red lamp standing over it, seen from the shore, spawned
/// reflecting `spawned`; with `rebuilt`, rebuilt in place after the second
/// frame. The fifth frame.
fn lamp_lake(spawned: WaterReflection, rebuilt: Option<WaterReflection>, name: &str) -> Option<Image> {
    let mut ctx = offscreen((128, 128), None, false)?;
    ctx.scene3d.camera.position = vec3(0.0, 3.0, 8.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -1.0));
    let lamp = literal!(MaterialDesc {
        color: Color::BLACK,
        emissive: Color::rgb(3.0, 0.2, 0.1),
        ..Default::default()
    });
    let material = ctx.gfx.create_material(lamp);
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, 1.8, -3.0),
            scale: vec3(0.8, 3.0, 0.8),
            ..Default::default()
        },
        Model::new(mesh),
    ));
    let lake = WaterDesc {
        underwater: false,
        ..WaterDesc::lake(Vec2::ZERO, vec2(40.0, 40.0), 0.0).with_reflection(spawned)
    };
    let e = Water::spawn(&mut ctx, lake);
    for _ in 0..2 {
        frame(&mut ctx);
    }
    if let Some(reflection) = rebuilt {
        assert!(rebuild_water(&mut ctx, e, WaterQuality::Medium, reflection).expect("the water rebuilds"));
    }
    for _ in 0..2 {
        frame(&mut ctx);
    }
    Some(image(&mut ctx, name))
}

#[test]
fn water_rebuilt_with_a_mirror_draws_as_water_spawned_with_one() {
    let Some(rebuilt) = lamp_lake(WaterReflection::Sky, Some(WaterReflection::Planar), "rebuilt planar") else {
        return;
    };
    let (Some(spawned), Some(sky)) = (
        lamp_lake(WaterReflection::Planar, None, "spawned planar"),
        lamp_lake(WaterReflection::Sky, None, "sky only"),
    ) else {
        return;
    };
    // The lamp's mirror image, under the lamp below the water line.
    let mirror = |image: &Image| mean_color(image, 64, 88, 2);
    let (rebuilt_c, spawned_c, sky_c) = (mirror(&rebuilt), mirror(&spawned), mirror(&sky));
    let off = max_difference(&rebuilt, &spawned);
    eprintln!("lamp's reflection: rebuilt {rebuilt_c:?}, spawned {spawned_c:?}, sky only {sky_c:?}; up to {off} apart");
    assert!(
        rebuilt_c[0] > sky_c[0] + 40.0,
        "the rebuilt mirror shows the lamp: {rebuilt_c:?} vs {sky_c:?}"
    );
    assert!(off <= 2, "rebuilt draws as spawned: up to {off} apart");
}

/// A shallow river 10 m long and 6 m wide with a flow map, still at its
/// banks and 2.5 m/s in the middle, foaming bank to bank, seen from above
/// after `seconds` of play.
fn foamy_river(seconds: f64, name: &str) -> Option<Image> {
    let mut ctx = offscreen((256, 160), None, false)?;
    ctx.scene3d.camera.position = vec3(0.0, 6.0, 0.01);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    let material = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::rgb(0.3, 0.22, 0.12)));
    let bed = ctx.gfx.create_mesh(&MeshData::plane(20.0), material);
    ctx.world
        .spawn((Transform3D::at(vec3(0.0, -0.2, 0.0)), Model::new(bed)));
    let flow = FlowMap::from_fn(8, 4, 2.5, |uv| {
        let across = uv.y * 2.0 - 1.0;
        vec2(2.5 * (1.0 - across * across), 0.0)
    });
    let river = WaterDesc {
        ripples: false,
        underwater: false,
        shore_foam: 0.6,
        ..WaterDesc::river(Vec2::ZERO, vec2(10.0, 6.0), 0.0, Vec2::ZERO)
            .with_flow_map(flow)
            .with_reflection(WaterReflection::Sky)
    };
    Water::spawn(&mut ctx, river);
    ctx.begin_frame(crate::time::FrameTiming {
        dt: 1.0 / 60.0,
        seconds,
        fixed_steps: 0,
        alpha: 0.0,
        game: seconds,
    });
    Some(image(&mut ctx, name))
}

#[test]
fn foam_on_a_flow_map_keeps_its_patches_after_an_hour() {
    // How much the picture changes from pixel to pixel across the stream,
    // and how bright it is: finer patches change more.
    let look = |image: &Image| {
        let (mut change, mut light) = (0.0f32, 0.0f32);
        for x in 8..248 {
            for y in 30..130 {
                let v = |y| f32::from(image.pixel(x, y)[0]);
                change += (v(y + 1) - v(y)).abs();
                light += v(y);
            }
        }
        (change / 24_000.0, light / 24_000.0)
    };
    let Some(first) = foamy_river(1.0, "foam at 1 s") else {
        return;
    };
    let (change, light) = look(&first);
    for seconds in [1.25, 1.5, 120.0, 3600.7] {
        let later = look(&foamy_river(seconds, "foam later").unwrap());
        eprintln!("river foam after {seconds} s: {later:?}, at 1 s {:?}", (change, light));
        assert!((later.0 / change - 1.0).abs() < 0.35, "patches as large as at first");
        assert!((later.1 / light - 1.0).abs() < 0.15, "as much foam as at first");
    }
}

/// What changing running water costs: a frame whose update gives the
/// material a new colour and glint (a sunset animated every frame) against
/// one that changes nothing, and a quality change in place against a plain
/// frame. Wall-clock time of the CPU's work, each frame waiting for the GPU.
/// `cargo test --release --features gpu-tests --lib live_look_and_rebuild_cost --
/// --ignored --nocapture`.
#[test]
#[ignore]
fn live_look_and_rebuild_cost() {
    use std::time::Instant;
    let Some(mut ctx) = offscreen((1280, 720), None, false) else {
        return;
    };
    ctx.scene3d.camera.position = vec3(0.0, 6.0, 10.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -30.0));
    let e = Water::spawn(&mut ctx, WaterDesc::sea(0.0, vec2(0.8, -0.6), 1.5));
    let wait = |ctx: &Ctx| {
        let renderer = ctx.gfx.renderer.as_ref().unwrap();
        let _ = renderer.texture_for_test(0).0.poll(wgpu::PollType::wait_indefinitely());
    };
    for _ in 0..30 {
        frame(&mut ctx);
        wait(&ctx);
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (mut setters, mut changed, mut plain) = (Vec::new(), Vec::new(), Vec::new());
    let (mut update_changed, mut update_plain) = (Vec::new(), Vec::new());
    for i in 0..400 {
        let start = Instant::now();
        if i % 2 == 0 {
            let t = i as f32 / 400.0;
            let water = ctx.world.get_mut::<Water>(e).unwrap();
            water.set_color(
                Color::rgb(0.0, 0.06 + 0.08 * t, 0.12 - 0.02 * t),
                vec3(0.35, 0.07 + 0.03 * t, 0.04),
            );
            water.set_glint(WaterGlint::new(1.0 - 0.5 * t, 600.0 - 300.0 * t).with_low_sun(LowSunGlint::default()));
            setters.push(start.elapsed().as_secs_f64() * 1e6);
        }
        // The water's update on its own (where a change is sent); the
        // frame's own update then finds nothing new.
        let update = Instant::now();
        crate::water::update_water(&mut ctx);
        let us = update.elapsed().as_secs_f64() * 1e6;
        if i % 2 == 0 {
            &mut update_changed
        } else {
            &mut update_plain
        }
        .push(us);
        frame(&mut ctx);
        wait(&ctx);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        if i % 2 == 0 { &mut changed } else { &mut plain }.push(ms);
    }
    eprintln!(
        "setters: {:.2} us the call; the water's update {:.2} us with a change, {:.2} us without; \
         frame {:.3} ms with a change, {:.3} ms without (medians of 200)",
        median(&mut setters),
        median(&mut update_changed),
        median(&mut update_plain),
        median(&mut changed),
        median(&mut plain)
    );
    let (mut calls, mut next, mut plain) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..12 {
        let quality = if i % 2 == 0 {
            WaterQuality::High
        } else {
            WaterQuality::Medium
        };
        let start = Instant::now();
        rebuild_water(&mut ctx, e, quality, WaterReflection::ScreenSpace).unwrap();
        calls.push(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        frame(&mut ctx);
        wait(&ctx);
        next.push(start.elapsed().as_secs_f64() * 1e3);
        for _ in 0..5 {
            let start = Instant::now();
            frame(&mut ctx);
            wait(&ctx);
            plain.push(start.elapsed().as_secs_f64() * 1e3);
        }
    }
    // The way before: despawn and spawn the body at the other quality.
    let (mut respawns, mut respawn_next) = (Vec::new(), Vec::new());
    let mut e = e;
    for i in 0..12 {
        let quality = if i % 2 == 0 {
            WaterQuality::High
        } else {
            WaterQuality::Medium
        };
        let start = Instant::now();
        crate::water::despawn_water(&mut ctx, e);
        e = Water::spawn(
            &mut ctx,
            WaterDesc::sea(0.0, vec2(0.8, -0.6), 1.5).with_quality(quality),
        );
        respawns.push(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        frame(&mut ctx);
        wait(&ctx);
        respawn_next.push(start.elapsed().as_secs_f64() * 1e3);
        for _ in 0..5 {
            frame(&mut ctx);
            wait(&ctx);
        }
    }
    let worst = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
    eprintln!(
        "despawn and spawn (Medium <-> High): the calls {:.2} ms (worst {:.2}), the next frame {:.2} ms (worst {:.2})",
        median(&mut respawns),
        worst(&respawns),
        median(&mut respawn_next),
        worst(&respawn_next)
    );
    eprintln!(
        "rebuild (Medium <-> High): the call {:.2} ms (worst {:.2}), the next frame {:.2} ms (worst {:.2}), \
         a plain frame {:.3} ms (medians of 12, 12 and 60)",
        median(&mut calls),
        worst(&calls),
        median(&mut next),
        worst(&next),
        median(&mut plain)
    );
}
