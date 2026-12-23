//! The panicking twins of `try_*` calls name the game's line, not the
//! engine's: `panicked at src/main.rs:4:28`, so a missing file doesn't read
//! as a crash inside the engine (`#[track_caller]` all the way down).
//!
//! The panic hook is process-wide, so the checks run in a child process of
//! their own, with a hook that keeps each panic's location and message.

use ponko::prelude::*;
use std::sync::Mutex;

/// Set in the child: run the checks.
const CHILD: &str = "PONKO_PANIC_LOCATIONS_CHILD";

/// The last panic: its file, line and message.
static LAST: Mutex<Option<(String, u32, String)>> = Mutex::new(None);

/// Runs `f`, which must panic, and returns where and with what.
fn panic_of(f: impl FnOnce()) -> (String, u32, String) {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    assert!(caught.is_err(), "it panicked");
    LAST.lock().unwrap().take().expect("the hook saw the panic")
}

#[test]
fn panicking_loaders_and_runners_name_the_line_of_the_game_that_called_them() {
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "panicking_loaders_and_runners_name_the_line_of_the_game_that_called_them",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        let location = info.location().expect("a location");
        let message = info.payload_as_str().unwrap_or_default().to_owned();
        *LAST.lock().unwrap() = Some((location.file().to_owned(), location.line(), message));
    }));
    let here = file!();

    // A missing picture, sound and data file in setup.
    let mut lines = Vec::new();
    let mut ctx_checks = |ctx: &mut Ctx| {
        let (file, line, message) = panic_of(|| {
            lines.push(line!() + 1);
            ctx.gfx.load_texture("no-such-crab.png");
        });
        assert_eq!((file.as_str(), line), (here, lines[0]), "{message}");
        assert!(
            message.starts_with("ponko: \"no-such-crab.png\" not found in assets/. Looked in:"),
            "{message}"
        );

        let (file, line, message) = panic_of(|| {
            lines.push(line!() + 1);
            ctx.audio.load_sound("no-such-hit.ogg");
        });
        assert_eq!((file.as_str(), line), (here, lines[1]), "{message}");
        assert!(
            message.contains("\"no-such-hit.ogg\" not found in assets/"),
            "{message}"
        );

        let (file, line, message) = panic_of(|| {
            lines.push(line!() + 1);
            ctx.gfx.load_font("no-such-font.ttf");
        });
        assert_eq!((file.as_str(), line), (here, lines[2]), "{message}");
        assert!(
            message.contains("\"no-such-font.ttf\" not found in assets/"),
            "{message}"
        );
    };
    Game::new("locations", 1, 1).run_headless_with(0, |ctx| ctx_checks(ctx));

    // A setup that fails, run by the panicking runners.
    let failing = || {
        Game::new("locations", 1, 1).try_setup(|_| Err::<(), _>(Error::new(ErrorKind::Invalid, "the level is broken")))
    };
    let (file, line, message) = panic_of(|| {
        failing().run_headless(0);
    });
    assert_eq!((file.as_str(), line), (here, line!() - 2), "{message}");
    assert!(message.contains("the level is broken"), "{message}");
}
