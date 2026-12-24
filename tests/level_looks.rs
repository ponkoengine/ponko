//! Levels keep their light, sky, fog, weather, picture and start camera
//! (`LevelLook`).
#![cfg(feature = "3d")]

use ponko::assets::MemorySource;
use ponko::look::{SkyKind, WeatherKind};
use ponko::prelude::*;
use ponko::render::{Outline, PrecipitationKind, Retro, Toon};
use serde_json::{Value, json};

/// A level with this look, or none.
fn level(look: &Value) -> String {
    let resources = if look.is_null() {
        json!({})
    } else {
        json!({ "LevelLook": look })
    };
    json!({ "format": "ponko-world", "version": 1, "resources": resources, "entities": [] }).to_string()
}

fn with_files(files: &[(&str, String)], check: impl FnOnce(&mut Ctx)) {
    let mut source = MemorySource::new("test");
    for (name, text) in files {
        source = source.with(*name, text.as_bytes());
    }
    Game::new("looks", 640, 360).run_headless_with(0, |ctx| {
        ctx.assets.add_source(source);
        check(ctx);
    });
}

fn cave() -> Value {
    json!({
        "sun": { "height": 10, "turn": 90, "strength": 0.5, "color": "#8080ff" },
        "sky": { "kind": "clouds", "clouds": 0.9, "light": 0.2 },
        "fog": { "density": 0.05, "height": 3 },
        "weather": { "kind": "rain", "strength": 0.4 },
        "picture": { "exposure": 1, "vignette": 0.5 },
        "camera": { "position": [0, 2, 8], "look_at": [0, 2, 0], "view": 40 },
        "background": "#102030",
        "light_2d": "#404040",
        "camera_2d": { "center": [100, 50], "zoom": 2 }
    })
}

/// Every setting a look can change, as text to compare.
fn shown(ctx: &Ctx) -> String {
    let s = &ctx.scene3d;
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?}",
        s.lighting,
        s.sky,
        s.post,
        s.precipitation,
        s.camera,
        (ctx.camera, ctx.gfx.ambient_light2d())
    )
}

#[test]
fn a_level_brings_its_look_and_the_next_one_takes_it_away() {
    let files = [
        ("cave.json", level(&cave())),
        ("plain.json", level(&Value::Null)),
        ("beach.json", level(&json!({ "sun": { "strength": 5 } }))),
    ];
    with_files(&files, |ctx| {
        ctx.scene3d.post.vignette = 0.1; // the game's own
        let before = shown(ctx);
        ctx.load_scene("plain.json").unwrap();
        assert_eq!(shown(ctx), before, "a level without a look changes nothing");

        ctx.load_scene("cave.json").unwrap();
        let s = &ctx.scene3d;
        let up_and_right = -vec3(10f32.to_radians().cos(), 10f32.to_radians().sin(), 0.0);
        assert!(
            s.lighting.sun_direction.abs_diff_eq(up_and_right, 1e-5),
            "{:?}",
            s.lighting
        );
        assert_eq!(s.lighting.sun_intensity, 0.5);
        assert_eq!(s.lighting.ambient_intensity, 0.2);
        assert_eq!(s.sky.kit.unwrap().clouds.coverage, 0.9);
        assert_eq!((s.sky.fog_density, s.sky.fog_height), (0.05, 3.0));
        let rain = s.precipitation.as_ref().unwrap();
        assert_eq!((rain.kind, rain.intensity), (PrecipitationKind::Rain, 0.4));
        assert_eq!(
            (s.weather.intensity, s.weather.wetness),
            (0.4, 1.0),
            "it has been raining"
        );
        assert_eq!((s.post.exposure, s.post.vignette), (1.0, 0.5));
        assert_eq!(s.camera.position, vec3(0.0, 2.0, 8.0));
        assert!(s.camera.rotation.abs_diff_eq(Quat::IDENTITY, 1e-5));
        assert!((s.camera.fov_y - 40f32.to_radians()).abs() < 1e-5);
        assert_eq!(ctx.gfx.ambient_light2d(), Some(Color::hex(0x404040)));
        assert_eq!((ctx.camera.zoom, ctx.camera.center()), (2.0, vec2(100.0, 50.0)));

        // To one that says something else: nothing of the cave stays.
        ctx.load_scene("beach.json").unwrap();
        assert_eq!(ctx.scene3d.lighting.sun_intensity, 5.0);
        assert_eq!(ctx.scene3d.sky, ponko::render::Sky::default());
        assert!(ctx.scene3d.precipitation.is_none());
        assert_eq!(ctx.scene3d.weather.wetness, 0.0, "the ground is dry");
        assert_eq!(ctx.world.resource::<LevelLook>().fog.density, None);

        // And to one that says nothing.
        ctx.load_scene("cave.json").unwrap();
        ctx.load_scene("plain.json").unwrap();
        assert_eq!(shown(ctx), before);
        assert!(ctx.world.get_resource::<LevelLook>().is_none());
    });
}

