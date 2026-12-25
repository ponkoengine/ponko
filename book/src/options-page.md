# Options page

> **Maturity: [experimental](maturity.md).** Game: Coin Dash uses it. Tests:
> `tests/options_page.rs`, `tests/coin_dash.rs`. Platforms: macOS, headless.
> Graphics: drawn in Coin Dash. Missing: a recorded run with a controller, a
> phone and a screen reader. Rust only.

One call opens a page where the player sets the sound, the picture, the
controls, the language and the size of the text:

```rust
# use ponko::prelude::*;
use ponko::options::OptionsPage;

# fn menu(ctx: &mut Ctx) {
if ctx.input.action_pressed("options") {
    ctx.open_options(OptionsPage::default());
}
# }
# Game::new("t", 640, 480).setup(|ctx| ctx.input.set_action("options", Action::button(Key::O))).run_headless_with(1, menu);
```

What the player changes is heard and seen at once. It is in
[`ctx.settings`](player-settings.md), so a game with `player_settings` has it
again at the next start. The page works with a mouse, a finger, the keyboard and
a controller (the shoulder buttons go from tab to tab), and a screen reader
says each row.

Escape, East or "Done" closes it. `ctx.options_open()` says whether it is open,
`ctx.close_options()` closes it from the game.

## What is on it

Only what does something here:

| Tab | Rows |
|---|---|
| Sound | Everything, and each [bus](audio.md) of the game |
| Video | The [graphics quality](3d-quality.md) where something 3D is drawn; full screen and V-sync where there is a window; the frame rate |
| Controls | Speed and inversion for looking around, in a game that [looks around](actions.md); hold or press once, for the actions the game names; then a row for each action, with its key and its controller button |
| Language | The languages of the game's [string tables](localization.md), if it has more than one, and the size of the text |
| Accessibility | [Captions](captions.md), in a game that has them; less movement |

Full screen can go wrong on a screen the game has never seen, so the page asks
"Keep this picture?" and goes back by itself after ten seconds.

A key that another action has is not taken silently: the page says which one has
it and offers to let the two change places. "Defaults" sets back what is in the
open tab, after a question.

## Making it the game's own

