//! Clips a character plays once: what an interrupted one reports, and what a
//! loaded game hears of one that had come to its end.
#![cfg(feature = "3d")]

use ponko::anim::CharacterAnimator;
use ponko::prelude::*;

#[derive(Default)]
struct Seen {
    hits: u32,
    ends: u32,
}

/// Runs `ticks` of a game with a character: `script` tells it what to play.
/// It starts from `save`, or with a fresh character.
fn run(ticks: u64, save: Option<serde_json::Value>, script: fn(&mut CharacterAnimator, u64)) -> World {
    Game::new("character", 1, 1)
        .headless_frames(true)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let mut seen = (0, 0);
            ctx.world.query::<&mut CharacterAnimator>().for_each(|anim| {
                script(anim, tick);
                seen.0 += anim.drain_events().filter(|e| **e == *"hit").count() as u32;
                seen.1 += u32::from(anim.finished("hurt"));
            });
            let total = ctx.world.resource_mut::<Seen>();
            total.hits += seen.0;
            total.ends += seen.1;
        })
        .run_headless_with(ticks, move |ctx| {
            ctx.world.insert_resource(Seen::default());
            let guard = ctx
                .gfx
                .load_character("shard_grove/warden.glb")
                .with_event("hurt", 0.5, "hit");
            if let Some(save) = &save {
                ctx.world.load(save).unwrap();
                return;
            }
            ctx.world.spawn((d3::Transform::default(), guard));
        })
}

// "hurt" lasts 0.71 s, so its hit is in tick 22.
#[test]
fn a_clip_that_was_broken_off_does_not_hit() {
    let hits = |script| run(60, None, script).resource::<Seen>().hits;
    assert_eq!(
        hits(|anim, tick| {
            if tick == 0 {
                anim.play_once("hurt");
            }
        }),
        1
    );
    for script in [
        (|anim, tick| match tick {
            0 => drop(anim.play_once("hurt")),
            18 => anim.stop_once(),
            _ => {}
        }) as fn(&mut CharacterAnimator, u64),
        |anim, tick| match tick {
            0 => drop(anim.play_once("hurt")),
            18 => drop(anim.play_once("pulse")),
            _ => {}
        },
    ] {
        assert_eq!(hits(script), 0);
    }
    let late = |anim: &mut CharacterAnimator, tick| match tick {
        0 => drop(anim.play_once("hurt")),
        26 => anim.stop_once(),
        _ => {}
    };
    assert_eq!(hits(late), 1, "what it did before stays done");
}

#[test]
fn a_loaded_game_hears_only_of_clips_that_had_not_ended() {
    let fall = |anim: &mut CharacterAnimator, tick| {
        if tick == 0 {
            anim.play_once("hurt").hold();
        }
    };
    let ends_after = |ticks| {
        let world = run(ticks, None, fall);
        let before = world.resource::<Seen>().ends;
        let mut later = run(60, Some(world.save().unwrap()), |_, _| {});
        let held = later.query::<&CharacterAnimator>().iter().all(|a| a.is_playing("hurt"));
        assert!(held, "it still lies there");
        (before, later.resource::<Seen>().ends)
    };
    assert_eq!(ends_after(60), (1, 0), "saved beside the body");
    assert_eq!(ends_after(20), (0, 1), "saved while it fell");
}
