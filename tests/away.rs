//! Pausing by itself when the player is away.

use ponko::prelude::*;
use ponko::window::WindowEvent;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen {
    Menu,
    Playing,
    Paused,
}

fn heard(ctx: &mut Ctx) -> Vec<PlayerAway> {
    ctx.events.peek::<PlayerAway>().to_vec()
}

#[test]
fn it_pauses_once_and_says_why() {
    Game::new("away", 1, 1)
        .pause_when_away(PauseWhenAway::default())
        .run_headless_with(1, |ctx| {
            assert_eq!(ctx.paused_because(), None);
            ctx.player_left(PlayerAway::Overlay);
            ctx.player_left(PlayerAway::Focus);
            assert!(ctx.time.is_paused());
            assert_eq!(
                ctx.paused_because(),
                Some(PlayerAway::Overlay),
                "the first reason counts"
            );
            assert_eq!(heard(ctx), [PlayerAway::Overlay]);
        });
}

#[test]
fn a_game_the_player_paused_stays_as_it_is() {
    Game::new("away", 1, 1)
        .pause_when_away(PauseWhenAway::default())
        .run_headless_with(1, |ctx| {
            ctx.time.pause();
            ctx.player_left(PlayerAway::Focus);
            assert_eq!(ctx.paused_because(), None);
            assert!(heard(ctx).is_empty());
        });
}

#[test]
fn with_states_it_opens_the_pause_screen_but_only_from_play() {
    for (from, wanted) in [(Screen::Playing, Screen::Paused), (Screen::Menu, Screen::Menu)] {
        let world = Game::new("away", 1, 1)
            .state(from)
            .pause_when_away(PauseWhenAway::default().state(Screen::Playing, Screen::Paused))
            .sim_system(|ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 3 {
                    ctx.player_left(PlayerAway::Suspended);
                }
                assert!(!ctx.time.is_paused());
            })
            .run_headless(6);
        assert_eq!(world.resource::<ponko::state::State<Screen>>().get(), &wanted);
    }
}

#[test]
fn headless_runs_never_pause_by_themselves() {
    let world = Game::new("away", 1, 1)
        .pause_when_away(PauseWhenAway::default())
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            ctx.events.send(WindowEvent::Focused(false));
            let ticks = ctx.world.get_resource::<u32>().copied().unwrap_or(0);
            ctx.world.insert_resource(ticks + 1);
        })
        .run_headless(10);
    assert_eq!(*world.resource::<u32>(), 10);
}
