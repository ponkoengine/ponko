//! Saving at the start of every level, "Continue" and "Try again".

// ANCHOR: saves
use ponko::prelude::*;

use super::parts::Player;
use super::{HEARTS, Run, Screen, menus};

const SLOT: &str = "adventure";

pub struct Saves;

impl Plugin for Saves {
    fn build(&self, game: Game) -> Game {
        game.sim_system(save.run_if(in_state(Screen::Playing))).system(load)
    }
}

/// There is a new player, so a level has begun: with all hearts, and saved.
fn save(ctx: &mut Ctx) {
    if ctx.world.query::<Entity>().filter::<Added<Player>>().is_empty() {
        return;
    }
    ctx.world.resource_mut::<Run>().hearts = HEARTS;
    if let Err(e) = ctx.save_world(SLOT) {
        ponko::error!("{e}");
    }
}

/// "Continue" on the title and "Try again" after losing.
fn load(ctx: &mut Ctx) {
    for file in [menus::TITLE, menus::PAUSED, menus::LOST] {
        let Some(screen) = ctx.ui.file_screen(file) else {
            continue;
        };
        let saved = ctx
            .storage
            .world_slots()
            .is_ok_and(|slots| slots.iter().any(|s| s == SLOT));
        ctx.ui.set(screen, "saved", saved);
        if ctx.ui.action(screen, "load") {
            ctx.wipe(ScreenWipe::circle(0.4), |ctx| {
                if let Err(e) = ctx.load_world(SLOT) {
                    ponko::error!("{e}");
                }
            });
        }
    }
}
// ANCHOR_END: saves