#[test]
fn a_level_brings_its_style_and_the_next_one_takes_it_away() {
    let style = json!({ "style": {
        "light_steps": 2, "rim": 0.5, "outline": 3, "outline_color": "#ff0000", "pixel_lines": 180, "dither": false
    } });
    let files = [("drawn.json", level(&style)), ("plain.json", level(&Value::Null))];
    with_files(&files, |ctx| {
        let before = shown(ctx);
        ctx.load_scene("drawn.json").unwrap();
        assert!(ctx.look_problems().is_empty(), "{:?}", ctx.look_problems());
        let s = &ctx.scene3d;
        assert_eq!(s.lighting.toon, Some(Toon::steps(2).with_rim(0.5)));
        assert_eq!(s.post.outline, Some(Outline::new(Color::hex(0xFF0000), 3.0)));
        assert_eq!(s.post.retro, Some(Retro::lines(180).with_dither(false)));
        // For tools: what it leaves out is as it is shown.
        let filled = ctx.fill_look(&LevelLook::default()).style;
        assert_eq!((filled.light_steps, filled.pixel_lines), (Some(0), Some(0)));
        ctx.load_scene("plain.json").unwrap();
        assert_eq!(shown(ctx), before);
    });
}

#[test]
fn code_has_the_last_word() {
    let files = [("cave.json", level(&cave())), ("plain.json", level(&Value::Null))];
    with_files(&files, |ctx| {
        ctx.load_scene("cave.json").unwrap();
        ctx.scene3d.post.exposure = 1.2;
        ctx.load_scene("plain.json").unwrap();
        assert_eq!(
            ctx.scene3d.post.exposure, 1.2,
            "what code set isn't the look's to take away"
        );
        assert_eq!(ctx.scene3d.post.vignette, 0.0);
    });
}

#[test]
fn looks_fade_and_code_may_step_in() {
    let mut frame = 0;
    let files = MemorySource::new("test")
        .with("cave.json", level(&cave()).as_bytes())
        .with("plain.json", level(&Value::Null).as_bytes());
    Game::new("looks", 64, 64)
        .setup(move |ctx| {
            ctx.assets.add_source(files.clone());
            ctx.load_scene_with("cave.json", LevelLook::fade(1.0)).unwrap();
            assert_eq!(ctx.scene3d.lighting.sun_intensity, 3.0, "as it was");
            assert_eq!(
                ctx.scene3d.camera.position,
                vec3(0.0, 2.0, 8.0),
                "the camera is there at once"
            );
        })
        .system(move |ctx: &mut Ctx| {
            frame += 1;
            let sun = ctx.scene3d.lighting.sun_intensity;
            match frame {
                30 => {
                    assert!((1.0..2.5).contains(&sun), "half way: {sun}");
                    let fog = ctx.scene3d.sky.fog_density;
                    assert!((0.01..0.04).contains(&fog), "half way: {fog}");
                    assert_eq!(ctx.scene3d.sky.fog_height, 3.0, "there was no fog to come from");
                    ctx.scene3d.post.exposure = -3.0;
                }
                70 => {
                    assert_eq!(sun, 0.5, "there");
                    assert_eq!(ctx.scene3d.post.exposure, -3.0, "code said so");
                    ctx.load_scene_with("plain.json", LevelLook::fade(0.5)).unwrap();
                }
                80 => assert!((0.6..2.9).contains(&sun), "on the way back: {sun}"),
                110 => {
                    assert_eq!(sun, 3.0, "back");
                    assert!(ctx.scene3d.sky.kit.is_none() && ctx.scene3d.precipitation.is_none());
                    assert_eq!(ctx.scene3d.weather.wetness, 0.0);
                    ctx.load_scene_with("cave.json", LevelLook::keep()).unwrap();
                    assert_eq!(ctx.scene3d.lighting.sun_intensity, 3.0, "kept");
                    assert!(ctx.world.get_resource::<LevelLook>().is_none());
                }
                _ => {}
            }
        })
        .run_headless(120);
}