Take parts out, give actions their names, and add rows for
[the game's own settings](player-settings.md):

```rust
# use ponko::prelude::*;
use ponko::options::{OptionsPage, OptionsTab};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct MySettings {
    screen_shake: bool,
    text_speed: f32,
    difficulty: usize,
}

# fn page() -> OptionsPage {
OptionsPage::default()
    .without(OptionsTab::Video)
    .without_volume("ambience")
    .without_action("debug_menu")
    .rename_action("jump", "options.jump")
    .toggle("Game", "Screen shake", |s: &mut MySettings| &mut s.screen_shake)
    .slider("Game", "Text speed", 0.5..=2.0, |s: &mut MySettings| &mut s.text_speed)
    .choice("Game", "Difficulty", ["Easy", "Hard"], |s: &mut MySettings| &mut s.difficulty)
    .button("Game", "Credits", |ctx| {
        ctx.ui.toast("Made by us");
    })
# }
```

Two things only the game knows, so it says them:

```rust
# use ponko::options::OptionsPage;
# fn page() -> OptionsPage {
OptionsPage::default()
    .captions() // it has captions: the player can turn them off
    .hold_or_press("run") // held while running, or pressed once
# }
```

`"Game"` is a tab of the game's own, before the others. `OptionsTab::Sound` in
its place puts the row at the end of that tab. Every text is either the words
themselves or the key of a string table.

## Its words

The page speaks the player's language without any work when the engine knows
it. It comes with

| Language | Code | Language | Code |
|---|---|---|---|
| Chinese (simplified) | `zh` | Korean | `ko` |
| English | `en` | Polish | `pl` |
| French | `fr` | Portuguese | `pt` |
| German | `de` | Russian | `ru` |
| Italian | `it` | Spanish | `es` |
| Japanese | `ja` | Turkish | `tr` |
| | | Ukrainian | `uk` |

`pt-BR` takes the words of `pt`, and so on; traditional Chinese (`zh-TW`,
`zh-Hant`) has none yet. So a game whose [project file](project.md) says
`"languages": ["en", "de"]` has a German page as soon as the player picks
German. The names of keys, mouse buttons and sticks, the on-screen keyboard and
the built-in words of windows and colour pickers come from the same tables,
[`crates/ponko_text/lang`](https://github.com/ponkoengine/ponko/tree/main/crates/ponko_text/lang).
Letters the font lacks need [a font for that
language](localization.md), as for the game's own text.

A key in the game's own table counts more than the engine's word, so a game
changes a single word, or adds a language, with these keys. For each word the
engine takes the game's table in the player's language, then its own in that
language, then the game's first language, then English. In a debug build the
log says once which keys are missing for a language that neither has.

| Key | In English |
|---|---|
| `options.accessibility` | Accessibility |
| `options.ask_defaults` | Set everything here back to how it was at the start? |
| `options.ask_keep` | Keep this picture? It goes back in {seconds} seconds. |
| `options.cancel` | Cancel |
| `options.captions` | Captions for sounds |
| `options.controller` | Controller |
| `options.controls` | Controls |
| `options.defaults` | Defaults |
| `options.done` | Done |
| `options.frame_rate` | Frames per second |
| `options.full_screen` | Full screen |
| `options.go_back` | Go back |
| `options.hold` | While the button is held |
| `options.invert_mouse` | Mouse up looks down |
| `options.invert_stick` | Stick up looks down |
| `options.keep` | Keep it |
| `options.key.down` | {action}: down |
| `options.key.left` | {action}: left |
| `options.key.less` | {action}: less |
| `options.key.more` | {action}: more |
| `options.key.right` | {action}: right |
| `options.key.up` | {action}: up |
| `options.keyboard` | Keyboard |
| `options.keys` | Keys |
| `options.language` | Language |
| `options.looking` | Looking around |
| `options.mouse_speed` | Mouse speed |
| `options.no_limit` | No limit |
| `options.no_mode` | This isn't possible on this screen. |
| `options.press_once` | Press to start, press to stop |
| `options.quality` | Graphics |
| `options.reduced_motion` | Less movement on the screen |
| `options.refused` | {key} can't be used for this. |
| `options.sound` | Sound |
| `options.stick_speed` | Stick speed |
| `options.swap` | Change places |
| `options.swapped` | Changed: {actions}. |
| `options.taken` | {key} is already used for “{action}”. Let the two change places? |
| `options.text` | Text |
| `options.text_size` | Text size |
| `options.title` | Options |
| `options.touch_speed` | Finger speed |
| `options.video` | Video |
| `options.vsync` | V-sync |
| `options.window_mode` | Window |
| `options.windowed` | In a window |
| `options.yes` | Set back |
| `options.quality.automatic`, `.low`, `.medium` and so on | The names of the graphics presets |
| `options.volume.<bus>` | The name of a volume |

What an action is called comes from `rename_action`, from the key
`action.<name>`, or from its name: `fire_weapon` is "Fire weapon". What a volume
is called comes from `options.volume.<bus>` (`options.volume.master` for
everything).

## Its looks

The page is made of ordinary widgets with the game's [theme](ui-themes.md), so
colours, fonts and corners are already right.

To lay it out in another way, copy the folder
[`assets/ponko/options`](https://github.com/ponkoengine/ponko/tree/main/assets/ponko/options)
into the game's assets, as `ponko/options`. The nine files are [menus as
files](ui-files.md): the game's copy counts, and shows its changes while the game
runs.

| File | What |
|---|---|
| `page.json` | The frame: title, the place for the tabs, "Defaults" and "Done" |
| `tab.json` | What is in a tab, around its rows |
| `heading.json`, `slider.json`, `toggle.json`, `choice.json`, `button.json`, `keys.json` | A row of each kind |
| `ask.json` | The questions |

Keep the names (`"name"`) and actions (`"action"`) of the nodes; the engine
finds them by those. A node named `sound`, `video`, `controls`, `language`,
`accessibility` or like a tab of the game's own takes the rows of that part, so
a page without tabs is a `page.json` with these nodes in place of `tabs`.

For a page that does something else altogether, build your own:
`ctx.settings` has everything this one uses.
