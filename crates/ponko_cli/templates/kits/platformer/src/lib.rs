//! A platformer: run, jump, climb walls and dash through three levels to the
//! toad on top of the tower. The levels, prefabs, menus and numbers are files
//! in `assets`; `ponko editor` opens them.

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
mod things;

pub use level::Level;
pub use player::Player;
pub use things::Coin;

/// Where a new run starts.
pub const FIRST_LEVEL: &str = "levels/meadow.json";
pub const HEARTS: u32 = 4;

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
    pub coins: u32,
    pub seconds: f32,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            hearts: HEARTS,
            coins: 0,
            seconds: 0.0,
        }
    }
}

impl Run {
    /// The values of `ui/hud.json`.
    pub fn show_hud(&self, ui: &mut Ui, screen: UiId) {
        for i in 0..HEARTS {
            let full = i < self.hearts;
            ui.set(screen, &format!("heart{i}"), if full { "art/heart.png" } else { "art/heart_empty.png" });
        }
        ui.set(screen, "coins", self.coins);
    }

    /// The values of `ui/won.json`.
    pub fn show_won(&self, ui: &mut Ui, screen: UiId) {
        ui.set(screen, "coins", self.coins);
        let seconds = self.seconds as u32;
        ui.set(screen, "time", format!("{}:{:02}", seconds / 60, seconds % 60));
    }
}

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
/// Title, window, gravity and layers are in `assets/project.json`.
pub fn game() -> Game {
    Game::from_project(ponko::project!())
        .player_settings::<()>()
        .state(Screen::Title)
        .plugin(level::Levels)
        .plugin(menus::Menus)
        .plugin(player::Players)
        .plugin(enemies::Enemies)
        .plugin(boss::Bosses)
        .plugin(things::Things)
        .plugin(effects::Effects)
        .try_setup(setup)
}

fn setup(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.input.set_actions(keys());
    ctx.input.set_touch_controls(
        TouchControls::new()
            .stick("move")
            .button("jump", "Jump")
            .button("dash", "Dash")
            .corner_button("pause", "II"),
    );
    ctx.world.insert_resource(Run::default());
    ctx.world.reflect_resource::<Run>();
    ctx.world.insert_resource(
        d2::FollowCamera::default()
            .with_look_ahead(vec2(26.0, 0.0))
            .with_dead_zone(vec2(8.0, 28.0)),
    );
    level::first_screen(ctx)
}

/// What the player can do, and the keys and buttons that do it.
fn keys() -> ActionMap {
    use GamepadButton::{RightTrigger, South, Start, West};
    let mut map = ActionMap::default();
    map.move2d("move"); // WASD, the arrow keys, the left stick and the d-pad
    map.button("jump", (Key::Space, Key::Z, South));
    map.button("dash", (Key::LeftShift, Key::X, West, RightTrigger));
    map.button("pause", (Key::Escape, Key::P, Start));
    map
}
