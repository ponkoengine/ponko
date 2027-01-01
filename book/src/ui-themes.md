# Themes and styles

> **Maturity: [tested](maturity.md).** Game: Shard Grove (its menus and HUD).
> Tests: `tests/ui_themes.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not covered by an
> image test of its own.

A game's menus look like the game when they have its colours, its font and its
kind of buttons. All of that is one file, `assets/ui/main.theme.json`:

```json
{
  "format": "ponko-ui-theme",
  "version": 1,
  "base": "dark",
  "colors": { "accent": "#f28c28", "danger": "#c0392b" }
}
```

```rust,no_run
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {
ctx.ui.load_theme("ui/main.theme.json");
# }
```

A game with a [`project.json`](project.md) needs no code for it: `"theme":
"ui/main.theme.json"` there does the same. The editor makes, changes and
[shows themes](new-editor.md#colours-and-styles).

That is a whole theme already. Everything it doesn't say comes from its `base`,
the engine's `dark` or `light` look. Leave the game running and save the file
with another `accent`: every open menu changes.

## Styles

A second kind of button is an entry in the file and a word where it is used:

```json
"styles": {
  "danger": { "background": "danger" },
  "card": { "texture": "ui/card.png", "slice": 12, "padding": 16 }
}
```

```json
{ "kind": "button", "text_key": "save.delete", "style": "danger" }
```

```rust,no_run
# use ponko::prelude::*;
# fn build(ctx: &mut Ctx, root: ponko::ui::UiId) {
ctx.ui.button(root, "Delete save").style("danger");
# }
```

A style says only what it changes. `danger` gives a colour, and the rest
follows from it: under the pointer it is a little lighter or darker, and its
text is black or white, whichever can be read. Say `hover`, `pressed` or
`color`, and that counts instead.

A style named like a widget is the look of every such widget: `button`,
`label`, `panel`, `slider`, `list_item`, `window` and so on.

```json
"button": {
  "radius": 10,
  "focused": { "background": "#2f4a47", "border": "accent" },
  "pressed": { "scale": 0.95 }
}
```

`primary`, the one button a screen is about, `title`, its heading, and
`prompt`, the box that says ["E  Open"](cookbook/gameplay.md#doors-chests-and-people),
are always there. A file can change them too.

## Where a value comes from

There are no selectors and no rules that reach into another screen. To know why
something is blue, read this once from top to bottom; the first that says it
counts:

| | | |
|---|---|---|
| 1 | the node | `"background": "#223"` in the UI file, `.background(..)` in code |
| 2 | its style | `"style": "danger"`, `.style("danger")` |
| 3 | what that is `based_on`, and so on | `"danger": { "based_on": "button" }` |
| 4 | the style named like the widget | `"button"` |
| 5 | the theme | `"colors"`, `"radius"`, `"text_size"`, then its `base` |

## States

`hover`, `pressed`, `focused`, `disabled` and `checked` (a ticked box, an open
tab, a chosen row) are each a colour for the box, or an object with
`background`, `color`, `border`, `border_width`, `texture` and `scale`.

Without a look of its own, what has the focus looks as it does under the
pointer, with a ring in the accent colour. Players with a controller see
nothing but the focus, so it is worth one line. In `focused`, `border` and
`border_width` are the ring's.

Colours go from one state to the next in `transition` seconds, 0.1 unless the
theme says otherwise.

## Colours

`colors` gives names to colours. Some names are the theme's own words: `panel`,
`control`, `hover`, `pressed`, `disabled`, `accent`, `border`, `text` and
`title`. All others are yours. A name can stand wherever a colour can: in a
style, on a node of a UI file, and in [rich text](ui.md#rich-text), as
`[color=danger]`. In code it is `ctx.ui.theme_color("danger")`.

Of a `control` colour alone the theme makes those for its states, and on a light
`panel` the text gets dark.

## All keys

| Of the theme | |
|---|---|
| `base` | `dark` or `light`. |
| `colors` | Colours by name. |
| `font`, `text_size`, `title_size` | The font of every text, how high a line is, and a title's. |
| `radius`, `border_width`, `spacing`, `control_height` | Corners, the edge of controls, the room between things, the least height of a control. |
| `transition`, `press_scale`, `tooltip_delay` | Seconds from one state to the next, the size of a pressed control, seconds until a tooltip shows. |
| `sounds` | [What menus sound like](#sounds). |
| `styles` | Looks by name. |

| Of a style | |
|---|---|
| `based_on` | The style it is a change of. |
| `background`, `color`, `accent` | The box, the text, what is marked or filled. |
| `border`, `border_width`, `radius` | The edge and the corners. |
| `font`, `text_size`, `text_align` | The text. |
| `text_outline`, `text_outline_width` | [An outline](camera-ui.md#outlines-and-shadows) around the text: its color, and how wide it is. |
| `text_shadow`, `text_shadow_offset`, `text_shadow_blur` | A shadow under it: its color, `[right, down]`, and how soft it is. |
| `text_halo` | `false`: no soft edge where the text lies over the game. |
| `texture`, `slice`, `tiled` | A picture as the background, how many pixels of its edge keep their size, and whether the rest repeats instead of being stretched. Without colours for them, its states tint it; `color` does not, that is for the words. |
| `padding` | Room inside, for a panel or a card. |
| `sound`, `silent` | What is heard when it is used; `true`: it, and what is in it, makes no sound. |
| `hover`, `pressed`, `focused`, `disabled`, `checked` | The states. |

## Sounds

Say once what menus sound like, and every button, slider and list has it, with
the mouse, a finger, the keyboard and a controller:

```json
"sounds": {
  "focus": "ui/tick.ogg",
  "confirm": "ui/click.ogg",
  "back": "ui/close.ogg",
  "refused": "ui/buzz.ogg",
  "bus": "ui"
}
```

The engine plays them, because it knows why something happened:

| Key | |
|---|---|
| `focus` | The player moved the focus, or the mouse over something that can be used. |
| `confirm` | Something was pressed, chosen or dropped. |
| `change` | A slider moved, or a value changed with the arrows. Without it, `focus` is heard. |
| `back` | A screen, a window or a pop-up was closed. Without it, `confirm` is heard. |
| `refused` | Something disabled was pressed. |
| `bus`, `volume` | The [audio bus](audio.md) they play on, `sfx` if none is said, and how loud. |
| `pitch`, `gap` | How far the pitch of each is off (0.04), so that a long list doesn't sound like a machine; the least seconds between two (0.06), so that a dragged slider doesn't rattle. |

What code does makes no sound: a menu that opens, a focus that is set. When
much happens at once, one sound is heard.

One button can be different, with `"sound": "ui/coins.ogg"` or `"silent": true`
in its file or in a style. The same from code:

<div class="lang-pair">

```rust,no_run
use ponko::prelude::*;
use ponko::ui::UiSounds;
# fn setup(ctx: &mut Ctx, root: ponko::ui::UiId) {
let tick = ctx.audio.load_sound("ui/tick.ogg");
let click = ctx.audio.load_sound("ui/click.ogg");
ctx.ui.set_sounds(UiSounds {
    focus: Some(tick),
    confirm: Some(click),
    ..UiSounds::on_bus(ctx.audio.bus("ui"))
});
let coins = ctx.audio.load_sound("ui/coins.ogg");
ctx.ui.button(root, "Buy").sound(coins);
ctx.ui.button(root, "Skip").silent();
# }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_sounds}}
```

</div>

## More than one

`load_theme` with another file changes the whole game at once: day and night, a
high-contrast look from the options page. What the player typed and where the
focus is stay.

A single screen can have a theme of its own, `"theme": "ui/shop.theme.json"` at
the top of its [UI file](ui-files.md).

`ctx.ui.set_theme(UiTheme { .. })` sets the same values from code and keeps the
file's styles.

A mistake in the file is told with its line and the nearest word, and what is
right counts. A style that a node has and no theme is told once, and the node
looks as its widget does.
