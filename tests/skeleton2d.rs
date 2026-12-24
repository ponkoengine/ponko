//! 2D skeletons in a game: files through the asset system, hot reload, saves,
//! the built-in update. What a skeleton does by itself is tested in
//! `crates/ponko_anim`.
mod common;

use std::path::Path;
use std::sync::Arc;

use ponko::anim::StateId;
use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::skeleton2d::{
    Attachment, BonePose, BoneTrack, Clip, Keyframe, PhysicsConstraint, Skeleton, SkeletonData, SpritePart,
};

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} != {b}");
}

fn near2(a: Vec2, b: Vec2) {
    assert!(a.distance(b) < 1e-3, "{a} != {b}");
}

fn pixel() -> Texture {
    // Texture handles are only made by `Graphics`; headless gives real ones.
    let mut tex = None;
    Game::new("t", 1, 1).run_headless_with(0, |ctx| tex = Some(ctx.gfx.create_texture(4, 4, &[255; 64])));
    tex.unwrap()
}

/// root -> arm (10, 0) -> hand (20, 0), each 20 long; one slot per bone.
fn arm() -> SkeletonData {
    let mut data = SkeletonData::new();
    let root = data.add_bone("root", None, BonePose::IDENTITY, 0.0);
    let arm = data.add_bone("arm", Some(root), BonePose::at(vec2(10.0, 0.0)), 20.0);
    let hand = data.add_bone("hand", Some(arm), BonePose::at(vec2(20.0, 0.0)), 20.0);
    let tex = pixel();
    for (name, bone) in [("arm", arm), ("hand", hand)] {
        let slot = data.add_slot(name, bone);
        data.add_attachment(slot, name, SpritePart::new(tex));
    }
    data
}

fn rotate(bone: usize, keys: Vec<Keyframe<f32>>) -> BoneTrack {
    let mut t = BoneTrack::new(bone);
    t.rotate = keys;
    t
}

const FILE: &str = r##"{
  "format": "ponko-skeleton2d", "version": 1,
  "bones": [
    { "name": "root" },
    { "name": "thigh", "parent": "root", "y": -10, "rotation": 90, "length": 10 },
    { "name": "shin", "parent": "thigh", "x": 10, "length": 10 },
    { "name": "foot-goal", "parent": "root", "x": 5, "y": 8 }
  ],
  "slots": [
    { "name": "leg", "bone": "thigh", "attachment": "leg" },
    { "name": "body", "bone": "root", "attachment": "body", "color": "#ff000080" }
  ],
  "skins": [
    { "name": "default", "attachments": [
      { "slot": "body", "name": "body", "image": "body.png", "size": [8, 8] },
      { "slot": "leg", "name": "leg", "type": "mesh", "image": "leg.png",
        "vertices": [
          { "position": [-1, -10], "uv": [0, 0], "bones": ["thigh"] },
          { "position": [1, -10], "uv": [1, 0], "bones": ["thigh"] },
          { "position": [0, 10], "uv": [0.5, 1], "bones": ["thigh", "shin"], "weights": [1, 3] }
        ],
        "triangles": [0, 1, 2] }
    ] },
    { "name": "gold", "attachments": [
      { "slot": "body", "name": "body", "image": "gold.png", "region": [0, 0, 2, 2] }
    ] }
  ],
  "ik": [{ "name": "leg", "bones": ["thigh", "shin"], "target": "foot-goal", "mix": 0 }],
  "clips": [
    { "name": "idle", "duration": 1, "events": [{ "time": 0.5, "name": "blink" }] },
    { "name": "walk", "bones": [{ "bone": "thigh", "rotate": [
        { "time": 0, "value": 0 }, { "time": 0.5, "value": 30, "curve": "stepped" }, { "time": 1, "value": 0 } ] }],
      "slots": [{ "slot": "body", "visible": [{ "time": 0.5, "value": false }] }],
      "draw_order": [{ "time": 0.5, "order": ["body", "leg"] }] }
  ],
  "graph": {
    "parameters": [{ "name": "speed", "float": 0 }, { "name": "hit", "trigger": false }],
    "states": [
      { "name": "move", "blend1d": { "parameter": "speed", "clips": [[0, "idle"], [1, "walk"]] } },
      { "name": "hurt", "clip": "idle", "loop": false }
    ],
    "transitions": [{ "to": "hurt", "when": [{ "trigger": "hit" }], "duration": 0.1 }],
    "initial": "move"
  }
}"##;

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([255; 4]))
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

