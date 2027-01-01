//! The menus and the hearts. How they look is in `assets/adventure/ui`; what
//! their buttons do is here.

// ANCHOR: menus
use ponko::options::OptionsPage;
use ponko::prelude::*;
use ponko::ui::ScreenMode;

use super::parts::Crystal;
use super::{HEARTS, Run, Screen, new_game};

pub const TITLE: &str = "adventure/ui/title.json";
pub const PAUSED: &str = "adventure/ui/paused.json";
pub const LOST: &str = "adventure/ui/lost.json";
pub const WON: &str = "adventure/ui/won.json";
pub const HUD: &str = "adventure/ui/hud.json";

pub struct Menus;

impl Plugin for Menus {
    fn build(&self, game: Game) -> Game {
        game.state_screen_file(Screen::Title, TITLE, ScreenMode::Modeless)
            .state_screen_file(Screen::Paused, PAUSED, ScreenMode::Modal)
            .state_screen_file(Screen::Lost, LOST, ScreenMode::Modal)
            .state_screen_file(Screen::Won, WON, ScreenMode::Modal)
            .state_hud(Screen::Playing, HUD)
            // The world stands still under these.
            .pause_in(Screen::Paused)
            .pause_in(Screen::Lost)
            .pause_in(Screen::Won)
            .system(buttons)
            .system(hud)
    }
}

/// What the buttons do, by their `"action"`, whichever screen they are on.
fn buttons(ctx: &mut Ctx) {
    let playing = *ctx.state::<Screen>() == Screen::Playing;
    if playing && ctx.input.action_pressed("pause") {
        ctx.push_state(Screen::Paused);
    }
    for file in [TITLE, PAUSED, LOST, WON] {
        let Some(screen) = ctx.ui.file_screen(file) else {
            continue;
        };
        if ctx.ui.action(screen, "new") {
            new_game(ctx);
        }
        if ctx.ui.action(screen, "options") {
            ctx.open_options(OptionsPage::default());
        }
        if ctx.ui.action(screen, "title") {
            ctx.set_state(Screen::Title);
        }
        if ctx.ui.action(screen, "quit") {
            ctx.quit();
        }
    }
}

fn hud(ctx: &mut Ctx) {
    let run = ctx.world.resource::<Run>().clone();
    let Some(hud) = ctx.ui.file_screen(HUD) else { return };
    ctx.ui.set(hud, "hearts", run.hearts as f32 / HEARTS as f32);
    let crystal = !ctx.world.query::<&Crystal>().is_empty();
    let goal = match (crystal, run.key) {
        (true, _) => "Take the crystal",
        (false, true) => "Open the gate",
        (false, false) => "Find the key",
    };
    ctx.ui.set(hud, "goal", goal);
}
// ANCHOR_END: menus
