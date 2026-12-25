# Player settings

> **Maturity: [experimental](maturity.md).** Game: Coin Dash uses them. Tests:
> `tests/player_settings.rs`. Platforms: macOS, headless. Graphics: not
> involved. Missing: a recorded run in a window and in a browser. Rust only.

Every game has the same settings: how loud, which language, how large the
text, full screen or not, which keys. One line keeps them:

```rust
# use ponko::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct MySettings {
    screen_shake: bool,
}

impl Default for MySettings {
    fn default() -> Self {
        Self { screen_shake: true }
    }
}

# let game =
Game::new("Crab Quest", 1280, 720)
    .app_id("crab-quest")
    .player_settings::<MySettings>()
#   ;
# game.run_headless(0);
```

From then on `ctx.settings` has what the player chose. The engine applies it
before the first frame, applies each change as soon as the system that made it
is done, and saves it a moment after the last one and when the game ends.
A game without settings of its own writes `.player_settings::<()>()`.

```rust
# use ponko::prelude::*;
# use serde::{Deserialize, Serialize};
# #[derive(Default, Serialize, Deserialize)]
# struct MySettings { screen_shake: bool }
# fn change(ctx: &mut Ctx) {
ctx.settings.set_volume("music", 0.6);
ctx.settings.set_language("hr");
ctx.settings.set_text_size(1.25);
ctx.settings.get_mut::<MySettings>().screen_shake = false;
# }
# Game::new("t", 1, 1).player_settings::<MySettings>().run_headless_with(1, change);
```

The page where the player makes these choices is ready too: see [Options
page](options-page.md).

## What there is

| Setting | What it does |
|---|---|
| `set_volume(bus, 0.0..=1.0)` | The player's slider for a [bus](audio.md), `"master"` for everything. It multiplies the game's own mix: `set_bus_volume` and fades go on as before. |
| `set_language(code)` | [The language](localization.md) of the `Strings` resource, also when the game loads its tables later. |
| `set_text_size(0.5..=3.0)` | How large the UI is, times the game's own `ctx.ui.set_scale`. Buttons and spacing grow with the text. `ctx.ui.scale()` is both together. |
| `set_reduced_motion(Some(true))` | Less movement in menus and wipes. `None` leaves it to the game, and else to what they told their system. |
| `set_captions(false)` | No [captions](captions.md). They are on at first. |
| `set_press_once("run", true)` | One press starts the action and the next one stops it, for who can't hold a button. The game asks `action_down("run")` as before. |
| `set_look(LookSettings { .. })` | [Speeds and inversion](actions.md) for looking around, by mouse, stick and finger. |
| `rebind(action, key)` | [The player's keys](#the-players-keys). |
| `ctx.set_window_mode(mode)` | [Windowed or full screen](window.md). Size and place are kept too, also when the player drags the window. |
| `set_vsync(on)`, `set_frame_limit(rate)` | How frames are paced. |
| `set_quality(Some(preset))` | The [graphics quality](3d-quality.md) of a 3D game. `None` leaves it to the engine. |
| `get::<T>()`, `get_mut::<T>()` | The game's own. |

Each has a getter of the same name without `set_`. Where the player never
chose, it says `None` (or 1 for a volume and the text size), and the game's own
value stays as the game set it.

`ctx.settings.reset()` makes everything as the game has it, except the window
and the graphics: those are `reset_device()`.

## The files

There are two, in [the player's folder](storage.md#where-the-files-go), so the
game needs an `app_id`:

- **`settings.json`** is the player's: volume, language, text size, keys and
  the game's own settings. It may go with them to another computer, so it is the
  one to give to [Steam's cloud](steam.md).
- **`device.json`** is this computer's: the window, V-sync, the frame rate and
  the graphics quality. Another computer has another screen; leave it here.

An update can add fields to the game's own settings. A field that the file
doesn't have is as `Default` says, and so is one that can't be read, with a line
in the terminal: one bad value never loses the others. A file that is damaged
from end to end gives way to the copy before it, or to the defaults. It never
stops the game from starting.

Headless runs (tests, servers) start from the defaults and write nothing. One
with a `Game::data_dir` of its own reads and writes there, so a test can start
the game twice.

## The player's keys

`rebind` gives an action another key, mouse button or controller button. It
takes the place of the one the action had on the same device; the action's other
sources stay.

```rust
# use ponko::prelude::*;
use ponko::settings::{BindingPart, RebindError};
# Game::new("t", 1, 1).setup(|ctx| {
#     ctx.input.set_action("dash", Action::button(Key::K));
#     ctx.input.set_action("jump", Action::button(Key::Space));
# }).run_headless_with(1, |ctx| {
match ctx.settings.rebind("jump", Key::K) {
    Ok(()) => {}
    // K is already "dash"
    Err(e @ RebindError::Taken { .. }) => {
        println!("{e}");
        // Or let the two change keys:
        ctx.settings.rebind_and_swap("jump", BindingPart::Whole, Key::K).unwrap();
    }
    Err(e) => println!("{e}"),
}
# assert_eq!(ctx.settings.bindings().get("dash"), Some(&Action::button(Key::Space)));
# });
```

- A key that another action of the same [group](actions.md#groups) has is
  refused, so nobody loses an action without noticing. The game's own default is always allowed, also when two actions
  share it.
- `ctx.settings.reserve(..)` keeps keys for the game: none of them can be given
  to an action.
- A movement has four parts: `rebind_part("move", BindingPart::Up, Key::E)`.
  `BindingPart::of(&action)` lists the parts of an action, for a page with a row
  for each.
- `binding(action, part, device)` is what an action has now, and
  `ctx.settings.pressed_on(&ctx.input, device)` the key that just went down,
  for a page that listens for one. [Buttons that listen](ui-widgets.md) do it for
  you.
- `reset_binding(action)` and `reset_bindings()` give the game's keys back.

The game sets its actions as always (`ctx.input.set_actions`). Only what the
player changed is saved, and laid over them: an action that an update adds
arrives with its own keys, and a default that changes reaches every player who
never touched it.
