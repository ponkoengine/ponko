//! Named clips of a sprite: played by name in every tick, from a sheet, a
//! file beside the image or an Aseprite file, with events on their frames.

mod common;

use std::io::Cursor;

use ponko::assets::MemorySource;
use ponko::d2::{Sprite, Transform};
use ponko::prelude::*;
use ponko::reflect::WorldReflect;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let image = image::RgbaImage::from_pixel(w, h, image::Rgba([255; 4]));
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn hero(ctx: &mut Ctx) -> SpriteClips {
    let sheet = SpriteSheet::new(ctx.gfx.create_texture(8, 1, &[255; 32]), 1, 1);
    SpriteClips::new(sheet)
        .clip("idle", 0..2, 10.0)
        .clip("run", 2..6, 10.0)
        .once("jump", [6, 7], 10.0)
        .event("run", 3, "step")
        .event("jump", 0, "off")
}

type Ask = fn(&mut SpriteAnimator);

/// Runs `asks` for one frame of `dt` seconds after the other, and returns
/// the frame of the sheet each shows and the events.
fn played(dt: f32, asks: Vec<Ask>) -> (Vec<u32>, Vec<String>) {
    let mut shown = Vec::new();
    let mut heard = Vec::new();
    Game::new("clips", 1, 1).run_headless_with(0, |ctx| {
        let clips = hero(ctx);
        let e = ctx
            .world
            .spawn((Transform::default(), SpriteAnimator::new(clips, "idle")));
        for ask in asks {
            ask(ctx.world.get_mut::<SpriteAnimator>(e).unwrap());
            ponko::systems::advance_sprites(ctx, dt);
            shown.push(ctx.world.get::<Sprite>(e).unwrap().region.unwrap().min.x as u32);
            for event in ctx.events.read::<SpriteEvent>() {
                assert_eq!(event.entity, e);
                heard.push(format!("{}:{}", event.clip, event.name));
            }
        }
    });
    (shown, heard)
}

#[test]
fn asking_for_the_clip_that_plays_changes_nothing() {
    let run: Ask = |a| a.play("run");
    let (shown, heard) = played(0.1, vec![run, run, run, run, run]);
    assert_eq!(shown, [3, 4, 5, 2, 3]);
    assert_eq!(heard, ["run:step"]);
    let (shown, _) = played(0.1, vec![run, run, |a| a.restart("run"), run]);
    assert_eq!(shown, [3, 4, 3, 4], "restart begins it again");
}

#[test]
fn an_event_comes_once_each_time_its_frame_is_passed() {
    // Ten rounds of four frames in one long frame, and none again after it.
    let (_, heard) = played(4.0, vec![|a| a.play("run")]);
    assert_eq!(heard.len(), 10);
    // Many short frames pass it as often.
    let mut count = 0;
    Game::new("clips", 1, 1).run_headless_with(0, |ctx| {
        let clips = hero(ctx);
        ctx.world
            .spawn((Transform::default(), SpriteAnimator::new(clips, "run")));
        for _ in 0..4000 {
            ponko::systems::advance_sprites(ctx, 0.001_01);
            count += ctx.events.read::<SpriteEvent>().len();
        }
    });
    assert_eq!(count, 10);
}

#[test]
fn a_clip_played_once_holds_its_end_or_hands_over() {
    let jump: Ask = |a| a.play("jump");
    let (shown, heard) = played(0.1, vec![jump, jump, jump, |a| assert!(a.finished())]);
    assert_eq!(shown, [7, 7, 7, 7]);
    assert_eq!(heard, ["jump:off"], "also of its first frame");
    let (shown, _) = played(
        0.1,
        vec![|a| a.play_then("jump", "idle"), |a| a.play_then("jump", "idle"), |a| {
            assert_eq!(a.clip(), "idle")
        }],
    );
    assert_eq!(shown, [7, 0, 1]);
}

#[test]
fn a_name_that_is_not_there_leaves_what_plays() {
    let (shown, _) = played(
        0.1,
        vec![|a| a.play("run"), |a| a.play("rnu"), |a| a.play_then("jump", "nowhere")],
    );
    assert_eq!(shown, [3, 4, 5]);
}

const IMPORT: &str = r#"{ "format": "ponko-import", "version": 1, "files": {
    "hero.png": { "sheet": { "frame": [16, 16], "clips": {
        "stand": { "frames": [0, 1], "fps": 4 },
        "go": { "frames": [2, 3], "events": { "1": "step" } } } } },
    "art.json": { "sheet": { "clips": { "Run": { "events": { "1": "step" } } } } },
    "big.png": { "sheet": { "frame": [99, 99] } } } }"#;

fn add_files(ctx: &mut Ctx) {
    ctx.assets.add_source(
        MemorySource::new("art")
            .with("a/import.json", IMPORT)
            .with("a/hero.png", png(64, 16))
            .with("a/big.png", png(64, 16))
            .with("a/plain.png", png(64, 16))
            .with("a/art.json", include_str!("fixtures/aseprite/composite.json"))
            .with("a/layers.png", png(2, 2)),
    );
}