fn head(data: &SkeletonData) -> &SpritePart {
    match data.attachment(0, 1, "head") {
        Some(Attachment::Sprite(part)) => part,
        other => panic!("a region attachment, not {other:?}"),
    }
}

fn source() -> ponko::assets::MemorySource {
    ponko::assets::MemorySource::new("skeletons")
        .with("hero/hero.json", FILE)
        .with("hero/body.png", png(2, 2))
        .with("hero/leg.png", png(2, 2))
        .with("hero/gold.png", png(2, 2))
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

/// A bone at the origin that holds still in its clip, with physics `c`.
fn cape(c: impl FnOnce(&mut PhysicsConstraint)) -> Skeleton {
    let mut data = SkeletonData::new();
    let bone = data.add_bone("cape", None, BonePose::IDENTITY, 10.0);
    let mut physics = PhysicsConstraint::new("lag", bone);
    c(&mut physics);
    data.add_physics_constraint(physics);
    Skeleton::new(Arc::new(data))
}

/// Spine 4.x spelling. `head` is packed turned and trimmed: its 24 x 34
/// image keeps 20 x 30, 1 px in from the left and 2 px up from the bottom.
const ATLAS_4: &str = "
hero.png
size: 64, 32
filter: Nearest, Nearest
pma: true
head
  bounds: 2, 4, 20, 30
  offsets: 1, 2, 24, 34
  rotate: 90
body
  bounds: 30, 0, 10, 10
  offsets: 1, 2, 12, 14
";

/// A Spine export using the atlas's regions: `head` as a region attachment
/// drawn at twice its image size, `body` as a mesh.
const HERO: &str = r#"{
  "skeleton": { "spine": "4.2.11" },
  "bones": [{ "name": "root" }],
  "slots": [
    { "name": "body", "bone": "root", "attachment": "body" },
    { "name": "head", "bone": "root", "attachment": "head" }
  ],
  "skins": [{ "name": "default", "attachments": {
    "head": { "head": { "width": 48, "height": 68 } },
    "body": { "body": { "type": "mesh", "uvs": [0, 0, 1, 0, 0, 1], "triangles": [0, 1, 2],
                        "vertices": [0, 0, 12, 0, 0, 14], "hull": 3, "width": 12, "height": 14 } }
  } }]
}"#;

#[test]
fn skeleton_files_load_through_the_asset_system_once_with_their_images() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(source());
        let data = ctx.load_skeleton2d("hero/hero.json");
        assert_eq!(data.name(), Some("hero/hero.json"));
        assert!(
            Arc::ptr_eq(&data, &ctx.load_skeleton2d("hero/hero.json")),
            "loaded once"
        );
        let body = data.attachment(0, 1, "body").unwrap().texture();
        assert_eq!((body.width(), body.height()), (2, 2), "its image is loaded");
        let err = ctx.try_load_skeleton2d("missing.json").unwrap_err();
        assert_eq!(err.kind(), ponko::error::ErrorKind::NotFound);
    });
}

#[test]
fn skeleton_images_that_are_missing_are_load_errors() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets
            .add_source(ponko::assets::MemorySource::new("s").with("hero/hero.json", FILE));
        let err = ctx.try_load_skeleton2d("hero/hero.json").unwrap_err();
        assert!(err.to_string().contains("body.png"), "{err}");
    });
}

