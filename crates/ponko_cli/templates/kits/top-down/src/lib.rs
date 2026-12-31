//! A shooter seen from above: aim, shoot and dash through waves of slimes,
//! wasps and mushrooms. The levels, prefabs, menus and numbers are files in
//! `assets`; `ponko editor` opens them.

use ponko::prelude::*;
use ponko::ui::touch::TouchControls;
use ponko::ui::{Ui, UiId};
use serde::{Deserialize, Serialize};

mod boss;
mod effects;
mod enemies;
mod level;
mod map;
mod menus;
mod player;
mod saves;
mod shots;
mod things;
mod waves;
mod ways;

pub use enemies::Enemy;
pub use level::Level;
pub use player::Player;
pub use things::Pickup;
pub use waves::Waves;

// Which project this is, so that cargo doesn't take a copy of it for this one:
// see `.cargo/config.toml`.
const _: Option<&str> = option_env!("PONKO_PROJECT");

/// Where a new run starts.
pub const FIRST_LEVEL: &str = "levels/garden.json";
pub const HEARTS: u32 = 5;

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
    pub seconds: f32,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            hearts: HEARTS,
            gems: 0,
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
    }

    /// The values of `ui/won.json`.
    pub fn show_won(&self, ui: &mut Ui, screen: UiId) {
        ui.set(screen, "gems", self.gems);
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
        .plugin(ways::WaysPlugin)
        .plugin(shots::Shots)
        .plugin(enemies::Enemies)
        .plugin(boss::Bosses)
        .plugin(waves::WavesPlugin)
        .plugin(things::Things)
        .plugin(map::Map)
        .plugin(effects::Effects)
        .try_setup(setup)
}

fn setup(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.input.set_touch_controls(
        TouchControls::new()
            .stick("move")
            .stick("aim")
            .button("dash", "Dash")
            .corner_button("pause", "II"),
    );
    ctx.world.insert_resource(Run::default());
    ctx.world.reflect_resource::<Run>();
    // Goes back with the game when time does: the slider beside Pause.
    ctx.world.snapshot_resource::<Run>();
    ctx.world.insert_resource(d2::FollowCamera::default().with_dead_zone(vec2(12.0, 8.0)));
    // What stands lower on the screen covers what is further up.
    ctx.gfx.set_y_sort(0.0, true);
    level::first_screen(ctx)
}
