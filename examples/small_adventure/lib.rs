//! A small adventure in third person. The guide's page "A small 3D
//! adventure" builds it, one plugin a step.

// ANCHOR: head
use ponko::prelude::*;
use serde::{Deserialize, Serialize};
// ANCHOR_END: head

pub mod enemies;
pub mod menus;
pub mod parts;
pub mod player;
pub mod saves;
pub mod sounds;
pub mod things;

// ANCHOR: run
/// Where a new game starts.
pub const FIRST_LEVEL: &str = "adventure/levels/meadow.json";
pub const HEARTS: u32 = 3;

/// What is on the screen. All but `Title` are put over `Playing`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Screen {
    Title,
    Playing,
    Paused,
    Lost,
    Won,
}

/// What the player has done so far. It goes along from level to level and
/// into the save.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub hearts: u32,
    pub key: bool,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            hearts: HEARTS,
            key: false,
        }
    }
}

/// What just happened. The rules send it; sounds and sparks follow from it.
#[derive(Clone, Copy, Debug)]
pub enum Happened {
    Pulse(Vec3),
    Took(Vec3),
    Opened(Vec3),
    Locked(Vec3),
    Hit(Vec3),
    Hurt(Vec3),
}
// ANCHOR_END: run

// ANCHOR: game
/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
pub fn game() -> Game {
    // Title, window, gravity, keys and the first level are in the file.
    Game::from_project(ponko::project!("assets/adventure/project.json"))
        .player_settings::<()>() // volume, language, graphics, keys
        .state(Screen::Title)
        .play_from(Screen::Playing) // Play in the editor goes past the title
        .plugin(player::Players)
        .plugin(things::Things)
        .plugin(enemies::Enemies)
        .plugin(menus::Menus)
        .plugin(sounds::Sounds)
        .plugin(saves::Saves)
        .setup(|ctx: &mut Ctx| {
            ctx.world.insert_resource(Run::default());
            ctx.world.reflect_resource::<Run>(); // so that saves hold it
        })
}
// ANCHOR_END: game

// ANCHOR: enter
/// Goes to another level, behind a circle that closes and opens. A level the
/// player was in before is as they left it.
pub fn enter(ctx: &mut Ctx, level: &str) {
    let level = level.to_string();
    ctx.wipe(ScreenWipe::circle(0.4), move |ctx| {
        match ctx.go_to_level(&level, default()) {
            Ok(()) => ctx.set_state(Screen::Playing),
            Err(e) => ponko::error!("{e}"),
        }
    });
}

/// Starts from the beginning.
pub fn new_game(ctx: &mut Ctx) {
    ctx.world.insert_resource(Run::default());
    ctx.forget_levels();
    enter(ctx, FIRST_LEVEL);
}
// ANCHOR_END: enter