#[test]
fn skeletons_round_trip_through_reflection_with_their_clip_clock_parameters_and_skin() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(source());
        let data = ctx.load_skeleton2d("hero/hero.json");
        let mut s = Skeleton::new(data);
        let speed = s.parameter_id("speed").unwrap();
        s.set_float(speed, 0.75);
        s.set_skin("gold");
        s.set_attachment(1, Some(None));
        s.set_ik_mix(0, 0.5);
        s.z = 3.0;
        s.update(0.25);
        let e = ctx.world.spawn((s,));
        let json = ctx.world.get_json(e, "Skeleton2D").unwrap();
        assert_eq!(json["skeleton"], "hero/hero.json");
        assert_eq!(json["state"], "move");
        assert_eq!(json["skin"], "gold");
        assert_eq!(json["parameters"]["speed"], 0.75);
        assert_eq!(json["attachments"], serde_json::json!({ "body": null }));
        assert_eq!(json["ik_mix"], serde_json::json!({ "leg": 0.5 }));
        let copy = ctx.world.spawn_json(serde_json::json!({ "Skeleton2D": json })).unwrap();
        let (a, b) = (
            ctx.world.get::<Skeleton>(e).unwrap(),
            ctx.world.get::<Skeleton>(copy).unwrap(),
        );
        assert_eq!(a.state(), b.state());
        assert_eq!(a.normalized_time(), b.normalized_time());
        assert_eq!(a.skin(), b.skin());
        assert_eq!(a.z, b.z);
        assert_eq!((b.attachment(0), b.attachment(1)), (Some("leg"), None));
        assert_eq!(ctx.world.get_json(copy, "Skeleton2D").unwrap(), json);
        assert_eq!(a.bone_pose(1), b.bone_pose(1));
        // A file needs only the skeleton.
        let rest = ctx
            .world
            .spawn_json(serde_json::json!({ "Skeleton2D": { "skeleton": "hero/hero.json" } }))
            .unwrap();
        assert_eq!(ctx.world.get::<Skeleton>(rest).unwrap().state(), Some(StateId(0)));
        for bad in [
            serde_json::json!({ "skeleton": "nope.json" }),
            serde_json::json!({ "skeleton": "hero/hero.json", "clip": "fly" }),
            serde_json::json!({ "skeleton": "hero/hero.json", "skin": "silver" }),
            serde_json::json!({ "skeleton": "hero/hero.json", "parameters": { "speed": true } }),
            serde_json::json!({ "skeleton": "hero/hero.json", "clip": "idle", "state": "move" }),
            serde_json::json!({ "skeleton": "hero/hero.json", "attachments": { "tail": "x" } }),
        ] {
            assert!(
                ctx.world
                    .spawn_json(serde_json::json!({ "Skeleton2D": bad.clone() }))
                    .is_err(),
                "{bad}"
            );
        }
    });
}

#[test]
fn saves_and_scenes_keep_an_animated_skeleton() {
    let saved = std::cell::RefCell::new(serde_json::Value::Null);
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(source());
        let mut s = Skeleton::new(ctx.load_skeleton2d("hero/hero.json"));
        s.play("walk");
        s.update(0.6);
        ctx.world.spawn((ponko::d2::Transform::at(vec2(5.0, 6.0)), s));
        *saved.borrow_mut() = ctx.world.save().unwrap();
    });
    let save = saved.into_inner();
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        // Loading the scene loads the skeleton file it names first.
        ctx.assets.add_source(source().with("save.json", save.to_string()));
        ctx.load_scene("save.json").unwrap();
        let s = ctx.world.query::<&Skeleton>().iter().next().cloned().expect("loaded");
        assert_eq!(s.clip(), Some("walk"));
        near(s.normalized_time(), 0.6);
        assert_eq!(s.attachment(1), None, "the walk hides the body after 0.5 s");
    });
}

#[test]
fn skeletons_built_in_code_are_not_saved_but_the_entity_is() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let e = ctx.world.spawn((Skeleton::new(Arc::new(arm())),));
        assert!(ctx.world.get_json(e, "Skeleton2D").is_err());
    });
}

