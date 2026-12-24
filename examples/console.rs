//! A developer console with commands and a variable of the game's own.
//!
//! Run with: `cargo run --example console`
//!
//! Press F8 (Fn+F8 on many laptops) and type:
//!
//! - `spawn 50`: more crabs
//! - `crabs.speed 3`: faster ones; `crabs.speed` alone says how fast
//! - `clear`: no crabs
//! - `help`: everything there is
//!
//! Tab completes a name, Up brings back the last line, Escape closes the
//! console and, with the console closed, quits.

use ponko::console::{Console, ConsoleArg, ConsoleType, ConsoleValue};
use ponko::d2::{Sprite, Transform};
use ponko::prelude::*;
use ponko::ui::UiLayout;

const WIDTH: f32 = 960.0;
const HEIGHT: f32 = 540.0;

#[derive(Component)]
struct Crab {
    way: Vec2,
}

fn spawn(ctx: &mut Ctx, count: usize) {
    let texture = ctx.gfx.load_texture("crab.png");
    let mut random = ctx.random().stream(0);
    for _ in 0..count {
        let at = vec2(random.range(40.0, WIDTH - 40.0), random.range(90.0, HEIGHT - 40.0));
        let way = random.unit_vec2() * random.range(60.0, 140.0);
        ctx.world.spawn((Transform::at(at), Sprite::new(texture), Crab { way }));
    }
}

// ANCHOR: console
fn add_console(game: Game) -> Game {
    game.console_variable("crabs.speed", "How fast the crabs walk", ConsoleValue::Float(1.0))
        .console_command(
            "spawn",
            "More crabs",
            &[ConsoleArg::new("count", ConsoleType::Integer)],
            |ctx, args| {
                let &[ConsoleValue::Integer(count @ 0..=5000)] = args else {
                    return Err(Error::new(ErrorKind::Invalid, "0 to 5000 crabs at a time"));
                };
                spawn(ctx, count as usize);
                Ok(format!("{count} more"))
            },
        )
        .console_command("clear", "Takes all crabs away", &[], |ctx, _| {
            let crabs: Vec<Entity> = ctx.world.query::<Entity>().filter::<With<Crab>>().iter().collect();
            for &crab in &crabs {
                ctx.world.despawn(crab);
            }
            Ok(format!("{} crabs are gone", crabs.len()))
        })
        // On in a release build too, where it is off otherwise.
        .developer_console(true)
}
// ANCHOR_END: console

fn setup(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::hex(0xe8d29a));
    let root = ctx.ui.root().layout(UiLayout::auto().padding(12.0)).id();
    ctx.ui.label(root, "Press F8 and type: spawn 50");
    ctx.ui.show_hud(root);
    // What the console can do, code can too.
    Console::run(ctx, "spawn 12").expect("the command is above");
}

fn walk(ctx: &mut Ctx) {
    let speed = match ctx.console.value("crabs.speed") {
        Some(&ConsoleValue::Float(speed)) => speed as f32,
        _ => 1.0,
    };
    let dt = ctx.time.dt();
    for (t, crab) in ctx.world.query::<(&mut Transform, &mut Crab)>().iter() {
        t.position += crab.way * speed * dt;
        if !(20.0..WIDTH - 20.0).contains(&t.position.x) {
            crab.way.x = -crab.way.x;
        }
        if !(20.0..HEIGHT - 20.0).contains(&t.position.y) {
            crab.way.y = -crab.way.y;
        }
        t.position = t.position.clamp(Vec2::splat(20.0), vec2(WIDTH, HEIGHT) - 20.0);
    }
}

fn quit(ctx: &mut Ctx) {
    // Keys belong to the console while it is open.
    if ctx.input.key_pressed(Key::Escape) && !ctx.ui.wants_keyboard() {
        ctx.quit();
    }
}

fn main() {
    let game = Game::new("Ponko: a developer console", WIDTH as u32, HEIGHT as u32);
    add_console(game).setup(setup).sim_system(walk).system(quit).run();
}
