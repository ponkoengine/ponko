//! The game's rules, shared by the game (`src/main.rs`) and its tests
//! (`tests/game.rs`).
//!
//! The rules live in sim systems that read named actions, so a headless test
//! (or an agent driving the game through `ponko-mcp`) can press the same keys
//! and play the game without a window.

use ponko::options::OptionsPage;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

// Which project this is, so that cargo doesn't take a copy of it for this one:
// see `.cargo/config.toml`.
const _: Option<&str> = option_env!("PONKO_PROJECT");

/// The size of the playing field, in world units. A window of any size, and a
/// phone, shows all of it.
pub const ARENA: Vec2 = Vec2::new(800.0, 600.0);
/// The size of the player's square, in world units.
pub const PLAYER_SIZE: f32 = 40.0;

/// Numbers to tune without recompiling, loaded from `assets/settings.json`.
/// In debug builds, saving the file changes them in the running game.
#[derive(Serialize, Deserialize)]
pub struct Settings {
    /// How fast the player moves, in world units per second.
    pub speed: f32,
}

/// The entity the player controls. Give it to one with a `Sprite`, and with a
/// `SmoothMotion`, so frames between two ticks draw it where it is by then.
#[derive(Component, Serialize, Deserialize)]
pub struct Player;

/// Something to collect. Any entity with a place can be one.
#[derive(Component, Serialize, Deserialize)]
pub struct Coin {
    /// How much it adds to the score.
    pub value: u32,
}

impl Default for Coin {
    fn default() -> Self {
        Self { value: 1 }
    }
}

/// The coins collected so far.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Score(pub u32);

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
pub fn game() -> Game {
    // The keys of the actions are in assets/input.json: the editor's page
    // Controls changes them.
    // Title, window, gravity and first level are in assets/project.json. A
    // game seen from above wants "gravity": [0, 0]; pixel art, "pixel_art":
    // [320, 180] in "window". What is called here counts more than the file.
    // The editor's Play begins in the level that is open there. Once the game
    // has a title menu, .state(Screen::Title).play_from(Screen::Playing) goes
    // past it: https://ponko.dev/guide/states.html
    Game::from_project(ponko::project!())
        // While you make it, F10 saves the last ten seconds as a GIF in clips/.
        .clip_key(Key::F10)
        .sim_system(movement)
        .sim_system(collect)
        .system(menus)
        .system(draw)
        // Volume, language, text size and keys as the player left them. Put
        // a type of your own in place of () for settings of the game's.
        .player_settings::<()>()
        // Another window, a controller without battery, a phone call.
        .pause_when_away(PauseWhenAway::default())
        .setup(setup)
}

fn setup(ctx: &mut Ctx) {
    ctx.assets
        .load_resource::<Settings>(&mut ctx.world, "settings.json");
    ctx.world.insert_resource(Score::default());
    // What agents can read and change through ponko-mcp: components that
    // derive serde by themselves, resources when they are reflected here.
    ctx.world.reflect_resource::<Settings>();
    ctx.world.reflect_resource::<Score>();
    // Goes back with the game when time does (the editor's slider).
    ctx.world.snapshot_resource::<Score>();
}

/// Sim system: the `move` action moves the player, inside the arena.
pub fn movement(ctx: &mut Ctx) {
    if ctx.options_open() {
        return; // the arrow keys are for the page
    }
    let step = ctx.input.action_axis2("move").clamp_length_max(1.0)
        * ctx.world.resource::<Settings>().speed
        * ctx.time.dt();
    let half = Vec2::splat(PLAYER_SIZE / 2.0);
    ctx.world
        .query::<(&mut ponko::d2::Transform, &Player)>()
        .for_each(|(t, _)| {
            t.position = (t.position + step).clamp(half, ARENA - half);
        });
}

/// Sim system: takes the coins the player touches.
pub fn collect(ctx: &mut Ctx) {
    let mut players = Vec::new();
    ctx.world
        .query::<(&ponko::d2::Transform, &Player)>()
        .for_each(|(t, _)| players.push(t.position));
    let mut taken = Vec::new();
    ctx.world
        .query::<(Entity, &ponko::d2::Transform, &Coin)>()
        .for_each(|(coin, t, c)| {
            if players.iter().any(|p| p.distance(t.position) < PLAYER_SIZE) {
                taken.push((coin, c.value));
            }
        });
    for (coin, value) in taken {
        ctx.world.resource_mut::<Score>().0 += value;
        // No coin any more, only its picture, which rises and fades.
        ctx.world.remove::<Coin>(coin);
        let rise = Tween::move_by(vec2(0.0, -24.0)).seconds(0.3);
        let fade = Tween::alpha(0.0).seconds(0.3);
        ctx.world.tween(coin, rise.with(fade).then_despawn());
    }
}

/// Frame system: O (or Start) opens the engine's options page. Escape closes
/// it, and quits the game, but not in a browser, where it leaves fullscreen.
fn menus(ctx: &mut Ctx) {
    if ctx.ui.wants_keyboard() {
        return; // the page has the keys
    }
    if ctx.input.action_pressed("options") {
        ctx.open_options(OptionsPage::default());
    }
    if cfg!(not(target_arch = "wasm32")) && ctx.input.action_pressed("quit") {
        ctx.quit();
    }
}

/// Frame system: points the camera, and draws the score and a hint. The
/// engine draws the sprites.
fn draw(ctx: &mut Ctx) {
    // The whole field, as large as fits, clear of a phone's notch.
    let room = ctx.window.safe_area();
    ctx.camera.fit(Rect::new(0.0, 0.0, ARENA.x, ARENA.y), room);
    let corner = room.min + Vec2::splat(16.0);
    let score = format!("Coins: {}", ctx.world.resource::<Score>().0);
    ctx.gfx.draw_text(&score, corner + vec2(0.0, 28.0), 28.0, Color::WHITE);
    let hint = if cfg!(target_arch = "wasm32") {
        "Arrow keys, WASD or a controller to move, O for options"
    } else {
        "Arrow keys, WASD or a controller to move, O for options, Escape to quit"
    };
    // Smaller where the window is too narrow for it.
    let width = ctx.gfx.measure_text(hint, 20.0).x;
    let size = 20.0 * ((room.size().x - 32.0) / width).clamp(0.0, 1.0);
    ctx.gfx.draw_text(hint, corner, size, Color::WHITE);
    if ctx.paused_because().is_some() {
        ctx.gfx
            .draw_text("Paused: press any key", corner + vec2(0.0, 72.0), 28.0, Color::WHITE);
    }
}
