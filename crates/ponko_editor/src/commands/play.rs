//! The Play menu.

use eframe::egui::{Key, Modifiers};

use super::{Command, Menu};
use crate::editor::Request;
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
    Command::new("play.stop", "Stop", icons::STOP, |editor| editor.runner.stop())
        .menu(Menu::Play, 20)
        .keys(Modifiers::NONE, Key::F8)
        .when(|editor| editor.runner.is_playing())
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
    Command::new("play.running", "Look into the Game", icons::MAGNIFYING_GLASS, |editor| {
        editor.running.shown = !editor.running.shown;
        editor.request(Request::Panel("hierarchy"));
    })
    .menu(Menu::Play, 23)
    .when(|editor| editor.running.is_live() || editor.running.shown)
}

inventory::submit! {
    Command::new("play.pick", "Pick in the Game", icons::CROSSHAIR, |editor| {
        editor.running.picking = !editor.running.picking;
    })
    .menu(Menu::Play, 24)
    .when(|editor| editor.running.is_live())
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