#[test]
fn levels_share_a_look() {
    let storm = json!({
        "format": "ponko-look", "version": 1, "based_on": "look:overcast",
        "weather": { "kind": "snow" }, "fog": { "density": 0.02 }, "sun": { "stregnth": 1 }
    });
    let files = [
        ("looks/storm.json", storm.to_string()),
        (
            "a.json",
            level(&json!({ "based_on": "looks/storm.json", "fog": { "density": 0.03 } })),
        ),
        (
            "b.json",
            level(&json!({ "based_on": "looks/gone.json", "sun": { "strength": 1 } })),
        ),
        ("c.json", level(&json!({ "based_on": "look:suny_day" }))),
    ];
    with_files(&files, |ctx| {
        ctx.load_scene("a.json").unwrap();
        assert_eq!(ctx.scene3d.sky.fog_density, 0.03, "the level's own");
        assert_eq!(
            ctx.scene3d.precipitation.as_ref().unwrap().kind,
            PrecipitationKind::Snow
        );
        assert!(ctx.scene3d.sky.kit.is_some(), "from what the file is based on");
        let problems = ctx.look_problems();
        assert!(problems.len() == 1 && problems[0].contains("stregnth"), "{problems:?}");

        ctx.load_scene("b.json").unwrap();
        assert!(
            ctx.look_problems()[0].contains("looks/gone.json"),
            "{:?}",
            ctx.look_problems()
        );
        assert_eq!(ctx.scene3d.lighting.sun_intensity, 1.0);

        ctx.load_scene("c.json").unwrap();
        assert!(
            ctx.look_problems()[0].contains("look:sunny_day"),
            "{:?}",
            ctx.look_problems()
        );
    });
}

#[test]
fn a_look_is_saved_as_it_was_written() {
    with_files(&[("cave.json", level(&cave()))], |ctx| {
        ctx.load_scene("cave.json").unwrap();
        let saved = ctx.world.save().unwrap();
        let saved = &saved["resources"]["LevelLook"];
        assert_eq!(
            saved["fog"].as_object().unwrap().len(),
            2,
            "only what was said: {saved}"
        );
        let look = |json: &Value| serde_json::from_value::<LevelLook>(json.clone()).unwrap();
        assert_eq!(look(saved), look(&cave()));
        // A wrong key is said, and the world stays.
        let error = ctx
            .world
            .set_resource_json("LevelLook", json!({ "fogg": {} }))
            .unwrap_err();
        assert!(error.to_string().contains("fogg"), "{error}");
    });
}

#[test]
fn the_follow_camera_stays_in_the_level() {
    let look = json!({ "camera_2d": { "bounds": { "min": [0, 0], "max": [1000, 360] } } });
    let source = MemorySource::new("test").with("level.json", level(&look).as_bytes());
    Game::new("looks", 640, 360)
        .setup(move |ctx| {
            ctx.assets.add_source(source.clone());
            ctx.load_scene("level.json").unwrap();
            ctx.world.insert_resource(ponko::d2::FollowCamera::default());
            ctx.world
                .spawn((ponko::d2::Transform::at(vec2(20.0, 100.0)), ponko::camera::CameraTarget));
        })
        .system(|ctx: &mut Ctx| assert_eq!(ctx.camera.visible_rect().min, Vec2::ZERO, "it stops at the edge"))
        .run_headless(3);
}

#[test]
fn the_guides_look_shows() {
    let text = include_str!("level_looks.rs");
    let look = text.split("// ANCHOR: look\n").nth(1).unwrap();
    let look: String = look.split("// ANCHOR_END").next().unwrap().replace("//", "");
    let look: Value = serde_json::from_str(&format!("{{ {look} }}")).unwrap();
    with_files(
        &[
            ("levels/cave.json", level(&look)),
            ("levels/beach.json", level(&Value::Null)),
        ],
        |ctx| {
            guide(ctx).unwrap();
            assert!(ctx.look_problems().is_empty(), "{:?}", ctx.look_problems());
            assert_eq!(ctx.scene3d.post.exposure, 1.2);
        },
    );
}

// ANCHOR: look
//      "based_on": "look:evening",
//      "sun": { "height": 6, "turn": 250 },
//      "fog": { "density": 0.01, "sun_glow": 0.1 },
//      "camera": { "position": [0, 2, 8], "look_at": [0, 1, 0] }
// ANCHOR_END: look

#[rustfmt::skip]
// ANCHOR: load
fn guide(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    ctx.load_scene("levels/beach.json")?;   // with its light
    ctx.load_scene_with("levels/cave.json", LevelLook::fade(1.5))?;
    ctx.scene3d.post.exposure = 1.2;        // code has the last word
    Ok(())
}
// ANCHOR_END: load

