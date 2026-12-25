//! The Play menu.

use eframe::egui::{Key, Modifiers};

use super::{Command, Menu};
use crate::editor::{Editor, Request};
use crate::icons;
use crate::playing::From;

/// F5 with the command key is the system's own on a Mac.
const BEGINNING: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::ALT
} else {
    Modifiers::COMMAND
};

inventory::submit! {
    Command::new("play.start", "Play", icons::PLAY, |editor| editor.play(From::Level))
        .menu(Menu::Play, 0)
        .keys(Modifiers::NONE, Key::F5)
        .when(|editor| editor.project.is_some())
}

inventory::submit! {
    Command::new("play.here", "Play from Here", icons::MAP_PIN, |editor| editor.play(From::Here))
        .menu(Menu::Play, 1)
        .keys(Modifiers::SHIFT, Key::F5)
        .when(|editor| editor.has_player())
}

inventory::submit! {
    Command::new("play.beginning", "Play from the Beginning", icons::SKIP_BACK, |editor| editor.play(From::Beginning))
        .menu(Menu::Play, 2)
        .keys(BEGINNING, Key::F5)
        .when(|editor| editor.project.is_some())
}

inventory::submit! {
    Command::new("play.old", "Play the Last Version That Built", icons::CLOCK_COUNTER_CLOCKWISE, |editor| {
        editor.play_old();
    })
    .menu(Menu::Play, 3)
    .when(|editor| editor.runner.has_old())
}

inventory::submit! {
    Command::new("play.stop", "Stop", icons::STOP, |editor| editor.stop_playing())
        .menu(Menu::Play, 20)
        .keys(Modifiers::NONE, Key::F8)
        .when(|editor| editor.runner.is_playing() || editor.game.open)
}

inventory::submit! {
    Command::new("play.pause", "Pause or Resume", icons::PAUSE, |editor| editor.runner.toggle_pause())
        .menu(Menu::Play, 21)
        .keys(Modifiers::NONE, Key::F7)
        .when(|editor| editor.runner.game().is_some_and(|g| g.connected))
}

inventory::submit! {
    Command::new("play.step", "One Step", icons::SKIP_FORWARD, |editor| editor.runner.step())
        .menu(Menu::Play, 22)
        .keys(Modifiers::NONE, Key::F10)
        .when(|editor| editor.runner.game().is_some_and(|g| g.paused))
}

inventory::submit! {
    Command::new("play.back", "One Step Back", icons::SKIP_BACK, |editor| editor.runner.step_back())
        .menu(Menu::Play, 22)
        .keys(Modifiers::SHIFT, Key::F10)
        .when(|editor| {
            let past = |g: &crate::runner::Game| g.past.as_ref().is_some_and(|past| past.oldest < past.now);
            editor.runner.game().is_some_and(|g| g.paused && past(g))
        })
}

inventory::submit! {
    Command::new("play.running", "Look into the Game", icons::MAGNIFYING_GLASS, |editor| {
        editor.running.shown = !editor.running.shown;
        editor.request(Request::Panel("hierarchy"));
    })
    .menu(Menu::Play, 23)
    .when(|editor| editor.running.is_live() || editor.running.shown)
}

inventory::submit! {
    Command::new("play.attach", "Look into a Game Started Elsewhere", icons::MAGNIFYING_GLASS, |editor| {
        editor.attach_newest();
    })
    .menu(Menu::Play, 26)
    .when(|editor| editor.project.is_some() && !editor.runner.is_playing())
}

inventory::submit! {
    Command::new("play.pick", "Pick in the Game", icons::CROSSHAIR, |editor| {
        editor.running.picking = !editor.running.picking;
    })
    .menu(Menu::Play, 24)
    .when(|editor| editor.running.is_live())
}

inventory::submit! {
    Command::new("play.leave", "Take the Keys Back from the Game", icons::KEYBOARD, |editor| editor.game.give_back())
        .menu(Menu::Play, 25)
        .keys(Modifiers::SHIFT, Key::Escape)
        .when(|editor| editor.game.focus().is_some())
}

inventory::submit! {
    Command::new("play.full", "Game Over the Whole Window", icons::FRAME_CORNERS, |editor| {
        let now = editor.game.full.is_none().then(std::time::Instant::now);
        editor.game.full = now;
        if now.is_some() {
            editor.game.router.borrow_mut().give_next(Some(0));
        }
    })
    .menu(Menu::Play, 26)
    .keys(Modifiers::NONE, Key::F9)
    .when(|editor| editor.game.open)
}

inventory::submit! {
    Command::new("play.shoot", "Keep a Picture of the Game", icons::CAMERA, Editor::shoot_game)
        .menu(Menu::Play, 27)
        .when(|editor| editor.game.is_live())
}

inventory::submit! {
    Command::new("play.show_shot", "Show the Last Picture of the Game", icons::IMAGE, |editor| {
        if let Some(file) = editor.game.last_shot.clone() {
            editor.request(Request::Reveal(file));
        }
    })
    .when(|editor| editor.game.last_shot.is_some())
}

inventory::submit! {
    Command::new("play.change_code", "Change Code While It Runs", icons::LIGHTNING, |editor| {
        let play = &mut editor.workspace.play;
        play.changes_code = !play.changes_code;
        let text = match (play.changes_code, editor.runner.game().is_some()) {
            (true, true) => "From the next start on, saved code runs in the game at once",
            (true, false) => "Saved code will run in the game at once, which goes on where it is",
            (false, _) => "Changed code runs when the game starts again",
        };
        editor.toast(crate::log::Level::Info, text);
    })
    .menu(Menu::Play, 39)
    .when(|editor| editor.project.is_some())
}

inventory::submit! {
    Command::new("play.build", "Build", icons::HAMMER, |editor| editor.runner.build())
        .menu(Menu::Play, 40)
        .when(|editor| editor.project.is_some() && editor.runner.building().is_none())
}

inventory::submit! {
    Command::new("play.stop_build", "Stop Building", icons::X, |editor| editor.runner.stop_build())
        .menu(Menu::Play, 41)
        .when(|editor| editor.runner.building().is_some())
}
