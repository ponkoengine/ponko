# Menus as files

> **Maturity: [tested](maturity.md).** Game: Coin Dash (its pause menu).
> Tests: `tests/ui_files.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not covered by an
> image test of its own.

A title screen, a pause menu, a shop or a HUD can be a file instead of code.
The game opens it with one line, and somebody who doesn't write Rust can move a
button, change a word or build the whole screen anew while the game runs.

`cargo run --example menus` is a small game with a title menu, a pause menu, an
options page and a HUD made this way, in `assets/menus`.

![A game's pause menu over the falling lights, with the HUD above it](images/ui-files.png)

## A pause menu from an empty file

Make `assets/ui/pause.json` with nothing in it but what every UI file starts
with:

```json
{
  "format": "ponko-ui",
  "version": 1,
  "root": { "kind": "panel" }
}
```

Open it when the game is paused:

```rust
use ponko::ui::ScreenMode;

let pause = ctx.ui.open("ui/pause.json", ScreenMode::Modal);
```

It is there: a small dark box in the middle of the window, and Escape closes
it. Leave the game running and put something in it. Each time you save, the
open menu changes.

```json
"root": {
  "kind": "panel",
  "children": [
    { "kind": "title", "text": "Paused" },
    { "kind": "button", "text": "Continue", "style": "primary", "closes_screen": true },
    { "kind": "button", "text": "Options" },
    { "kind": "button", "text": "Quit to title" }
  ]
}
```

That is a whole menu. The panel has room round its edge and between what is in
it, the buttons are as wide as the panel, and mouse, touch, keyboard and
controller work. "Continue" closes the screen by itself, as Escape does.

The other two need the game. Give them an `action`, a word that code asks for:

```json
{ "kind": "button", "text": "Quit to title", "action": "quit" }
```

```rust
# use ponko::ui::ScreenMode;
# let pause = ctx.ui.open("ui/pause.json", ScreenMode::Modal);
if ctx.ui.action(pause, "quit") {
    ctx.quit();
}
```

To show something of the game, write its name in braces where it belongs, and
give it a value. Do that every frame if you like: a value that is as it was
costs nothing.

```json
{ "kind": "label", "text": "{coins} coins in {seconds:0} seconds" }
```

```rust
# use ponko::ui::ScreenMode;
# let pause = ctx.ui.open("ui/pause.json", ScreenMode::Modal);
# let (coins, seconds) = (12, 41.6);
ctx.ui.set(pause, "coins", coins);
ctx.ui.set(pause, "seconds", seconds);
```

At last, let the menu open with "Continue" ready to be pressed. Name the
button, and say so at the top of the file:

```json
"focus": "continue",
```

```json
{ "kind": "button", "name": "continue", "text": "Continue", "style": "primary", "closes_screen": true }
```

If that button is hidden, as "Continue" on a title screen without a save is,
the menu opens on the first one that isn't.

From there the arrow keys and a controller go to whatever is nearest that way.
Where a player expects another one, the button names it:

```json
"neighbors": { "down": "quit", "right": "shop" }
```

This is the pause menu of the example:

```json
{{#include ../../assets/menus/pause.json}}
```

## File and code

They meet at three kinds of names, and nowhere else. A screen can be rebuilt
from the ground up, and as long as these stay, the code doesn't change.

| In the file | In code | |
|---|---|---|
| `{coins}` | `ctx.ui.set(screen, "coins", 12)` | A *value*, from the game to the screen: text, a number, yes or no, a colour, a picture. |
| `"action": "buy"` | `ctx.ui.action(screen, "buy")` | An *action*: whether the player used it since this system last asked. |
| `"name": "volume"` | `ctx.ui.find_in(screen, "volume")` | A *node*, for everything else: it is an ordinary [`UiId`](ui.md). |

Names belong to the open screen. The same file can be open twice, each with
names and values of its own.

A value fills a text, also with [the number forms of the string
tables](localization.md) (`{seconds:1}`), or stands alone for a whole key:
`"value": "{health}"`, `"shown": "{is_poor}"`, `"enabled": "{can_buy}"`,
`"texture": "{portrait}"`, `"accent": "{team_color}"`. A colour can also be set
as a word of the theme, and a picture as the name of its file. There are no sums and no
conditions in a file. That is code's job.

A slider or a toggle that the player moves keeps where it was put. Ask for its
action, and read it:

```rust
# let page = ctx.ui.load("ui/options.json");
if ctx.ui.action(page, "volume")
    && let Some(slider) = ctx.ui.find_in(page, "volume")
{
    let volume = ctx.ui.value(slider);
#     let _ = volume;
}
```

## Opening one

| | |
|---|---|
| `ctx.ui.open(path, ScreenMode::Modal)` | A menu that takes the input. Its nodes are removed once it is closed. |
| `ctx.ui.open_hud(path)` | A HUD: under every menu, without the input. |
| `ctx.ui.close(screen)` | Closes either, wherever in the stack it is. |
| `Game::state_screen_file(state, path, mode)` | Up as long as the game is in a [state](states.md). |
| `Game::state_hud(state, path)` | A HUD, up as long as the game is in a state, also under its pause menu. |
| `ctx.ui.file_screen(path)` | The one that is open, for a system that didn't open it. |
| `ctx.ui.add_file(parent, path)` | Part of a screen made in code. |
| `ctx.ui.load(path)` | Only makes the nodes, for you to push. They stay until you remove them. |

The example's states, and the one system that drives its menus and the HUD:

```rust
{{#include ../../examples/menus.rs:game}}
```

```rust
{{#include ../../examples/menus.rs:menus}}
```

A [panel in the world](ui.md#ui-on-surfaces-in-the-world) opens files too: its
`ui` has the same functions. In C++ they are on `ctx.ui_retained()`:

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_files}}
```

## Parts

What stands in more than one place, a card, a button with an icon, a row of the
options page, is a file of its own. Any UI file can be a part of another, and
any part can be opened alone, to look at it.

```json
{ "kind": "part", "file": "ui/item_card.json", "name": "potion",
  "set": { "title": "Potion", "price": 30 },
  "change": { "icon": { "layout": { "width": 48 } } } }
```

`set` gives the part's values: words and numbers, or a value of the screen,
`"price": "{best_price}"`. `change` puts something over its nodes, by their
names. Only what is different stands there, so a better card is better
everywhere at once. `null` takes a key away. `layout` and `shown` are those of
the whole part.

Names nest. The button `buy` with the action `buy` is `potion/buy` from outside,
for `action` and for `find_in`, and the value `price` is `potion/price`. A part
without a name shares its actions and the values that `set` doesn't give with
the screen around it: a purse that shows `{coins}` everywhere.

A frame leaves a `slot`, and what is in the `children` of the part goes there:

```json
{ "kind": "panel", "children": [
  { "kind": "title", "text": "{title}" },
  { "kind": "slot" },
  { "kind": "button", "text": "Close", "closes_screen": true }
] }
```
```json
{ "kind": "part", "file": "ui/frame.json", "set": { "title": "Bag" }, "children": [
  { "kind": "label", "text": "{gold} gold" }
] }
```

A part that isn't there is a box with its name while you work on the game, and
nothing in a release build.

## Lists

A shop, a bag, a list of saves: name the file that draws one row, and give the
rows from code. This is the list of the example `ui_shop`:

```json
{ "kind": "list", "name": "goods", "row": "./shop_card.json", "columns": 3,
  "empty": "Sold out. Come back tomorrow!", "layout": { "height": "fill" } }
```

```rust
{{#include ../../examples/ui_shop.rs:shop}}
```

`fill` calls your function for every item, and `row.set` is the row's
`ctx.ui.set`. Call it when the items change, or every frame if that is easier:
with the same items nothing is done. Only the rows on screen are nodes, ten
thousand items or ten. A row is as high as the `height` of its file, or
`row_height`.

`action_row` tells which row the player pressed something in. Its action is
`list/action`.

If the items change their order, tell which is which with `row.key(item.id)`.
Then the focus stays on its item when the list is sorted. The arrows and the
D-pad go from row to row and scroll. In rows with nothing to press the list
itself has the focus, and `ctx.ui.selected(list)` is the row that was chosen.

What can be dragged says so in the row's file, `"draggable": true` or a value
of the row, `"{full}"`. What it can be let go on says `"drop_target": true`.
With a controller confirm picks it up, the arrows choose and confirm lets go.
`ctx.ui.dropped_row(screen, "bag", "chest")` then gives the two rows, and the
game moves the item. For bags with stacks `ctx.ui.bags` does all of it:
[the bag on the screen](cookbook/systems.md#the-bag-on-the-screen).

A row can have a list itself, the quests of a day: `row.fill` fills it as
`ctx.ui.fill` does the one around it, and `action_rows` gives both rows. Give it
a `height`, as all rows of a list are equally high.

```rust
# use ponko::prelude::*;
# struct Day { name: String, quests: Vec<String> }
# fn f(ctx: &mut Ctx, log: ponko::ui::UiId, days: &[Day]) {
ctx.ui.fill(log, "days", days, |day, row| {
    row.set("day", &day.name);
    row.fill("quests", &day.quests, |quest, row| {
        row.set("title", quest);
    });
});
if let Some([day, quest]) = ctx.ui.action_rows(log, "days/quests/claim").as_deref() {
    println!("claimed: {}", days[*day].quests[*quest]);
}
# }
```

In C++:

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_fill}}
```

and the quests of a day:

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_fill_rows}}
```

What a player changes in a row, a toggle or a text, is part of the item: read it
when its action comes, keep it, and give it back with `row.set`.

## When something is wrong

A mistake never closes the game or the screen. What is right is shown, and the
log says the rest:

```text
ponko: ui/pause.json: line 9: root > child 3: there is no kind "buton"; did you mean "button"?
ponko: ui/pause.json: line 12: root > quit: a "button" has no key "width"; it belongs in "layout": { "width": .. }
```

While the file isn't JSON at all, a comma missing for instance, the screen
stays as it was. A file that isn't there is a box that says so, and becomes the
screen when the file appears. `ctx.ui.file_problems(path)` gives the same list
to a test or a tool.

A value that the file shows and code never sets is empty, and is told once. So
is one that code sets and nothing shows. `"examples"` at the top holds values
to look at while the file is edited in a tool; a game never shows them.

What the player did stays through a change: the focus, how far a list is
scrolled, typed text, the open tab, the values the game set. Nodes are found
again by `name`, those without one by their place.

## What a node can be

| `kind` | |
|---|---|
| `panel` | A box with a background and room round what is in it. |
| `row`, `column`, `grid` | Children side by side, below each other, in columns. Nothing is drawn. |
| `label`, `title`, `image` | Text, the heading of a screen, a picture. |
| `button` | What is put in it belongs to it: an icon beside a text. |
| `toggle`, `slider`, `dropdown`, `text_input`, `number_field`, `key_binding`, `color_button`, `color_picker` | What a player sets something with. |
| `radio_group` with `radio`, `tabs` with `tab` | One of several. The text of a `tab` is its name. |
| `scroll`, `list` | A box that scrolls; rows that do, of which only those seen are nodes. |
| `progress`, `spinner`, `chart`, `table` | A bar, a sign that something loads, numbers drawn, numbers in columns. |
| `part`, `slot` | [Another file](#parts), and the place in it for what it is given. |
| `split`, `window` | Two parts with a line to drag between them; a window to move and resize. |

The first node, `root`, is a `panel` in the middle of the window, or a `row`,
`column` or `grid` that fills it and lets the game show through. A file that is
used as a part can start with any other kind, such as a `button`; opened alone,
it stands in a panel. It
[keeps clear of a phone's notch](ui-layout.md#notches-and-the-edges-of-the-screen).

## Where it is, and how large

Everything about places is in `layout`, in units that follow the UI's scale.
[One menu for every screen](ui-layout.md) explains flow and pins, and how a menu
changes when the window is narrow:

| Key | |
|---|---|
| `width`, `height` | `300`, `"50%"` of the parent, `"fill"` for what is left, `"auto"` for what the content needs. |
| `min_width`, `max_width`, `min_height`, `max_height`, `aspect`, `grow` | The limits; the width for each unit of height; the share of the room its siblings leave. |
| `pin`, `offset` | Out of the row or column, at a place of its parent: `top_left`, `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom`, `bottom_right` or `fill`, and how far from there, `[right, down]`. |
| `gap`, `padding`, `margin` | Room between children, inside the edge and outside it. One number, `[across, down]`, or for the last two `[left, top, right, bottom]`. |
| `align`, `align_self` | Where children are across the flow: `start`, `center`, `end`, `stretch`. |
| `spread` | Where they are along it when there is room: `start`, `center`, `end`, `between`. |
| `flow`, `columns`, `row_height`, `span`, `wrap` | `row`, `column` or `grid`; how many columns, or the shares of their widths `[2, 1]`; how high a grid's rows are; how many columns a child covers; whether a full row goes on in the next. |
| `bleed`, `mirror` | Whether it [reaches the edges of the window](ui-layout.md#notches-and-the-edges-of-the-screen); `false` keeps left and right in a language [from right to left](ui-layout.md#from-right-to-left). |

## What it looks like

What the whole game has in common belongs in a [theme](ui-themes.md): one file
with its colours, its font and its named styles, `"style": "danger"`. What a
node says itself comes before both.

A colour is `"#rrggbb"`, `"#rrggbbaa"`, `"transparent"`, a word of the theme
(`panel`, `control`, `accent`, `text` ..) or a name from its `colors`. With a
word or a name, the menu follows when the theme changes.

| Key | |
|---|---|
| `background`, `hover`, `pressed`, `disabled` | The box, and the box in each state. |
| `border`, `border_width`, `radius` | Its edge, and how round its corners are: one number, or four clockwise from the top left. |
| `accent` | What a slider, a bar or a toggle fills, and the ring of the focus. |
| `texture`, `region`, `slice`, `tiled` | A picture as the background, which part of it, `[left, top, width, height]` in its pixels, how many pixels of its edge keep their size when it is stretched, and whether the rest repeats instead. |
| `color`, `text_size`, `font`, `text_align`, `wrap`, `fit`, `italic`, `rich` | The text. `fit` makes one that is too long smaller, down to this size; `rich` reads [marks in it](ui.md#rich-text), `[action=jump]` too. A value in it is shown as it is; only a text that is nothing but a value, `"{hint}"`, has its marks read. |
| `turn`, `pivot` | Turned with what is in it, in degrees; what it is turned around, `[0.5, 1]` being the middle of its lower edge. |
| `glides` | How many seconds its children take [to a new place](ui-animation.md#a-hand-of-cards). |
| `clip`, `pointer_events` | What sticks out is cut off; `false` lets the pointer through. |
| `sound`, `silent` | What is heard when it is used instead of [the sound of all](ui-themes.md#sounds), or `true` for none. |
| `tooltip`, `accessible_name`, `accessible_description`, `live` | What is said about it, to everyone and to a screen reader. Values of the game go into them as into a text: `"tooltip": "{name}"`. |

`"style": "primary"` marks the one button a screen is about, without any theme
file. `"theme": "ui/shop.theme.json"` at the top of the file gives this one
screen a theme of its own.

Files are named from the `assets` folder, as in code; one that starts with
`./` or `../` is looked for beside the UI file. A picture that is missing is
shown as squares until it is there.

For a game in several languages, name texts by their key in the
[string tables](localization.md) instead: `text_key`, `tooltip_key`,
`placeholder_key`, `accessible_name_key`, `item_keys`. The values go into those
texts, too.

## What a player stumbles over

`Ui::check` looks over a menu as it was laid out last and says what is wrong for
a player: text that is cut, things outside the window or under a phone's camera,
letters too small to read, controls that a controller doesn't reach or a finger
doesn't hit. A test holds a menu to it, on every screen and in every language it
is for:

```rust,no_run
# use ponko::prelude::*;
use ponko::ui::{ScreenMode, UiInput, UiLimits};
# fn title_screen_is_fine(ctx: &mut Ctx) {
let title = ctx.ui.open("ui/title.json", ScreenMode::Modeless);
ctx.ui.frame(vec2(844.0, 390.0), &UiInput::default());
let flaws = ctx.ui.check(title, &UiLimits::touch());
assert!(flaws.is_empty(), "{flaws:?}");
# }
```

What is meant to be so is said on the node, or on the box around it:
`"fine": ["letters"]`. The words are `cut`, `outside`, `covered`, `letters`,
`unreachable`, `target` and `action`. [The editor](new-editor.md#on-every-screen) shows
the same while a menu is made.

## For tools

[`ponko schema`](cli.md#ponko-schema) writes every kind and key with its help
under `"files"`. `ponko::ui::UiFile` reads a file, tells its problems and the
names code uses, and writes it back: what wasn't changed stays as it was
written, and so do keys it doesn't know.

[The editor](new-editor.md#menus) changes these files with the mouse. For a
program of your own, `ponko::ui::patched_text` writes a changed file and keeps the
rest of its text, and `Ui::file_nodes` says which node on the screen comes
from where in the file.

`ponko package` takes the files along like every other asset. `ponko cook`
also reads them and the themes, and says when a picture or a font they name isn't there.
