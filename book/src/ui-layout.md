# One menu for every screen

> **Maturity: [tested](maturity.md).** Game: none yet.
> Tests: `tests/ui_rules.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not covered by an
> image test of its own.

A game runs in a window, on a television and on a phone held upright. One menu
file does for all of them: things stand in the *flow* or are *pinned*, sizes
have limits, and a few values are others *when* the window is narrow.

## Flow and pins

Every node says itself how it sits in its parent. There are two ways.

**In the flow**, as without a word: a `row` puts its children side by side, a
`column` below each other, a `grid` in columns. Each takes its room, the next
one follows, and the parent is as large as they need.

**Pinned**, with `"pin"`: the node leaves the flow and keeps to one of nine
places of its parent, a corner, the middle of a side or the middle, or it covers
it (`"fill"`). It takes no room from the others.

![A HUD with something in all four corners, in a wide window, on a Steam Deck and on an upright phone](images/ui-layout-hud.jpg)

A HUD is four pinned boxes, and in each of them things flow:

```json
{ "format": "ponko-ui", "version": 1,
  "root": { "kind": "column", "layout": { "padding": 16 }, "children": [
    { "kind": "row", "layout": { "pin": "top_left" }, "children": [
      { "kind": "image", "texture": "ui/heart.png" },
      { "kind": "progress", "value": "{health}", "layout": { "width": 160 } } ] },
    { "kind": "label", "text": "{coins} coins", "layout": { "pin": "top_right" } },
    { "kind": "label", "text": "{level}", "layout": { "pin": "bottom_left" } },
    { "kind": "label", "text": "{ammo}", "layout": { "pin": "bottom_right" } } ] } }
```

`"offset": [16, 0]` moves a pinned node from its place, to the right and down.
In code the same words are on [`UiLayout`](ui.md#a-shop-and-inventory-grid):
`UiLayout::auto().pin(UiPin::TopRight).offset(-16.0, 0.0)`.

## Sizes with limits

`"width": "90%"` alone is a line of text a metre long on a television.
`min_width`, `max_width`, `min_height` and `max_height` hold in a row, a column,
a grid and when pinned:

```json
{ "kind": "panel", "layout": { "pin": "center", "width": "90%", "max_width": 720 } }
```

## When the window is narrow

`"when"` at the top of the file is a list of rules. Each has conditions and what
some nodes, by their `name`, get instead while all of them are true:

```json
"when": [
  { "narrower_than": 600, "change": {
      "goods": { "layout": { "columns": 1 } }, "preview": { "shown": false } } },
  { "touch": true, "change": { "buy": { "layout": { "height": 56 } } } }
]
```

![A shop with three columns, and with one on an upright phone](images/ui-layout-shop.jpg)

| Condition | True when |
|---|---|
| `narrower_than`, `wider_than`, `shorter_than` | The window is narrower, at least as wide, lower than this many UI units. A player who makes the text twice as large has half as many. |
| `upright` | It is higher than it is wide. |
| `touch`, `controller` | The player uses fingers, a gamepad. A moment after they take it, so that a hand that brushes the mouse doesn't make the menu jump. |

- All rules that are true apply, from the first to the last; the later one wins.
- A rule changes any key a node of that kind can have. `null` takes one back, as
  if the file didn't say it. Names, kinds and children stay: code finds the same
  nodes at every size.
- `false` is a condition too: `"touch": false`.
- What is in a [part](ui-files.md#parts) has the part's name before its own,
  `"potion/price"`. A part can have rules itself; those of the file around it
  come after them.
- The change happens in the frame in which the window has its new size. The
  nodes are the same, so the focus, a list's place and a typed text stay. If the
  node with the focus is hidden, the nearest one gets it.
- Rules are worked out when the size or the device changes, not every frame.

A screen that is made in code needs no rules: code has `if`. `ctx.ui.device()`
is what the rules go by, `ctx.ui.set_device(UiDevice::Controller)` keeps it to
one, for a setting or a test. In C++: `ui.device()` and
`ui.set_device(ponko::ui::device::controller)`.

## Notches and the edges of the screen

What a file shows keeps clear of a phone's notch, home bar and round corners,
and so does what is pinned. The background of a screen goes to the edges all the
same. Two words change that:

- `"bleed": true` in a node's `layout` has it reach the edges of the window: a
  picture behind the menu, a bar at the bottom. What is in it stays clear.
- `"safe_area": false` at the top of the file lets everything go there.

```json
{ "kind": "image", "texture": "ui/sky.jpg", "layout": { "pin": "fill", "bleed": true } }
```

In code, a root is `.inside_safe_area()`, and `UiLayout::bleed(true)` is the
same word.

## From right to left

In a language that is [written from right to left](localization.md), the menu
stands as in a mirror: rows and grids start at the right, what is pinned to the
left is pinned to the right, and paddings and margins change sides. What has a
left and a right of its own, such as a map or the arrow keys, says
`"mirror": false`; the nodes in it say it for themselves. In code it is
`UiLayout::mirrored(false)`. An area that scrolls across, a `split` and what
code places by numbers (`left`, `anchored`) stay as they are.

## What is too large

Something larger than its place scrolls if it is in a `scroll`. Otherwise it is
cut, and [`Ui::check`](ui-files.md#what-a-player-stumbles-over) says so.
[The editor](new-editor.md#on-every-screen) shows a menu on several screens side
by side, with what is wrong on each, and changes made while one of its rules is
chosen go into that rule.
