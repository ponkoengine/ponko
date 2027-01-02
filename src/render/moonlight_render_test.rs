//! Offscreen GPU tests of the moon ([`Sky::moon`](crate::render::Sky::moon)):
//! at night it lights the scene and casts the shadows, in a clear sky and
//! under the sky kit, and a new one leaves the night even and dark.
//!
//! `PONKO_RENDER_TEST_IMAGES=1` keeps every picture in
//! `target/render-test-output/`.
use super::regression_stage::*;
use crate::look::LevelLook;
use crate::prelude::*;
use crate::render::{DayNight, Lighting, Sky};

/// How a night is set up, with a moon of a phase.
type Night = fn(&mut Ctx, f32);

/// The level's look: `look:night`, with the atmosphere alone.
fn look_night(ctx: &mut Ctx, phase: f32) {
    let text = format!(r#"{{ "based_on": "look:night", "sky": {{ "moon": {phase} }} }}"#);
    let look: LevelLook = serde_json::from_str(&text).unwrap();
    ctx.show_look(look, 0.0);
    assert!(ctx.look_problems().is_empty(), "{:?}", ctx.look_problems());
}

/// Eleven at night of the day and night cycle, without clouds.
fn day_night(ctx: &mut Ctx, phase: f32) {
    let mut day = DayNight::new(23.0);
    day.first_phase = phase;
    day.days_per_moon = 1e6;
    day.apply(&mut ctx.scene3d);
    ctx.scene3d.sky.kit.as_mut().unwrap().clouds.coverage = 0.0;
}

/// A grey floor and a tower in the middle, seen from the side, at `night`.
fn stage(night: Night, phase: f32) -> Option<Stage> {
    let mut stage = Stage::with(Setup {
        size: (192, 128),
        ..Setup::default()
    })?;
    stage.floor();
    let white = stage.cube(Color::rgb(0.8, 0.8, 0.8));
    stage.block(white, vec3(-0.5, 0.0, -0.5), vec3(0.5, 4.0, 0.5));
    let scene = &mut stage.ctx.scene3d;
    scene.lighting = Lighting::default();
    scene.lighting.gi.enabled = false;
    scene.lighting.shadow_distance = 40.0;
    scene.sky = Sky::default();
    scene.post.tonemap = crate::d3::Post::default().tonemap;
    night(&mut stage.ctx, phase);
    let scene = &mut stage.ctx.scene3d;
    scene.post.bloom = 0.0;
    scene.sky.fog_density = 0.0;
    Some(stage)
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The level way the full moon's light goes (also where it is new).
fn away_from_moon(stage: &Stage) -> Vec3 {
    let sun = stage.ctx.scene3d.lighting.sun_direction;
    let to_moon = crate::render::Moon::default().to_moon(-sun);
    assert!(to_moon.y > 0.2, "the full moon is up: {to_moon}");
    -vec3(to_moon.x, 0.0, to_moon.z).normalize()
}

/// The luma of the floor behind the tower as the moon sees it, of the open
/// floor beside that, and of the sky.
fn shade_open_sky(stage: &mut Stage) -> (f32, f32, f32) {
    let away = away_from_moon(stage);
    let side = away.cross(Vec3::Y);
    let camera = &mut stage.ctx.scene3d.camera;
    camera.position = away * 7.0 + Vec3::Y * 4.0;
    camera.look_at(away * 2.0);
    let image = stage.settled(4);
    let shade = luma(stage.color_at(&image, away * 2.0));
    let open = luma(stage.color_at(&image, away * 2.0 + side * 3.0));
    camera_up(stage);
    let sky = stage.settled(4);
    (shade, open, luma(mean_color(&sky, 96, 20, 8)))
}

/// Level, away from the moon.
fn camera_up(stage: &mut Stage) {
    let away = away_from_moon(stage);
    let camera = &mut stage.ctx.scene3d.camera;
    camera.position = Vec3::Y * 1.5 + away * 2.0;
    camera.look_at(camera.position + away + Vec3::Y * 0.5);
}

#[test]
fn a_full_moon_casts_shadows_and_a_new_one_none() {
    for (name, night) in [("look:night", look_night as Night), ("DayNight", day_night)] {
        let Some(mut full) = stage(night, 0.5) else { return };
        let Some(mut new) = stage(night, 0.0) else { return };
        let (shade, open, sky) = shade_open_sky(&mut full);
        assert!(
            open > shade * 1.25 + 2.0,
            "{name}: {shade} behind the tower, {open} beside it"
        );
        assert!(shade > open * 0.2, "{name}: soft, not black: {shade} of {open}");
        assert!(sky < 70.0, "{name}: the sky stays dark: {sky}");
        let (behind, beside, dark) = shade_open_sky(&mut new);
        assert!((behind - beside).abs() < 3.0, "{name}, new moon: {behind} and {beside}");
        assert!(beside < open * 1.1, "{name}, new moon: {beside}, full: {open}");
        assert!(dark < 70.0, "{name}, new moon: the sky is {dark}");
        full.finish();
        new.finish();
    }
}

#[test]
fn the_moon_stands_in_a_clear_sky() {
    let mut seen = Vec::new();
    for phase in [0.5, 0.0] {
        let Some(mut stage) = stage(look_night, phase) else {
            return;
        };
        let to_moon = crate::render::Moon::default().to_moon(-stage.ctx.scene3d.lighting.sun_direction);
        let camera = &mut stage.ctx.scene3d.camera;
        camera.position = Vec3::Y * 3.0;
        camera.look_at(Vec3::Y * 3.0 + to_moon);
        let image = stage.settled(4);
        seen.push((luma(mean_color(&image, 96, 64, 1)), luma(mean_color(&image, 40, 20, 4))));
        stage.finish();
    }
    let [(moon, sky), (none, _)] = seen[..] else {
        unreachable!()
    };
    assert!(
        moon > 120.0 && moon > sky * 3.0,
        "the full moon: {moon} in a sky of {sky}"
    );
    assert!(none < sky * 1.5 + 10.0, "a new moon is down, with the sun: {none}");
}
