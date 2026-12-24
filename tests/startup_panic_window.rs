//! A panic in setup, in a real window: the game's message reaches the
//! player once and the process exits with an error code (issue #939).
//!
//! On macOS winit calls `resumed`, where the window opens and setup runs,
//! from AppKit code that cannot unwind; a panic crossing it aborted the
//! process with "panic in a function that cannot unwind" and a backtrace
//! after the engine's message. The windowed loop now catches it at the
//! callback's edge and carries it on once the event loop has returned.
//! The guard itself is tested without a window (`caught_panic_tests` in
//! `src/game/window.rs`).
//!
//! This opens a window, so it only runs when asked, as an ignored test
//! would:
//!
//! ```text
//! cargo test -p ponko --test startup_panic_window -- --ignored
//! ```
//!
//! winit's event loop must run on the main thread (macOS), so this is a
//! program without the test harness. It starts itself again as the game,
//! from an empty folder, as a packaged game with no `assets/` would start.

/// Set in the child process: be the game.
const CHILD: &str = "PONKO_STARTUP_PANIC_WINDOW_CHILD";

fn main() {
    if std::env::var_os(CHILD).is_some() {
        game();
        return;
    }
    if !std::env::args().any(|a| a == "--ignored" || a == "--include-ignored") {
        println!("startup_panic_window: skipped, it opens a window (run with `-- --ignored`)");
        return;
    }
    a_missing_asset_in_setup_ends_with_its_message_and_an_error_code_in_a_window();
    println!("startup_panic_window: passed");
}

#[cfg(feature = "window")]
fn game() {
    use ponko::prelude::*;
    Game::new("Ponko startup panic check", 320, 240)
        .setup(|ctx| {
            let crab = ctx.gfx.load_texture("no-such-crab.png");
            move |ctx: &mut Ctx| ctx.gfx.draw(crab, vec2(160.0, 120.0))
        })
        .run();
}

#[cfg(not(feature = "window"))]
fn game() {}

fn a_missing_asset_in_setup_ends_with_its_message_and_an_error_code_in_a_window() {
    if cfg!(not(feature = "window")) {
        println!("startup_panic_window: skipped, the `window` feature is off");
        return;
    }
    let dir = std::env::temp_dir().join(format!("ponko-startup-panic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .current_dir(&dir)
        .env(CHILD, "1")
        // Packaged games aren't started by cargo: no manifest folder to look in.
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("RUST_BACKTRACE")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // A panic that leaves `main` exits with 101; an abort is a signal.
    assert_eq!(output.status.code(), Some(101), "{}\n{stderr}", output.status);
    assert!(
        stderr.contains("ponko: \"no-such-crab.png\" not found in assets/. Looked in:\n  "),
        "{stderr}"
    );
    assert!(
        stderr.contains("Check spelling and case, or place the file under one of these assets/ folders."),
        "{stderr}"
    );
    assert!(!stderr.contains("cannot unwind"), "{stderr}");
    assert!(!stderr.contains("aborting"), "{stderr}");
    assert_eq!(stderr.matches("panicked at").count(), 1, "one message: {stderr}");
}