#[test]
fn a_file_says_the_clips_of_an_image_and_the_events_of_an_aseprite_file() {
    Game::new("clips", 1, 1).run_headless_with(0, |ctx| {
        add_files(ctx);
        let hero = ctx.gfx.load_sprite_clips("a/hero.png");
        assert_eq!(hero.names(), ["go", "stand"]);
        let art = ctx.gfx.load_sprite_clips("a/art.json");
        assert!(art.names().contains(&"Run".to_string()));
        for (clips, clip) in [(hero, "go"), (art, "Run")] {
            let e = ctx
                .world
                .spawn((Transform::default(), SpriteAnimator::new(clips, clip)));
            let first = ctx.world.get::<Sprite>(e).copied();
            ponko::systems::advance_sprites(ctx, 0.11);
            assert_ne!(ctx.world.get::<Sprite>(e).copied(), first);
            assert_eq!(
                ctx.events.read::<SpriteEvent>().iter().filter(|e| e.is("step")).count(),
                1
            );
            ctx.world.despawn(e);
        }
        let error = |ctx: &mut Ctx, name| ctx.gfx.try_load_sprite_clips(name).unwrap_err().to_string();
        assert!(error(ctx, "a/big.png").contains("99 x 99 don't fit"));
        assert!(error(ctx, "a/plain.png").contains("a/import.json says nothing of it"));
    });
}

#[test]
fn a_level_keeps_the_clip_and_how_far_it_is() {
    Game::new("clips", 1, 1).run_headless_with(0, |ctx| {
        add_files(ctx);
        let said = json!({ "SpriteAnimator": { "file": "a/hero.png", "clip": "go" } });
        ctx.load_scene_assets(&said).unwrap();
        let e = ctx.world.spawn_json(said).unwrap();
        assert!(ctx.world.get::<Sprite>(e).is_some(), "it brings its sprite along");
        ponko::systems::advance_sprites(ctx, 0.15);
        let saved = ctx.world.get_json(e, "SpriteAnimator").unwrap();
        let copy = ctx
            .world
            .spawn_json(json!({ "SpriteAnimator": saved.clone() }))
            .unwrap();
        ctx.events.read::<SpriteEvent>();
        ponko::systems::advance_sprites(ctx, 0.01);
        assert!(
            ctx.events.read::<SpriteEvent>().is_empty(),
            "the step was heard before the save"
        );
        let at = |ctx: &Ctx, e| ctx.world.get::<SpriteAnimator>(e).unwrap().frame();
        assert_eq!((at(ctx, e), at(ctx, copy)), (1, 1));
    });
}

#[test]
fn a_level_opens_with_prefabs_that_play_clips_and_have_skeletons() {
    const BONE: &str = r#"{ "format": "ponko-skeleton2d", "version": 1, "bones": [{ "name": "root" }] }"#;
    const TOAD: &str = r#"{ "format": "ponko-prefab", "version": 2, "entities": [
        { "entity": 0, "components": { "Transform2D": {} } },
        { "entity": 1, "components": {
            "Transform2D": {},
            "Attached": { "to": 0, "offset": [0.0, -4.0], "rotation": 0.0 },
            "SpriteAnimator": { "file": "a/hero.png", "clip": "go" } } },
        { "entity": 2, "components": { "Transform2D": {}, "Skeleton2D": { "skeleton": "a/bone.json" } } } ] }"#;
    const LEVEL: &str = r#"{ "format": "ponko-world", "version": 1, "entities": [
        { "entity": 0, "prefab": "a/toad.json" } ] }"#;
    Game::new("clips", 1, 1).run_headless_with(0, |ctx| {
        add_files(ctx);
        ctx.assets.add_source(
            MemorySource::new("level")
                .with("a/bone.json", BONE)
                .with("a/toad.json", TOAD)
                .with("a/level.json", LEVEL),
        );
        ctx.load_scene("a/level.json").unwrap();
        let clips: Vec<String> = ctx
            .world
            .query::<&SpriteAnimator>()
            .iter()
            .map(|a| a.clip().to_string())
            .collect();
        assert_eq!(clips, ["go"]);
        assert_eq!(ctx.world.query::<&ponko::skeleton2d::Skeleton>().iter().count(), 1);
    });
}

#[test]
fn edits_of_the_file_show_while_the_game_runs() {
    let folder = std::env::temp_dir().join(format!("ponko-clips-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let import = folder.join("import.json");
    std::fs::write(&import, IMPORT).unwrap();
    std::fs::write(folder.join("hero.png"), png(64, 16)).unwrap();
    let name = folder.join("hero.png").to_str().unwrap().to_owned();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let names = seen.clone();
    Game::new("clips", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let mut animators = ctx.world.query::<&SpriteAnimator>();
            names
                .lock()
                .unwrap()
                .push(animators.iter().next().unwrap().clips().names());
            if ctx.time.sim_tick() == 1 {
                common::reload::rewrite(&import, IMPORT.replace("stand", "standing"));
            }
        })
        .run_headless_with(4, |ctx| {
            let clips = ctx.gfx.load_sprite_clips(&name);
            ctx.world
                .spawn((Transform::default(), SpriteAnimator::new(clips, "go")));
        });
    std::fs::remove_dir_all(folder).unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.first().unwrap(), &["go", "stand"]);
    assert_eq!(seen.last().unwrap(), &["go", "standing"]);
}
