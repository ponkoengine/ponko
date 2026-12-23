//! The Play menu.

use eframe::egui::{Key, Modifiers};

use super::{Command, Menu};
use crate::icons;

inventory::submit! {
    Command::new("play.start", "Play", icons::PLAY, |editor| editor.play())
        .menu(Menu::Play, 0)
        .keys(Modifiers::COMMAND, Key::R)
        .when(|editor| editor.project.is_some() && !editor.runner.is_busy())
}

inventory::submit! {
    Command::new("play.stop", "Stop", icons::STOP, |editor| editor.runner.stop())
        .menu(Menu::Play, 1)
        .keys(Modifiers::COMMAND, Key::Period)
        .when(|editor| editor.runner.is_busy())
}

inventory::submit! {
    Command::new("play.pause", "Pause or Resume", icons::PAUSE, |editor| editor.runner.toggle_pause())
        .menu(Menu::Play, 2)
        .keys(Modifiers::NONE, Key::F6)
        .when(|editor| editor.runner.game().is_some_and(|g| g.connected))
}

inventory::submit! {
    Command::new("play.step", "One Step", icons::SKIP_FORWARD, |editor| editor.runner.step())
        .menu(Menu::Play, 3)
        .keys(Modifiers::NONE, Key::F7)
        .when(|editor| editor.runner.game().is_some_and(|g| g.paused))
}

inventory::submit! {
    Command::new("play.components", "Read the Game's Components Again", icons::ARROWS_CLOCKWISE, |editor| {
        editor.read_components();
    })
    .menu(Menu::Play, 20)
    .when(|editor| editor.project.is_some() && !editor.runner.is_busy())
}