#[test]
fn code_makes_looks_too() {
    with_files(&[], |ctx| {
        let mut storm = LevelLook::based_on("look:night");
        storm.weather.kind = Some(WeatherKind::Rain);
        storm.sky.kind = Some(SkyKind::Flat);
        let file = storm.to_file();
        assert!(
            file.starts_with("{\n  \"format\": \"ponko-look\"") || file.starts_with("{ \"format\": \"ponko-look\"")
        );
        let camera = ctx.scene3d.camera;
        ctx.show_look(storm, 0.0);
        assert!(!ctx.scene3d.sky.atmosphere);
        assert!(ctx.scene3d.lighting.sun_direction.y > 0.0, "the sun is down");
        assert_eq!(ctx.scene3d.precipitation.as_ref().unwrap().intensity, 1.0);
        assert_eq!(ctx.scene3d.camera, camera);
    });
}

#[test]
fn a_look_is_filled_in_for_tools() {
    with_files(&[], |ctx| {
        ctx.scene3d.post.vignette = 0.3; // the game's own
        ctx.show_look(LevelLook::based_on("look:night"), 0.0);
        let mut look = LevelLook::based_on("look:evening");
        look.fog.density = Some(0.01);
        let whole = ctx.fill_look(&look);
        assert_eq!(whole.based_on, None);
        assert_eq!((whole.sun.height, whole.fog.density), (Some(7.0), Some(0.01)));
        assert_eq!(ctx.fill_look(&LevelLook::default()).picture.vignette, Some(0.3));
        // Shown, it looks as the short one does.
        ctx.show_look(look, 0.0);
        let short = shown(ctx);
        ctx.show_look(whole, 0.0);
        assert_eq!(shown(ctx), short);
        for name in LevelLook::ready() {
            ctx.show_look(LevelLook::based_on(name), 0.0);
            assert!(ctx.look_problems().is_empty(), "{name}: {:?}", ctx.look_problems());
        }
    });
}

#[test]
fn colours_written_as_text_are_known_as_colours() {
    let world = Game::new("looks", 64, 64).run_headless(0);
    let list = ponko::reflect::component_list(&world);
    let look = list["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "ponko-look");
    let sun = &look.unwrap()["schema"]["properties"]["sun"]["properties"];
    assert_eq!(sun["color"]["anyOf"][0]["format"], "color", "{sun}");
    assert!(sun["height"].to_string().contains("x-ponko-range"));
}

#[test]
fn a_ready_made_look_is_one_line() {
    with_files(&[], |ctx| {
        ctx.scene3d.lighting.shadow_resolution = 1024; // the player's quality
        let mut before = Vec::new();
        for look in Look::ALL {
            ctx.show_look(look, 0.0);
            assert!(ctx.look_problems().is_empty(), "{look:?}: {:?}", ctx.look_problems());
            assert_eq!(ctx.scene3d.lighting.shadow_resolution, 1024);
            let now = shown(ctx);
            assert!(!before.contains(&now), "{look:?} is like one before it");
            before.push(now);
        }
        // Each takes the one before it away.
        ctx.show_look(Look::SunnyDay, 0.0);
        assert_eq!(shown(ctx), before[0]);
    });
}

#[test]
fn a_day_has_the_looks_of_its_hours() {
    use ponko::render::DayNight;
    with_files(&[], |ctx| {
        let picture = |ctx: &Ctx| {
            let (light, post) = (&ctx.scene3d.lighting, &ctx.scene3d.post);
            [
                post.exposure,
                post.bloom,
                post.contrast,
                post.saturation,
                light.ambient_intensity,
                light.ambient_saturation,
                light.shadow_sun_size_degrees,
                ctx.scene3d.sky.haze,
            ]
        };
        for (hour, look) in [(0.0, Look::Night), (12.0, Look::SunnyDay)] {
            ctx.show_look(look, 0.0);
            let of_look = picture(ctx);
            DayNight::new(hour).apply(&mut ctx.scene3d);
            assert_eq!(picture(ctx), of_look, "at {hour}");
        }
        // Nothing jumps.
        let mut last = None;
        for minute in 0..=24 * 60 {
            DayNight::new(minute as f32 / 60.0).apply(&mut ctx.scene3d);
            let now = picture(ctx);
            if let Some(last) = last.replace(now) {
                let step = std::iter::zip(now, last).map(|(a, b): (f32, f32)| (a - b).abs());
                assert!(step.fold(0.0, f32::max) < 0.05, "minute {minute}: {last:?} {now:?}");
            }
        }
        // Without them all of that is the game's.
        ctx.scene3d.post.exposure = -1.0;
        let mut day = DayNight::new(12.0);
        day.looks = false;
        day.apply(&mut ctx.scene3d);
        assert_eq!(ctx.scene3d.post.exposure, -1.0);
    });
}
