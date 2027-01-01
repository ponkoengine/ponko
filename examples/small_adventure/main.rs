//! The game the guide's "A small 3D adventure" builds, from `ponko new` to
//! the download: a title, two levels, a key, crawlers, saves.
//!
//!   `cargo run --example small_adventure --features navmesh,physics3d`
//!
//! WASD or the left stick walk, the mouse or the right stick look around, the
//! left mouse button (J, X on a gamepad) sends out a pulse, E (Y) uses
//! things, Escape (Start) pauses.
//!
//! The game is in `lib.rs` and the files beside it: in a project made with
//! `ponko new --3d` they are in `src`. `tests/small_adventure.rs` plays it
//! without a window.

#[path = "lib.rs"]
mod adventure;

use adventure::game; // in your project: `use my_adventure::game;`

fn main() {
    if std::env::var("HEADLESS").is_ok_and(|v| v != "0") {
        let ticks = std::env::var("TICKS").ok().and_then(|t| t.parse().ok()).unwrap_or(600);
        let world = game().run_headless(ticks);
        println!("ran {ticks} ticks headless: {} entities", world.len());
    } else {
        game().run();
    }
}
