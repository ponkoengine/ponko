//! Falling Lights: a small game whose title menu, pause menu, options page
//! and HUD are files (`assets/menus/*.json`). The code opens them, gives them
//! values and asks what the player did.
//!
//!   cargo run --example menus
//!
//! Move with the arrow keys, A and D or a gamepad's left stick. Escape
//! pauses. Change one of the files while the game runs and save it: the open
//! screen follows.

use ponko::prelude::*;
use ponko::ui::ScreenMode;
use serde::{Deserialize, Serialize};

const SIZE: Vec2 = vec2(960.0, 600.0);
/// How high the ground is, and how wide the basket.
const GROUND: f32 = 40.0;
const BASKET: Vec2 = vec2(110.0, 18.0);

// ANCHOR: files
const TITLE: &str = "menus/title.json";
const PAUSE: &str = "menus/pause.json";
const OPTIONS: &str = "menus/options.json";
const HUD: &str = "menus/hud.json";
// ANCHOR_END: files

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen {
    Title,
    Playing,
    Paused,
}

struct Round {
    basket: f32,
    lights: Vec<Vec2>,
    caught: u32,
    /// What is left of the ground, 0 to 1.
    ground: f32,
    seconds: f32,
}

impl Default for Round {
    fn default() -> Self {
        Self {
            basket: SIZE.x / 2.0,
            lights: Vec::new(),
            caught: 0,
            ground: 1.0,
            seconds: 0.0,
        }
    }
}

struct Options {
    speed: f32,
    size: usize,
    trails: bool,
    best: u32,
}

// ANCHOR: game
fn main() {
    Game::new("Falling Lights", SIZE.x as u32, SIZE.y as u32)
        .state(Screen::Title)
        .state_screen_file(Screen::Title, TITLE, ScreenMode::Modeless)
        .state_screen_file(Screen::Paused, PAUSE, ScreenMode::Modal)
        .on_enter(Screen::Playing, |ctx: &mut Ctx| {
            ctx.world.insert_resource(Round::default());
            ctx.ui.open_hud(HUD);
        })
        .on_exit(Screen::Playing, |ctx: &mut Ctx| {
            if let Some(hud) = ctx.ui.file_screen(HUD) {
                ctx.ui.close(hud);
            }
        })
        .setup(setup)
        .sim_system(play)
        .system(menus)
        .system(options)
        .system(draw)
        .run();
}
// ANCHOR_END: game

fn setup(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::hex(0x10182b));
    let mut keys = ActionMap::default();
    keys.axis2(
        "move",
        (
            [Key::Left, Key::Right, Key::Up, Key::Down],
            [Key::A, Key::D, Key::W, Key::S],
            GamepadStick::Left,
        ),
    );
    keys.button("pause", (Key::Escape, Key::P, GamepadButton::Start));
    ctx.input.set_actions(keys);
    ctx.world.insert_resource(Round::default());
    ctx.world.insert_resource(Options {
        speed: 0.4,
        size: 1,
        trails: true,
        best: 0,
    });
}

// ANCHOR: menus
/// Frame system: what the menus and the HUD show, and what was pressed.
fn menus(ctx: &mut Ctx) {
    let best = ctx.world.resource::<Options>().best;
    if let Some(title) = ctx.ui.file_screen(TITLE) {
        ctx.ui.set(title, "best", best);
        ctx.ui.set(title, "played", best > 0);
        if ctx.ui.action(title, "options") {
            ctx.ui.open(OPTIONS, ScreenMode::Modal);
        }
        if ctx.ui.action(title, "quit") {
            ctx.quit();
        }
        if ctx.ui.action(title, "play") {
            ctx.set_state(Screen::Playing);
        }
    }
    let round = ctx.world.resource::<Round>();
    if let Some(hud) = ctx.ui.file_screen(HUD) {
        let low = round.ground < 0.35;
        ctx.ui.set(hud, "health", round.ground);
        ctx.ui.set(hud, "low", low);
        ctx.ui
            .set(hud, "health_color", Color::hex(if low { 0xff5a4f } else { 0x5fd08a }));
        ctx.ui.set(hud, "caught", round.caught);
        ctx.ui.set(hud, "seconds", round.seconds);
    }
    // "Continue" and Escape close the pause menu, and with it the state.
    if let Some(pause) = ctx.ui.file_screen(PAUSE) {
        ctx.ui.set(pause, "caught", round.caught);
        if ctx.ui.action(pause, "options") {
            ctx.ui.open(OPTIONS, ScreenMode::Modal);
        }
        if ctx.ui.action(pause, "title") {
            ctx.set_state(Screen::Title);
        }
    }
    if *ctx.state::<Screen>() == Screen::Playing && ctx.input.action_pressed("pause") {
        ctx.push_state(Screen::Paused);
    }
}
// ANCHOR_END: menus

