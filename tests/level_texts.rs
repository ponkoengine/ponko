//! Texts and sounds with a place in level files: no code needed.

mod common;

use common::TempAsset;
use ponko::prelude::*;
use serde_json::json;

const FONT: &str = "fonts/NotoSansJP-Subset.otf";
const SOUND: &str = "coin_dash/sounds/win.ogg";

/// A level with a sign and a waterfall, as the editor writes it.
fn level() -> TempAsset {
    let file = TempAsset::new("test-level-texts.json");
    let level = json!({ "format": "ponko-world", "version": 1, "entities": [
        { "entity": 0, "components": {
            "Transform2D": { "position": [100.0, 50.0], "scale": [2.0, 2.0] },
            "Text2D": { "text": "Shop", "size": 32.0, "color": "#ffe9a8", "z": 5.0, "font": FONT },
        } },
        { "entity": 1, "components": {
            "Transform2D": { "position": [300.0, 50.0] },
            "AudioSource2D": { "sound": SOUND, "looping": true, "near": 80.0, "far": 600.0 },
        } },
        // One whose file isn't chosen yet, as the editor adds it.
        { "entity": 2, "components": { "Transform2D": {}, "AudioSource2D": { "looping": true } } },
    ] });
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::write(path.join(file.name()), level.to_string()).unwrap();
    file
}

#[test]
fn a_sign_and_a_waterfall_need_no_code_and_survive_saving() {
    let file = level();
    let again = TempAsset::new("test-level-texts-again.json");
    Game::new("Level", 800, 600)
        .sim_system(move |ctx: &mut Ctx| match ctx.time.sim_tick() {
            0 => ctx.load_scene(file.name()).unwrap(),
            n => {
                let text = ctx.world.query::<&d2::Text>().iter().next().unwrap().clone();
                assert_eq!((text.text.as_str(), text.size, text.z), ("Shop", 32.0, 5.0));
                assert_eq!(text.color, Color::hex(0xFFE9A8));
                assert_eq!(text.font, ctx.gfx.load_font(FONT));
                let mut sounds = ctx.world.query::<&d2::AudioSource>();
                let playing: Vec<_> = sounds.iter().map(|s| (s.near, s.playing())).collect();
                let heard = playing.iter().find(|(near, _)| *near == 80.0).unwrap().1.unwrap();
                assert!(ctx.audio.is_playing(heard));
                assert!(playing.contains(&(100.0, None)), "without a file it is quiet");
                match n {
                    2 => ctx.save_scene(again.name()).unwrap(),
                    3 => ctx.load_scene(again.name()).unwrap(),
                    _ => {}
                }
            }
        })
        .headless_frames(true)
        .run_headless(6);
}

#[test]
fn a_prefab_keeps_its_text_and_its_sound() {
    let file = TempAsset::new("test-prefab-text.json");
    Game::new("Prefab", 1, 1).run_headless_with(0, |ctx| {
        let sound = ctx.audio.load_sound(SOUND);
        let sign = ctx.world.spawn((
            d2::Transform::default(),
            d2::Text::new("Inn\nopen").with_size(20.0),
            d2::AudioSource::looping(sound).range(10.0, 90.0).random_start(),
        ));
        ctx.save_prefab(sign, file.name()).unwrap();
        let copy = ctx.spawn_prefab(file.name(), vec2(5.0, 6.0)).unwrap();
        assert_eq!(ctx.world.get::<d2::Text>(copy).unwrap().text, "Inn\nopen");
        let source = ctx.world.get::<d2::AudioSource>(copy).unwrap();
        assert_eq!((source.sound, source.far, source.random_start), (sound, 90.0, true));
        assert!(source.params.looping);
    });
}

#[cfg(feature = "3d")]
#[test]
fn a_text_in_3d_is_saved_by_its_font_file() {
    Game::new("Text", 1, 1).run_headless_with(0, |ctx| {
        let sign = json!({ "text": "Mine", "size": 0.5, "font": FONT, "billboard": true });
        ctx.load_scene_assets(&json!({ "Text3D": sign.clone() })).unwrap();
        let e = ctx.world.spawn((d3::Transform::default(),));
        ctx.world.set_json(e, "Text3D", sign).unwrap();
        let text = ctx.world.get::<d3::Text>(e).unwrap();
        assert_eq!((text.text.as_str(), text.size, text.billboard), ("Mine", 0.5, true));
        let saved = ctx.world.get_json(e, "Text3D").unwrap();
        assert_eq!((&saved["font"], &saved["text"]), (&json!(FONT), &json!("Mine")));
    });
}
