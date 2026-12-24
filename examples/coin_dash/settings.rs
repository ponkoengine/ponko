//! The player's choices: which controls there are, and the settings screen.
//!
//! The engine keeps the choices (`Game::player_settings`, `ctx.settings`):
//! volume, language, text size, window and the player's own keys are read
//! before the first frame, applied, and saved when they change. It also has
//! the screen that shows them, with a mouse, a keyboard, a gamepad or a
//! finger: `ctx.open_options`. What is left for the game is here: which
//! controls it has, and what they are called.

use super::*;
use ponko::options::OptionsPage;

// ANCHOR: bindings
/// The controls as they come. The player can give each another key or button
/// on the settings screen; [`Act`] and the rules never notice.
pub fn bindings() -> ActionMap {
    let mut map = ActionMap::default();
    map.axis2(
        "move",
        (
            [Key::A, Key::D, Key::W, Key::S],
            [Key::Left, Key::Right, Key::Up, Key::Down],
            GamepadStick::Left,
        ),
    );
    // On a touch screen a tap anywhere starts, resumes, plays again.
    map.button("confirm", (Key::Enter, GamepadButton::South, Key::Space, Gesture::Tap));
    map.button("restart", (Key::R, GamepadButton::West));
    map.button("pause", (Key::Escape, GamepadButton::Start, Key::P));
    map.button("back", (Key::Q, GamepadButton::East));
    map.button("settings", (Key::O, GamepadButton::North));
    map
}
// ANCHOR_END: bindings

// ANCHOR: page
/// Entering `Screen::Settings`: the engine's options page, with the names of
/// this game's controls. They are keys of the string tables, as are the words
/// of the page itself (`options.*`), so all of it is in the player's language.
pub fn open(ctx: &mut Ctx) {
    ctx.open_options(
        OptionsPage::default()
            .rename_action("move", "control.move")
            .rename_action("confirm", "control.confirm")
            .rename_action("restart", "control.restart")
            .rename_action("pause", "control.pause")
            .rename_action("back", "control.back")
            .rename_action("settings", "control.settings"),
    );
}
// ANCHOR_END: page

/// What the player presses for `action`, as they read it: `Enter`, `Esc`, and
/// the button of a gamepad while they play with one.
pub fn key_name(ctx: &Ctx, action: &str) -> String {
    let sources = ctx.input.actions().get(action).map_or(&[][..], Action::buttons);
    let pad = ctx.input.last_device().gamepad().is_some();
    let of_device = |b: &&ButtonBinding| matches!(b, ButtonBinding::Gamepad { .. }) == pad;
    let source = sources.iter().find(of_device).or(sources.first());
    source.map(|b| ctx.binding_label(b.clone())).unwrap_or_default()
}
