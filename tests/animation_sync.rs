//! What frames play is not part of the state that lockstep and rollback peers
//! compare: a game that draws and one that doesn't agree while their sprites
//! and skeletons are animated, and still find a real difference.

use std::io::Cursor;
use std::sync::Arc;

use ponko::anim::{AnimationCondition, AnimationParameter, AnimationTransition, ParamId, StateId};
use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::reflect::{WorldCapture, WorldHashParts};
use ponko::sheet::Animation;
use ponko::skeleton2d::{Clip, Skeleton, SkeletonData, SkeletonGraph, SkeletonMotion, SkeletonState};

const LAYERS: &str = include_str!("fixtures/aseprite/layers.json");

#[derive(Clone, Copy, Default)]
struct Differs {
    animation: bool,
    aseprite: bool,
    clip: bool,
    parameter: bool,
}

fn png() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255; 4]));
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// Plays "stand" and goes to "walk" by itself after a while.
fn walker() -> Arc<SkeletonData> {
    let mut data = SkeletonData::new();
    for name in ["stand", "walk"] {
        data.add_clip(Clip::new(name, 0.1));
    }
    let state = |name, clip| SkeletonState::new(name, SkeletonMotion::Clip(clip));
    let go = AnimationTransition::new(StateId(0), StateId(1))
        .with_exit_time(1.0)
        .with_condition(AnimationCondition::Trigger(ParamId(1)));
    let parameters = vec![
        ("speed", AnimationParameter::Float(0.0)),
        ("go", AnimationParameter::Trigger(false)),
    ];
    data.set_graph(
        SkeletonGraph::new(
            parameters,
            vec![state("stand", 0), state("walk", 1)],
            vec![go],
            StateId(0),
        )
        .unwrap(),
    )
    .unwrap();
    Arc::new(data)
}

/// 20 ticks of a game whose simulation changes what plays in tick 10.
fn run(frames: bool, differs: Differs) -> World {
    Game::new("animated", 1, 1)
        .headless_frames(frames)
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 10 {
                return;
            }
            ctx.world.query::<&mut Animation>().for_each(|a| {
                a.first = 2 + u32::from(differs.animation);
                a.time = 0.0;
            });
            ctx.world.query::<&mut Skeleton>().for_each(|s| {
                if let Some(go) = s.parameter_id("go") {
                    let speed = s.parameter_id("speed").unwrap();
                    s.set_float(speed, if differs.parameter { 2.0 } else { 1.0 });
                    s.set_trigger(go, true);
                } else {
                    s.crossfade(if differs.clip { "stand" } else { "run" }, 0.05);
                }
            });
        })
        .run_headless_with(20, move |ctx| {
            let sheet = SpriteSheet::new(ctx.gfx.create_texture(4, 1, &[255; 16]), 1, 1);
            ctx.world.spawn((sheet.sprite(0), Animation::new(sheet, 0..4, 13.0)));
            ctx.assets.add_source(
                MemorySource::new("sprites")
                    .with("hero.json", LAYERS)
                    .with("layers.png", png()),
            );
            let hero = ctx.gfx.load_aseprite("hero.json", true);
            let layer = if differs.aseprite { "Hat" } else { "Body" };
            let sprite = hero.sprite(0, Some("Body")).unwrap();
            ctx.world.spawn((
                sprite,
                SpriteAnimator::new(SpriteClips::aseprite(&hero, Some(layer)), "Bounce"),
            ));
            ctx.world.spawn((d2::Transform::default(), Skeleton::new(walker())));
            let mut data = SkeletonData::new();
            for name in ["stand", "run"] {
                data.add_clip(Clip::new(name, 0.3));
            }
            let mut skeleton = Skeleton::new(Arc::new(data));
            skeleton.play("stand");
            ctx.world.spawn((d2::Transform::default(), skeleton));
        })
}

#[test]
fn a_game_that_draws_and_one_that_does_not_have_the_same_hash() {
    let (mut window, mut server) = (run(true, Differs::default()), run(false, Differs::default()));
    // The frames did play them.
    let time = |world: &mut World| world.query::<&Animation>().iter().next().unwrap().time;
    assert!(time(&mut window) > 0.0);
    assert_eq!(time(&mut server), 0.0);
    let region = |world: &mut World| {
        let mut sprites = world.query::<(&Sprite, &SpriteAnimator)>();
        sprites.iter().next().unwrap().0.region
    };
    assert_ne!(region(&mut window), region(&mut server));
    let state = |world: &mut World| {
        let mut skeletons = world.query::<&Skeleton>();
        skeletons.iter().find_map(|s| s.state().map(|s| s.0)).unwrap()
    };
    assert_eq!((state(&mut window), state(&mut server)), (1, 0));

    let (a, b) = (WorldHashParts::of(&window), WorldHashParts::of(&server));
    assert_eq!(a.differing(&b), Vec::<String>::new());
    let mut capture = WorldCapture::new();
    capture.capture(&window);
    assert_eq!(
        capture.hash_parts(),
        a,
        "the copy a joining player gets is hashed alike"
    );
}

#[test]
fn a_difference_in_what_plays_is_found() {
    let same = WorldHashParts::of(&run(true, Differs::default()));
    let differs = Differs::default();
    for (differs, part) in [
        (
            Differs {
                animation: true,
                ..differs
            },
            "Animation",
        ),
        (
            Differs {
                aseprite: true,
                ..differs
            },
            "SpriteAnimator",
        ),
        (Differs { clip: true, ..differs }, "Skeleton2D"),
        (
            Differs {
                parameter: true,
                ..differs
            },
            "Skeleton2D",
        ),
    ] {
        let other = WorldHashParts::of(&run(false, differs));
        assert_eq!(same.differing(&other), [part]);
    }
}

#[cfg(feature = "3d")]
#[test]
fn a_character_is_compared_by_the_clip_it_loops() {
    use ponko::anim::CharacterAnimator;
    let run = |frames: bool, clip: &'static str| {
        Game::new("character", 1, 1)
            .headless_frames(frames)
            .sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                ctx.world.query::<&mut CharacterAnimator>().for_each(|anim| {
                    anim.play(if tick < 10 { "idle" } else { clip });
                    if tick == 15 {
                        anim.play_once("pulse").only("Chest");
                    }
                });
            })
            .run_headless_with(20, |ctx| {
                let guard = ctx.gfx.load_character("shard_grove/warden.glb");
                ctx.world.spawn((d3::Transform::default(), guard));
            })
    };
    let (window, server) = (run(true, "walk"), run(false, "walk"));
    let (a, b) = (WorldHashParts::of(&window), WorldHashParts::of(&server));
    assert_eq!(a.differing(&b), Vec::<String>::new());
    let other = WorldHashParts::of(&run(true, "idle"));
    assert_eq!(a.differing(&other), ["CharacterAnimator"]);
}
