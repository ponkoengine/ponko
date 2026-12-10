//! Rain and snow round the camera: a camera circling fast over a field of
//! blocks and a shelter, under the sky kit, through a day on fast forward.
//! The particles stay continuous however the camera moves, none fall under
//! the shelter's roof (a cover grid), and the ground and blocks darken and
//! gloss as they get wet and whiten as snow settles on their tops (their
//! materials' `weathering`).
//!
//! R rain, S snow, 0 stops it (gradually); 1, 2, 3 light, medium and heavy;
//! W turns the wind on and off; M a front: rain or snow on the west half
//! of the field only; H the camera 800 m up, where the rain below is
//! distant streaks; V a second view in the corner, with its own rain;
//! Space holds the clock; Escape quits.
//!
//!   `cargo run --release --example precipitation --features 3d`
//!
//! For measuring, `KIND=rain|snow|none`, `INTENSITY=0.25`, `STILL=1` (a
//! fixed camera, the clock held at noon), `HIGH=1`, `FRONT=1`, `INSET=1`
//! and `SIZE=1280x720` (the window, in logical pixels) start it that way,
//! at once:
//! `PONKO_BENCH=600 KIND=rain INTENSITY=1 STILL=1 cargo run --release
//! --example precipitation --features 3d`.

mod scene;

use ponko::prelude::*;

fn main() {
    let start = scene::Start::from_env();
    let demo = std::rc::Rc::new(std::cell::RefCell::new(None::<scene::Demo>));
    let state = demo.clone();
    let (width, height) = std::env::var("SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1920, 1080));
    Game::new("Ponko: rain and snow", width, height)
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
