//! The game's rules, shared by the game (`src/main.rs`) and its tests
//! (`tests/game.rs`).
//!
//! The rules live in sim systems that read an [`Intent`] instead of the
//! keyboard, so a headless test (or an agent driving the game through
//! `ponko-mcp`) can play the game without a window.

use ponko::crash::CrashReports;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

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

/// Where the player wants to go this tick, -1 to 1 on each axis. The
/// `move` action sets it in a window; tests and agents set it directly.
#[derive(Default, Serialize, Deserialize)]
pub struct Intent(pub Vec2);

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
#[derive(Default, Serialize, Deserialize)]
pub struct Score(pub u32);

/// The level the game starts with, made in the editor (`ponko editor`).
/// The editor's Play sets `PONKO_LEVEL` to the level it has open.
pub const LEVEL: &str = "levels/main.json";

/// The window title (and the name agents see).
pub const TITLE: &str = "{{project-name}}";

/// The whole game, ready to `run()` in a window or `run_headless(ticks)`.
pub fn game() -> Game {
    Game::new(TITLE, ARENA.x as u32, ARENA.y as u32)
        // The folder of the player's saves and crash reports: keep it once
        // the game is out.
        .app_id("{{project-name}}")
        .crash_reports(CrashReports::default().game_version(env!("CARGO_PKG_VERSION")))
        // Bodies (a `RigidBody` and a `Collider`, added in the editor) fall
        // down the screen. A game seen from above wants `Vec2::ZERO`.
        .physics(vec2(0.0, 980.0))
        // Pixel art? Add `.pixel_art(320, 180)`: sharp pixels, all the same
        // size, 320 x 180 of them in a window of any size.
        .sim_system(movement)
        .sim_system(collect)
        .system(read_input)
        .system(draw)
        .setup(setup)
}

/// What the player can do, and the keys and controller buttons that do it.
fn bindings() -> ActionMap {
    let mut map = ActionMap::default();
    map.move2d("move"); // WASD, the arrow keys, a controller's left stick and d-pad
    map.button("quit", Key::Escape);
    map
}

fn setup(ctx: &mut Ctx) {
    ctx.assets
        .load_resource::<Settings>(&mut ctx.world, "settings.json");
    ctx.world.insert_resource(Intent::default());
    ctx.world.insert_resource(Score::default());
    ctx.input.set_actions(bindings());
    // What agents can read and change through ponko-mcp: components that
    // derive serde by themselves, resources when they are reflected here.
    ctx.world.reflect_resource::<Settings>();
    ctx.world.reflect_resource::<Intent>();
    ctx.world.reflect_resource::<Score>();
    let level = std::env::var("PONKO_LEVEL").unwrap_or_else(|_| LEVEL.to_string());
    if let Err(error) = ctx.load_scene(&level) {
        panic!("can't load the level: {error}");
    }
}

/// Sim system: moves the player by the intent, inside the arena.
pub fn movement(ctx: &mut Ctx) {
    let step = ctx.world.resource::<Intent>().0.clamp_length_max(1.0)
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
        ctx.world.despawn(coin);
    }
}

/// Frame system: the `move` action sets the intent. Escape quits, but not in a
/// browser, where it leaves fullscreen.
fn read_input(ctx: &mut Ctx) {
    ctx.world.resource_mut::<Intent>().0 = ctx.input.action_axis2("move");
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
        "Arrow keys, WASD or a controller to move"
    } else {
        "Arrow keys, WASD or a controller to move, Escape to quit"
    };
    // Smaller where the window is too narrow for it.
    let width = ctx.gfx.measure_text(hint, 20.0).x;
    let size = 20.0 * ((room.size().x - 32.0) / width).clamp(0.0, 1.0);
    ctx.gfx.draw_text(hint, corner, size, Color::WHITE);
}
