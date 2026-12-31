//! A quiet break-in, seen through the player's eyes: take the gems, open
//! the doors, and don't let the guards hear you. The levels, prefabs, menus
//! and numbers are files in `assets`; `ponko editor` opens them.

use ponko::prelude::*;
use ponko::ui::touch::TouchControls;
use ponko::ui::{Ui, UiId};
use serde::{Deserialize, Serialize};

mod effects;
mod guards;
mod hands;
mod level;
mod menus;
mod player;
mod saves;
mod steps;
mod things;

pub use guards::Guard;
pub use level::Level;
pub use player::Player;
pub use things::{Door, Gem};

// Which project this is, so that cargo doesn't take a copy of it for this one:
// see `.cargo/config.toml`.
const _: Option<&str> = option_env!("PONKO_PROJECT");

/// Where a new run starts.
pub const FIRST_LEVEL: &str = "levels/cellar.json";
pub const HEARTS: u32 = 3;

/// What is on the screen. `Paused`, `Lost` and `Won` are put over `Playing`.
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
#[serde(default)]
pub struct Run {
    pub hearts: u32,
    pub gems: u32,
    pub keys: u32,
    pub seconds: f32,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            hearts: HEARTS,
            gems: 0,
            keys: 0,
            seconds: 0.0,
        }
    }
}

impl Run {
    /// The values of `ui/hud.json`.
    pub fn show_hud(&self, ui: &mut Ui, screen: UiId) {
        for i in 0..HEARTS {
            let picture = if i < self.hearts { "art/heart.png" } else { "art/heart_empty.png" };
            ui.set(screen, &format!("heart{i}"), picture);
        }
        ui.set(screen, "gems", self.gems);
        ui.set(screen, "keys", self.keys);
        ui.set(screen, "has_key", self.keys > 0);
    }

    /// The values of `ui/won.json`.
    pub fn show_won(&self, ui: &mut Ui, screen: UiId) {
        ui.set(screen, "gems", self.gems);
        let seconds = self.seconds as u32;
        ui.set(screen, "time", format!("{}:{:02}", seconds / 60, seconds % 60));
    }
}

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
/// Title, window and keys are in `assets/project.json`.
pub fn game() -> Game {
    Game::from_project(ponko::project!())
        // While you make it, F10 saves the last ten seconds as a GIF in clips/.
        .clip_key(Key::F10)
        .player_settings::<()>()
        .state(Screen::Title)
        .plugin(level::Levels)
        .plugin(menus::Menus)
        .plugin(saves::Saves)
        .plugin(player::Players)
        .plugin(steps::Steps)
        .plugin(hands::Hands)
        .plugin(guards::Guards)
        .plugin(things::Things)
        .plugin(effects::Effects)
        .try_setup(setup)
}

fn setup(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.input.set_touch_controls(
        TouchControls::new()
            .stick("move")
            .button("use", "Use")
            .button("throw", "Throw")
            .button("jump", "Jump")
            .button("crouch", "Crouch")
            .corner_button("torch", "Torch")
            .corner_button("pause", "II"),
    );
    ctx.world.insert_resource(Run::default());
    ctx.world.reflect_resource::<Run>();
    // Goes back with the game when time does: the slider beside Pause.
    ctx.world.snapshot_resource::<Run>();
    level::first_screen(ctx)
}