// ANCHOR: options
/// Frame system: the options page, from wherever it was opened.
fn options(ctx: &mut Ctx) {
    let Some(page) = ctx.ui.file_screen(OPTIONS) else {
        return;
    };
    let ui = &mut ctx.ui;
    let options = ctx.world.resource_mut::<Options>();
    ui.set(page, "speed", options.speed);
    ui.set(page, "size", options.size);
    ui.set(page, "trails", options.trails);
    // What the player changed, by its action; the node has the new value.
    let mut changed = |name| ui.action(page, name).then(|| ui.find_in(page, name)).flatten();
    let [speed, size, trails] = ["speed", "size", "trails"].map(&mut changed);
    if let Some(speed) = speed {
        options.speed = ui.value(speed).unwrap_or(0.5);
    }
    if let Some(size) = size {
        options.size = ui.selected(size).unwrap_or(1);
        ui.set_scale([0.85, 1.0, 1.3][options.size.min(2)]);
    }
    if let Some(trails) = trails {
        options.trails = ui.value(trails) == Some(1.0);
    }
}
// ANCHOR_END: options

/// Sim system: the lights fall, the basket catches them.
fn play(ctx: &mut Ctx) {
    if *ctx.state::<Screen>() != Screen::Playing {
        return;
    }
    let (dt, steer) = (ctx.time.dt(), ctx.input.action_axis2("move").x);
    let mut rng = ctx.random().stream(0);
    let speed = 120.0 + 260.0 * ctx.world.resource::<Options>().speed;
    let round = ctx.world.resource_mut::<Round>();
    round.seconds += dt;
    round.basket = (round.basket + steer * 620.0 * dt).clamp(BASKET.x / 2.0, SIZE.x - BASKET.x / 2.0);
    if rng.chance(dt * 1.6) {
        round.lights.push(vec2(rng.range(30.0, SIZE.x - 30.0), -10.0));
    }
    let (basket, floor) = (round.basket, SIZE.y - GROUND);
    let (mut caught, mut missed) = (0, 0);
    round.lights.retain_mut(|light| {
        light.y += speed * dt;
        let in_basket = light.y > floor - BASKET.y && (light.x - basket).abs() < BASKET.x / 2.0;
        caught += u32::from(in_basket);
        missed += u32::from(!in_basket && light.y > floor);
        !in_basket && light.y <= floor
    });
    round.caught += caught;
    round.ground -= 0.1 * missed as f32;
    if round.ground <= 0.0 {
        let caught = round.caught;
        let options = ctx.world.resource_mut::<Options>();
        options.best = options.best.max(caught);
        ctx.set_state(Screen::Title);
    }
}

fn draw(ctx: &mut Ctx) {
    let round = ctx.world.resource::<Round>();
    let trails = ctx.world.resource::<Options>().trails;
    let floor = SIZE.y - GROUND;
    let gfx = &mut ctx.gfx;
    gfx.draw_rect(Rect::new(0.0, floor, SIZE.x, GROUND), Color::hex(0x23314f));
    for &light in &round.lights {
        for step in 1..=if trails { 6 } else { 0 } {
            let glow = Color::hex(0xffd479).with_alpha(0.3 / step as f32);
            gfx.draw_circle(light - vec2(0.0, 9.0 * step as f32), 9.0 - step as f32, glow);
        }
        gfx.draw_circle(light, 9.0, Color::hex(0xffe6a8));
    }
    let basket = Rect::new(round.basket - BASKET.x / 2.0, floor - BASKET.y, BASKET.x, BASKET.y);
    gfx.draw_rect(basket, Color::hex(0x8fb4ff));
}
