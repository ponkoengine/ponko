//! The game's rules, shared by the game (`src/main.rs`) and its tests
//! (`tests/game.rs`).
//!
//! Game logic lives in sim systems, so a headless test (or an agent driving
//! the game through `ponko-mcp`) can run it without a window or GPU.

use ponko::d3::*;
use ponko::options::OptionsPage;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// Numbers to tune without recompiling, loaded from `assets/settings.json`.
/// In debug builds, saving the file changes them in the running game.
#[derive(Serialize, Deserialize)]
pub struct Settings {
    /// How fast the cube turns, in radians per second.
    pub spin_speed: f32,
}

/// Turns its entity around the Y axis at `Settings::spin_speed`. Give the entity a
/// `SmoothMotion` too, so frames between two ticks draw it as far as it is by then.
#[derive(Component, Serialize, Deserialize)]
pub struct Spin;

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
pub fn game() -> Game {
    // Title, window, gravity and first level are in assets/project.json.
    // What is called here counts more than the file.
    Game::from_project(ponko::project!())
        .sim_system(spin)
        .system(controls)
        // Volume, language, graphics and keys as the player left them. Put a
        // type of your own in place of () for settings of the game's.
        .player_settings::<()>()
        // Another window, a controller without battery, a phone call.
        .pause_when_away(PauseWhenAway::default())
        .setup(setup)
}

/// What the player can do, and the keys and controller buttons that do it.
fn bindings() -> ActionMap {
    let mut map = ActionMap::default();
    map.button("pause", (Key::Space, GamepadButton::Start));
    map.button("options", (Key::O, GamepadButton::Select));
    map.button("quit", Key::Escape);
    map
}

fn setup(ctx: &mut Ctx) {
    ctx.assets
        .load_resource::<Settings>(&mut ctx.world, "settings.json");
    ctx.input.set_actions(bindings());
    // What agents can read and change through ponko-mcp: components that
    // derive serde by themselves, resources when they are reflected here.
    ctx.world.reflect_resource::<Settings>();
}

/// Sim system: turns every `Spin` entity.
pub fn spin(ctx: &mut Ctx) {
    let turn = Quat::from_rotation_y(ctx.world.resource::<Settings>().spin_speed * ctx.time.dt());
    ctx.world
        .query::<(&mut Transform, &Spin)>()
        .for_each(|(t, _)| t.rotation = turn * t.rotation);
}

/// Frame system: Space (or Start) pauses the simulation, O (or Select) opens
/// the engine's options page. Escape closes that, and quits the game, but not
/// in a browser, where it leaves fullscreen.
fn controls(ctx: &mut Ctx) {
    if ctx.paused_because().is_some() {
        ctx.gfx
            .draw_text("Paused: press any key", vec2(16.0, 16.0), 28.0, Color::WHITE);
    }
    if ctx.ui.wants_keyboard() {
        return; // the options page has the keys
    }
    if ctx.input.action_pressed("options") {
        ctx.open_options(OptionsPage::default());
    }
    if ctx.input.action_pressed("pause") {
        if ctx.time.is_paused() {
            ctx.time.resume();
        } else {
            ctx.time.pause();
        }
    }
    if cfg!(not(target_arch = "wasm32")) && ctx.input.action_pressed("quit") {
        ctx.quit();
    }
}