#[test]
fn the_built_in_update_advances_skeletons_and_skips_manual_ones() {
    let mut data = arm();
    data.add_clip(
        Clip::new("swing", 1.0).with_bone_track(rotate(1, vec![Keyframe::new(0.0, 0.0), Keyframe::new(1.0, 1.0)])),
    );
    let data = Arc::new(data);
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let mut auto = Skeleton::new(data.clone());
        auto.play("swing");
        let mut manual = auto.clone();
        manual.manual = true;
        let a = ctx.world.spawn((auto,));
        let m = ctx.world.spawn((manual,));
        let dt = ctx.time.dt();
        ponko::systems::update_skeletons2d(ctx);
        near(ctx.world.get::<Skeleton>(a).unwrap().normalized_time(), dt);
        near(ctx.world.get::<Skeleton>(m).unwrap().normalized_time(), 0.0);
    });
}

#[test]
fn editing_a_skeleton_file_reloads_every_skeleton_playing_it() {
    let dir = std::env::temp_dir().join(format!("ponko-skeleton2d-hot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rig.json");
    let text = |x: f32| {
        format!(
            r#"{{ "format": "ponko-skeleton2d", "version": 1,
                 "bones": [{{ "name": "root" }}, {{ "name": "arm", "parent": "root", "x": {x} }}],
                 "clips": [{{ "name": "idle", "duration": 1 }}] }}"#
        )
    };
    write(&file, &text(1.0));
    let name = file.to_str().unwrap().to_string();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let edited = file.clone();
    Game::new("hot", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            ponko::systems::update_skeletons2d(ctx);
            for s in ctx.world.query::<&Skeleton>().iter() {
                log.lock()
                    .unwrap()
                    .push((s.bone_position(1).x, s.clip().map(str::to_string)));
            }
            if ctx.time.sim_tick() == 2 {
                common::reload::rewrite(&edited, text(7.0));
            }
        })
        .run_headless_with(5, move |ctx| {
            let data = ctx.load_skeleton2d(&name);
            let mut s = Skeleton::new(data);
            s.play("idle");
            ctx.world.spawn((s,));
        });
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.first(), Some(&(1.0, Some("idle".to_string()))));
    assert_eq!(seen.last(), Some(&(7.0, Some("idle".to_string()))), "{seen:?}");
}

#[test]
fn rest_poses_need_no_update_and_cost_nothing_without_skeletons() {
    // A world with no skeleton: the built-in update and drawing are no-ops.
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ponko::systems::update_skeletons2d(ctx);
        assert_eq!(ctx.gfx.sprite_count(), 0);
    });
    let s = Skeleton::new(Arc::new(arm()));
    near2(s.bone_position(2), vec2(30.0, 0.0));
}

#[test]
fn the_engine_tells_physics_how_far_the_entity_moved_but_not_at_spawn() {
    use ponko::d2::Transform;
    // Where the cape is in the skeleton after `frames` of running.
    let after = |frames| {
        let mut hero = None;
        let world = Game::new("cape", 1, 1)
            .headless_frames(true)
            .system(|ctx: &mut Ctx| {
                ctx.world
                    .query::<(&mut Transform, &Skeleton)>()
                    .for_each(|(t, _)| t.position.x += 5.0);
            })
            .run_headless_with(frames, |ctx| {
                let at = Transform::at(vec2(900.0, 0.0));
                hero = Some(ctx.world.spawn((at, cape(|p| p.x = 1.0))));
            });
        world.get::<Skeleton>(hero.unwrap()).unwrap().bone_position(0).x
    };
    near(after(1), 0.0);
    assert!(after(3) < -5.0, "{}", after(3));
}

