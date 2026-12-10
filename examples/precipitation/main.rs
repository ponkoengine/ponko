//! Rain and snow round the camera: a camera circling fast over a field of
//! blocks and a shelter, under the sky kit, through a day on fast forward.
//! The particles stay continuous however the camera moves, none fall under
//! the shelter's roof (a cover grid), and the ground darkens as it gets wet
//! and whitens as snow settles (game code reading `ctx.scene3d.weather`).
//!
//! R rain, S snow, 0 stops it (gradually); 1, 2, 3 light, medium and heavy;
//! W turns the wind on and off; Space holds the clock; Escape quits.
//!
//!   `cargo run --release --example precipitation --features 3d`
//!
//! For measuring, `KIND=rain|snow|none`, `INTENSITY=0.25` and `STILL=1`
//! (a fixed camera, the clock held at noon) start it that way, at once:
//! `PONKO_BENCH=600 KIND=rain INTENSITY=1 STILL=1 cargo run --release
//! --example precipitation --features 3d`.

mod scene;

use ponko::prelude::*;

fn main() {
    let start = scene::Start::from_env();
    let demo = std::rc::Rc::new(std::cell::RefCell::new(None::<scene::Demo>));
    let state = demo.clone();
    Game::new("Ponko: rain and snow", 1920, 1080)
        .setup(move |ctx| {
            *state.borrow_mut() = Some(scene::setup(ctx, start));
        })
        .system(move |ctx: &mut Ctx| {
            if ctx.input.key_pressed(Key::Escape) {
                ctx.quit();
            }
            if let Some(demo) = demo.borrow_mut().as_mut() {
                scene::update(ctx, demo);
            }
        })
        .run();
}
