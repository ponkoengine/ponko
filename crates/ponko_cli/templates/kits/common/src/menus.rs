//! The menus: title, pause, lost and won. How they look is in `assets/ui`;
//! what their buttons do is here.

use ponko::options::OptionsPage;
use ponko::prelude::*;
use ponko::ui::ScreenMode;

use crate::{Run, Screen, level, saves};

const TITLE: &str = "ui/title.json";
const PAUSED: &str = "ui/paused.json";
const LOST: &str = "ui/lost.json";
const WON: &str = "ui/won.json";
const HUD: &str = "ui/hud.json";

pub struct Menus;

impl Plugin for Menus {
    fn build(&self, game: Game) -> Game {
        game.state_screen_file(Screen::Title, TITLE, ScreenMode::Modeless)
            .state_hud(Screen::Playing, HUD)
            .state_screen_file(Screen::Paused, PAUSED, ScreenMode::Modal)
            .state_screen_file(Screen::Lost, LOST, ScreenMode::Modal)
            .state_screen_file(Screen::Won, WON, ScreenMode::Modal)
            // The world stands still under these.
            .pause_in(Screen::Paused)
            .pause_in(Screen::Lost)
            .pause_in(Screen::Won)
            // Another window, a controller without battery, a phone call.
            .pause_when_away(PauseWhenAway::default().state(Screen::Playing, Screen::Paused))
            .system(pause_key)
            .system(buttons)
            .system(values)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.ui.load_theme("ui/main.theme.json");
    }
}

fn pause_key(ctx: &mut Ctx) {
    let playing = *ctx.state::<Screen>() == Screen::Playing;
    if playing && ctx.input.action_pressed("pause") && !ctx.wipe_covers() {
        ctx.push_state(Screen::Paused);
    }
}

/// What the buttons do, by their `"action"`, on whichever screen they are.
/// A button with `"closes_screen": true` needs nothing here.
fn buttons(ctx: &mut Ctx) {
    for file in [TITLE, PAUSED, LOST, WON] {
        let Some(screen) = ctx.ui.file_screen(file) else {
            continue;
        };
        if ctx.ui.action(screen, "new") {
            level::new_run(ctx);
        }
        if ctx.ui.action(screen, "continue") {
            level::continue_run(ctx);
        }
        if ctx.ui.action(screen, "last_save") {
            level::last_save(ctx);
        }
        if ctx.ui.action(screen, "load") {
            saves::open(ctx);
        }
        if ctx.ui.action(screen, "options") {
            ctx.open_options(OptionsPage::default());
        }
        if ctx.ui.action(screen, "title") {
            level::back_to_title(ctx);
        }
        if ctx.ui.action(screen, "quit") {
            ctx.quit();
        }
    }
}

/// What the screens show: each `{name}` in their files gets its value here.
fn values(ctx: &mut Ctx) {
    if let Some(title) = ctx.ui.file_screen(TITLE) {
        let saved = saves::is_there(ctx);
        ctx.ui.set(title, "saved", saved);
        // A page in a browser can't close itself.
        ctx.ui.set(title, "can_quit", cfg!(not(target_arch = "wasm32")));
    }
    let run = ctx.world.resource::<Run>().clone();
    if let Some(hud) = ctx.ui.file_screen(HUD) {
        run.show_hud(&mut ctx.ui, hud);
    }
    if let Some(won) = ctx.ui.file_screen(WON) {
        run.show_won(&mut ctx.ui, won);
    }
}
