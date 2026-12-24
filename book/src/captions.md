# Captions

> **Maturity: [experimental](maturity.md).** Game: none yet. Tests:
> `tests/accessibility.rs`. Platforms: macOS, headless. Graphics: the
> `accessibility` example. Missing: a game that uses them. Rust only.

Many people play without sound: in a train, beside a sleeping child, or because
they don't hear. A caption is the text of a sound, up for as long as the sound
plays:

```rust
# use ponko::prelude::*;
use ponko::captions::Caption;

# fn speak(ctx: &mut Ctx, voice: Sound, creak: Sound, captain: Entity, door: Vec2) {
let line = ctx.audio.play(voice);
ctx.caption(line, Caption::new("The bridge is out!").speaker("Captain").at(captain));

let noise = ctx.audio.play(creak);
ctx.caption(noise, Caption::new("[A door creaks]").at(door));
# }
```

It stands at the bottom of the window on a dark background, in the player's text
size. A short sound's text stays long enough to be read.

- `speaker` puts a name before the text; `color` gives it a colour of its own.
- `at` takes a point of the 2D or 3D world, or an entity, which is followed. An
  arrow shows the way while the sound isn't in front of the player: left and
  right, and down for what is behind them.
- `seconds` takes the text away before the sound ends: an alarm needs none for
  as long as it rings.
- Texts and names can be keys of the [string tables](localization.md).

At most three are up at once, the newest at the bottom. The same text again, as
of steps, stays one line.

When the player skips a scene, call `ctx.clear_captions()` beside
`ctx.sequences.skip("intro")`: it takes away what is up, and what the skipped
steps would still say isn't shown.

## Who sees them

Everybody, until the player turns them off: the game's author sees that they are
right, and nobody has to look for the switch before the first scene. The switch
is `ctx.settings.set_captions(false)`, and a row of the
[options page](options-page.md) in a game that says it has captions:

```rust
# use ponko::prelude::*;
use ponko::options::OptionsPage;
# fn menu(ctx: &mut Ctx) {
ctx.open_options(OptionsPage::default().captions());
# }
```

The game calls `ctx.caption` either way and need not ask.

## Another look

Copy [`assets/ponko/captions`](https://github.com/ponkoengine/ponko/tree/main/assets/ponko/captions)
into the game's assets, as `ponko/captions`: `place.json` is where the lines
stand, `line.json` one of them. They are [menus as files](ui-files.md).
