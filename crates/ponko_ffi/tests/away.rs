//! Pausing by itself when the player is away, from C.
#[path = "common/mod.rs"]
mod common;
use common::{last_error, new_game, run_game};
use ponko_ffi::*;
use std::ptr::{null, null_mut};

use PonkoStatus::*;

#[test]
fn a_game_that_pauses_when_the_player_is_away_plays_on_headless() {
    let (playing, paused) = (1, 2);
    unsafe {
        let game = new_game();
        assert_eq!(
            ponko_game_pause_when_away(game, &playing, null(), 0),
            PONKO_INVALID_ARGUMENT
        );
        assert!(
            last_error().contains("give both states, or neither"),
            "{}",
            last_error()
        );
        assert_eq!(
            ponko_game_pause_when_away(game, &playing, &paused, 0),
            PONKO_INVALID_ARGUMENT
        );
        assert!(last_error().contains("no state machine"), "{}", last_error());
        assert_eq!(ponko_game_state(game, playing), PONKO_OK);
        let flags = PONKO_AWAY_HOLD_MUSIC | PONKO_AWAY_GO_ON_BY_ITSELF;
        assert_eq!(ponko_game_pause_when_away(game, &playing, &paused, flags), PONKO_OK);
        let world = run_game(game, 3, |ctx| {
            let (mut why, mut slot) = (9, 9);
            assert_eq!(ponko_ctx_paused_because(ctx, &mut why, &mut slot), PONKO_OK);
            assert_eq!((why, slot), (PonkoPlayerAway::PONKO_PLAYER_AWAY_NONE as u32, 0));
            assert_eq!(ponko_ctx_paused_because(ctx, &mut why, null_mut()), PONKO_OK);
            assert_eq!(
                ponko_ctx_paused_because(ctx, null_mut(), &mut slot),
                PONKO_INVALID_ARGUMENT
            );
        });
        let mut state = 0;
        assert_eq!(ponko_world_state(world, &mut state), PONKO_OK);
        assert_eq!(state, playing);
        ponko_world_free(world);
    }
}