#[test]
fn spine_exports_load_with_the_atlas_beside_them() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(
            MemorySource::new("spine")
                .with("hero/hero.json", HERO)
                .with("hero/hero.atlas", ATLAS_4)
                .with("hero/hero.png", png(64, 32)),
        );
        let data = ctx.load_skeleton2d("hero/hero.json");
        let texture = head(&data).texture;
        assert_eq!((texture.width(), texture.height()), (64, 32), "the page is loaded");
        assert_eq!(
            data.attachment(0, 0, "body").unwrap().texture(),
            texture,
            "one page, one texture"
        );
        assert!(data.premultiplied());
        assert_eq!(data.warnings(), [] as [String; 0]);

        // Without its atlas, a Spine export's regions are loose images.
        ctx.assets
            .add_source(MemorySource::new("loose").with("solo/hero.json", HERO));
        let err = ctx.try_load_skeleton2d("solo/hero.json").unwrap_err();
        assert!(err.to_string().contains("solo/body.png"), "{err}");
    });
}

#[test]
fn editing_an_atlas_reloads_the_skeletons_using_it() {
    let dir = std::env::temp_dir().join(format!("ponko-skeleton2d-atlas-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir.join("hero.json"), HERO);
    write(&dir.join("hero.atlas"), ATLAS_4);
    std::fs::write(dir.join("hero.png"), png(64, 32)).unwrap();
    let atlas = dir.join("hero.atlas");
    let name = dir.join("hero.json").to_str().unwrap().to_string();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    Game::new("hot", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            ponko::systems::update_skeletons2d(ctx);
            for s in ctx.world.query::<&Skeleton>().iter() {
                log.lock().unwrap().push(head(s.data()).region.unwrap().min.x);
            }
            if ctx.time.sim_tick() == 2 {
                common::reload::rewrite(&atlas, ATLAS_4.replace("bounds: 2, 4", "bounds: 6, 4"));
            }
        })
        .run_headless_with(5, move |ctx| {
            let data = ctx.load_skeleton2d(&name);
            ctx.world.spawn((Skeleton::new(data),));
        });
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.first(), Some(&2.0));
    assert_eq!(seen.last(), Some(&6.0), "{seen:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A bone at the origin that holds still in its clip, with physics `c`.
fn cape(c: impl FnOnce(&mut PhysicsConstraint)) -> Skeleton {
    let mut data = SkeletonData::new();
    let bone = data.add_bone("cape", None, BonePose::IDENTITY, 10.0);
    let mut physics = PhysicsConstraint::new("lag", bone);
    c(&mut physics);
    data.add_physics_constraint(physics);
    Skeleton::new(Arc::new(data))
}

/// Where the tip of a cape hangs in the world after a while, pushed to the
/// right and down, on an entity that is turned and scaled as `at` says.
fn hangs(at: ponko::d2::Transform) -> Vec2 {
    let game = Game::new("cape", 1, 1).headless_frames(true);
    let mut game = game.run_headless_with(200, move |ctx| {
        let s = cape(|p| {
            p.rotate = 1.0;
            p.inertia = 0.5;
            p.strength = 0.0;
            p.damping = 0.9;
            p.wind = 60.0;
            p.gravity = 120.0;
        });
        ctx.world.spawn((at, s));
    });
    let s = game.query::<&Skeleton>().iter().next().cloned().unwrap();
    let along = (s.bone_point(0, Vec2::X) - s.bone_position(0)) * at.scale;
    Vec2::from_angle(at.rotation).rotate(along).normalize()
}

#[test]
fn wind_and_gravity_point_the_same_way_however_the_entity_is_turned_or_flipped() {
    use ponko::d2::Transform;
    let upright = hangs(Transform::at(Vec2::ZERO));
    assert!(upright.y > 0.8 && upright.x > 0.3, "{upright}");
    for turned in [0.0, 0.7, 2.0, -1.5] {
        for scale in [vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(-2.0, -2.0)] {
            let at = Transform {
                scale,
                ..Transform::at(vec2(30.0, 5.0)).rotated(turned)
            };
            let tip = hangs(at);
            assert!(
                tip.abs_diff_eq(upright, 0.02),
                "turned {turned}, scaled {scale}: {tip}, not {upright}"
            );
        }
    }
}
