//! The game's rules, shared by the game (`src/main.rs`) and its tests
//! (`tests/game.rs`).
//!
//! Game logic lives in sim systems, so a headless test (or an agent driving
//! the game through `ponko-mcp`) can run it without a window or GPU.

use ponko::d3::*;
use ponko::crash::CrashReports;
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

/// The level the game starts with, made in the editor (`ponko editor`).
/// The editor's Play sets `PONKO_LEVEL` to the level it has open.
pub const LEVEL: &str = "levels/main.json";

/// The window title (and the name agents see).
pub const TITLE: &str = "{{project-name}}";

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
pub fn game() -> Game {
    Game::new(TITLE, 1280, 720)
        // The folder of the player's saves and crash reports: keep it once
        // the game is out.
        .app_id("{{project-name}}")
        .crash_reports(CrashReports::default().game_version(env!("CARGO_PKG_VERSION")))
        // Bodies (a `RigidBody3D` and a `Collider3D`, added in the editor)
        // fall. The simulation runs at 50 ticks a second with it.
        .physics3d(vec3(0.0, -9.81, 0.0))
        .sim_system(spin)
        .system(controls)
        .setup(setup)
}

/// What the player can do, and the keys and controller buttons that do it.
fn bindings() -> ActionMap {
    let mut map = ActionMap::default();
    map.button("pause", (Key::Space, GamepadButton::Start));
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

    ctx.scene3d.camera.position = vec3(3.0, 2.5, 4.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    ctx.scene3d.lighting.sun_direction = vec3(-0.6, -1.0, -0.4);

    let level = std::env::var("PONKO_LEVEL").unwrap_or_else(|_| LEVEL.to_string());
    if let Err(error) = ctx.load_scene(&level) {
        panic!("can't load the level: {error}");
    }
}

/// Sim system: turns every `Spin` entity.
pub fn spin(ctx: &mut Ctx) {
    let turn = Quat::from_rotation_y(ctx.world.resource::<Settings>().spin_speed * ctx.time.dt());
    ctx.world
        .query::<(&mut Transform, &Spin)>()
        .for_each(|(t, _)| t.rotation = turn * t.rotation);
}

/// Frame system: Space (or Start) pauses the simulation, Escape quits, but
/// not in a browser, where it leaves fullscreen.
fn controls(ctx: &mut Ctx) {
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
