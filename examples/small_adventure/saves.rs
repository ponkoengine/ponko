//! Saving at the start of every level, "Continue" and "Try again".

// ANCHOR: saves
use ponko::prelude::*;

use super::{HEARTS, Run, menus};

const SLOT: &str = "adventure";

pub struct Saves;

impl Plugin for Saves {
    fn build(&self, game: Game) -> Game {
        game.on_level(save).system(load)
    }
}

/// A level begins with all hearts, and is saved.
fn save(ctx: &mut Ctx, level: &LevelBegan) {
    if level.why == LevelWhy::Loaded {
        return; // the title: the others are entered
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
