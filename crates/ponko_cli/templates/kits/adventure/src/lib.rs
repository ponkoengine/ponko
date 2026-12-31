//! An adventure in third person: talk to the elder, find three keys, fight
//! the skeletons in the old crypt. The levels, prefabs, menus and numbers
//! are files in `assets`; `ponko editor` opens them.

use ponko::prelude::*;
use ponko::ui::touch::TouchControls;
use ponko::ui::{Ui, UiId};
use serde::{Deserialize, Serialize};

mod boss;
mod effects;
mod enemies;
mod level;
mod menus;
mod player;
mod saves;
mod talk;
mod things;

pub use enemies::{Enemy, Skeleton};
pub use level::Level;
pub use player::Player;
pub use things::Pickup;

// Which project this is, so that cargo doesn't take a copy of it for this one:
// see `.cargo/config.toml`.
const _: Option<&str> = option_env!("PONKO_PROJECT");

/// Where a new run starts.
pub const FIRST_LEVEL: &str = "levels/village.json";
pub const HEARTS: u32 = 5;
/// How many keys the crypt's door wants.
pub const KEYS: u32 = 3;

/// What is on the screen. All but `Title` are put over `Playing`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Screen {
    Title,
    Playing,
    Paused,
    Talking,
    Lost,
    Won,
}

/// What the player has done so far. It goes along from level to level and
/// into the save.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub hearts: u32,
    pub keys: u32,
    pub potions: u32,
    pub coins: u32,
    /// Whether the elder has told what to do.
    pub asked: bool,
    /// Whether the door with the locks is open.
    pub opened: bool,
    pub seconds: f32,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            hearts: HEARTS,
            keys: 0,
            potions: 1,
            coins: 0,
            asked: false,
            opened: false,
            seconds: 0.0,
        }
    }
}

impl Run {
    /// One line that says what to do next.
    pub fn goal(&self) -> String {
        if !self.asked {
            "Talk to the elder at the well".into()
        } else if self.keys < KEYS {
            format!("Find the keys: {} of {KEYS}", self.keys)
        } else if !self.opened {
            "Open the crypt behind the village".into()
        } else {
            "Beat the captain in the crypt".into()
        }
    }

    /// The values of `ui/hud.json`.
    pub fn show_hud(&self, ui: &mut Ui, screen: UiId) {
        for i in 0..HEARTS {
            let picture = if i < self.hearts { "art/heart.png" } else { "art/heart_empty.png" };
            ui.set(screen, &format!("heart{i}"), picture);
        }
        ui.set(screen, "potions", self.potions);
        ui.set(screen, "coins", self.coins);
        ui.set(screen, "goal", self.goal());
    }

    /// The values of `ui/won.json`.
    pub fn show_won(&self, ui: &mut Ui, screen: UiId) {
        ui.set(screen, "coins", self.coins);
        let seconds = self.seconds as u32;
        ui.set(screen, "time", format!("{}:{:02}", seconds / 60, seconds % 60));
    }
}

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
/// Title, window and layers are in `assets/project.json`.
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
        .plugin(enemies::Enemies)
        .plugin(boss::Bosses)
        .plugin(things::Things)
        .plugin(talk::Talking)
        .plugin(effects::Effects)
        .try_setup(setup)
}

fn setup(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.input.set_touch_controls(
        TouchControls::new()
            .stick("move")
            .button("attack", "Hit")
            .button("roll", "Roll")
            .button("use", "Use")
            .corner_button("drink", "Drink")
            .corner_button("pause", "II"),
    );
    ctx.world.insert_resource(Run::default());
    ctx.world.reflect_resource::<Run>();
    // Goes back with the game when time does: the slider beside Pause.
    ctx.world.snapshot_resource::<Run>();
    level::first_screen(ctx)
}
