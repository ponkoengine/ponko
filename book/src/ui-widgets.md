# Widget gallery

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/ui_widgets.rs`, `tests/ui_windows.rs`, `tests/ui_color_picker.rs`,
> `tests/ui_table.rs`, `tests/ui_chart.rs`, `ui_widgets_render_test.rs`,
> `ui_windows_render_test.rs`, `ui_data_render_test.rs`. Platforms: Linux, macOS
> and Windows, headless (the workspace tests in the list of checks). Graphics:
> offscreen render tests, required on Windows (DirectX 12 on the WARP software
> adapter) and run on Linux and macOS only where a GPU is found. Missing: a
> reference game that uses it.

The retained UI ([Retained game UI](ui.md)) has a set of widgets beyond
buttons, labels, toggles and sliders: everything a settings menu, a shop
and an inventory need. Each one is a node like any other. It takes a
layout, a paint and a name, and it raises the same `UiEvent`s. Each
works with the mouse, the keyboard and a gamepad, and each has a role
that screen readers announce.

The full gallery is `examples/ui_widgets.rs` (`cargo run --example
ui_widgets`). `tests/ui_widgets.rs` drives every widget headless, and
`src/render/ui_widgets_render_test.rs` keeps reference images of each one
in the dark and light themes, open and closed.

## The widgets

| Widget | Builder (Rust / C++) | Keys and gamepad | Role | Events |
|---|---|---|---|---|
| Dropdown | `dropdown(parent, options)` / `add_dropdown` | confirm opens; arrows move; confirm chooses; cancel closes | combo box (open or closed) | `Changed` |
| Tabs | `tabs(parent)`, `tab(tabs, title)` / `add_tabs`, `add_tab` | arrows move between tabs; confirm chooses one | tab list, tab, tab panel | `Changed` on the strip |
| Radio group | `radio_group(parent)`, `radio(group, text)` / `add_radio_group`, `add_radio` | arrows move; confirm checks one | radio group, radio button (n of m) | `Changed` on the group |
| Checkbox | `toggle(parent, text)` / `add_toggle` | confirm flips it | checkbox | `Changed` |
| Progress bar | `progress_bar(parent)` / `add_progress_bar`; `.accent(color)` for a health bar's own colour | none (it takes no input) | progress bar (0 to 1) | none |
| Spinner | `spinner(parent)` / `add_spinner` | none | spinner (busy) | none |
| Number field | `number_field(parent, value)` / `add_number_field` | left and right step; digits type a value; confirm keeps it | spin button (value, range and step) | `Changed` |
| List | `list(parent, row_height)` / `add_list(parent, h)` | arrows choose; confirm submits | list, list item (n of m) | `Changed`, `Submitted`, `RowsShown` |
| Grid | `grid_view(parent, columns, row_height)` / `add_list(parent, h, columns)` | arrows move in two dimensions | grid, grid cell | as a list |
| Modal dialog | `push_modal(root)` | Tab and arrows stay inside it; cancel closes it | dialog | `ScreenPopped` |
| Context menu | `.context_menu(entries)` / `set_context_menu` | the secondary button, Shift+F10 or a gamepad's North opens it | menu, menu item | `Chosen(node, entry)` |
| Split panes | `split(parent, axis)` / `add_split` | arrows move the divider | splitter (the first pane's share of the length the divider leaves; 0.5, equal panes, at first) | `Changed` |
| Drag and drop | `.draggable()`, `.drop_target()` / `set_draggable`, `set_drop_target` | confirm picks up; arrows choose a target; confirm drops; cancel puts it back | | `Dropped(item, onto)` |
| Key binding | `key_binding(parent, binding)` / `add_key_binding` | confirm listens ([it shows "Press a key"](#key-binding-fields)); the next key, mouse or gamepad button binds; Escape stops | button | `Changed` |
| Tooltip | `.tooltip(text)` / `set_tooltip` | shown at once when keys focus the node | the node's description | none |
| Floating window | `desk()`, `window(desk, title, options)` (Rust only) | F6 / Shift+F6 or the bumpers move between windows; confirm on the title bar picks the window up, arrows move it (with Shift, or after the menu button, they resize it), confirm puts it down; cancel closes it | window; its title bar a button | `Closed`, `Changed` when moved or resized |
| Colour picker | `color_picker(parent, color, options)`, `color_button(parent, color, options)` (Rust only) | arrows move in the square (saturation across, value down) and along the strips; digits and hex in the fields; confirm keeps a field, or closes the pop-up; cancel closes the pop-up with the colour it opened with | colour well, sliders, text and number fields | `ColorChanged` while dragging, `ColorCommitted` on release |
| Table | `table(parent, columns)` (Rust only) | arrows choose rows (Shift extends with `multi_select`); confirm submits; Tab reaches the headers, confirm sorts | table, row, cell, column header | `Sorted { table, column, direction }`, `Changed`, `Submitted`, `RowsShown` |
| Line chart | `line_chart(parent)` (Rust only) | arrows step through the values (up and down change series) | chart (its tooltip is its value) | none |
| Bar chart | `bar_chart(parent)` (Rust only) | arrows step through the bars | chart | none |
| Sparkline | `sparkline(parent)` (Rust only) | none | chart | none |

"Confirm" is Enter or a gamepad's South button, and "cancel" is Escape or
East; a game can [choose other buttons](ui.md#held-keys-and-gamepad-buttons).
"Arrows" means the arrow keys, the d-pad or the left stick, and they repeat
while held. The engine fills the same `UiInput` fields from the keyboard and
from any gamepad.

A dropdown's options or a context menu's entries that don't fit in the window
scroll, by the wheel, a drag, the arrows and the page keys, and a dropdown
opens with its chosen option in view.

## A settings page

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_widgets.rs:settings}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:widgets_settings}}
```

</div>
</div>

A dropdown, a tab strip, a radio group and a list each have one chosen
entry, read with `selected` (`None` or `ui::no_index` when nothing is
chosen). `set_selected` chooses one from code without raising an event. A
radio group starts with nothing chosen. A tab strip and a dropdown start
on their first entry.

## An inventory: lists, drag and drop, menus

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_widgets.rs:inventory}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:widgets_inventory}}
```

</div>
</div>

A list or grid keeps nodes only for the rows on screen and reuses them as
it scrolls. A list of a million items has the same number of nodes as a
list of twenty. Give it text items with `set_items`, or only a length
with `set_list_len` and draw the cells yourself. `list_rows(list)` gives
each row node with the item it shows now, and `RowsShown` says when that
changed.

Scrolling a 300 × 480 list of 24-unit rows costs about the same whatever
the list holds. These are medians of 300 scrolled frames each, in a
release build on an Apple M4 Max (`cargo run --release -p ponko_bench --
ui/list`):

| Items | Per scrolled frame |
|---|---|
| 100 | 0.046 ms |
| 10 000 | 0.050 ms |
| 1 000 000 | 0.052 ms |

A dragged node follows the pointer with all that is in it, a little
see-through, and stays in its place until the game moves it. When it is let
go on a drop target, the UI raises
`Dropped(item, onto)` and moves nothing itself: the game decides. If it
accepts the drop, it moves the node with `set_parent`, or with
[`fly_to`](ui-animation.md#a-hand-of-cards), which lets it fly there from where it was
let go.

`Bag` and `ctx.ui.bags` are a whole one, with stacks, a menu made of files and saves:
[A bag with slots](cookbook/systems.md#a-bag-with-slots).

## Events

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_widgets.rs:events}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:widgets_events}}
```

</div>
</div>

C reads these events with `ponko_ctx_ui_next_event_ex`. Its
`PonkoUiEventEx` also holds the drop target (`other`) and the chosen
entry (`index`).

```c
{{#include ../../examples/cpp/guide.c:ui_widgets_c}}
```

## A modal dialog

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_widgets.rs:dialog}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shop_dialog}}
```

</div>
</div>

A screen pushed with `push_modal` traps the focus: Tab, the arrows and
the d-pad cycle through its controls and never reach the screens below
it. It also takes every pointer press, dims what is under it, and is the
only thing a screen reader sees until it closes.

## Floating windows

A window is a panel with a title bar that the player drags, resizes from
its edges and its lower corner (within its minimum and maximum size),
collapses to its title bar and closes. Windows live on a *desk*: a screen
that fills the game window, draws nothing and takes no input of its own,
so the pointer and the keys reach the game wherever no window is. A press
on a window brings it to the front; the order stays as it was until the
next one. The front window is framed in the theme's accent.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_windows.rs:windows}}
```

</div>
<div>

C and C++ have no windows yet.

</div>
</div>

`UiWindowOptions` sets where a window starts, its size and its limits,
whether it can be resized, closed or collapsed, and how close (in UI
units) an edge must come to the desk's edges or another window's to snap
to them (`with_snap(0.0)` turns snapping off). Windows stay on screen:
when the game window shrinks or the UI scale grows, each one moves back
in, and gets smaller down to its minimum size if it must.

A window's place, size, open and collapsed state and its order are a
`UiWindowLayout`, a small value that serde saves and loads. Setting one
back keeps the window on screen, and the order puts the windows back in
the order they were saved in:

```rust
{{#include ../../examples/ui_windows.rs:layout}}
```

`set_window_open`, `set_window_collapsed` and `raise_window` do the same
from code, and `focus_next_window` and `focus_previous_window` do what F6
and Shift+F6 do (for a key of the game's own, or a `Ui` the game drives
itself). Closing a window hides it; it keeps its nodes and its
place, and raises `Closed(window)` when the player closes it.

**Is the pointer over the UI?** `ctx.ui.wants_pointer()` is true over a
window and false over the bare desk, so a game reads the world's clicks
only when it is false. A window dragged off itself stays the UI's until
it is let go, and a drag begun on the desk stays the game's over the
windows; `ctx.ui.wheel_consumed()` says the same of the wheel (see
[who has the pointer](ui.md#who-has-the-pointer-the-keyboard-and-the-wheel)):

```rust
{{#include ../../examples/ui_windows.rs:pointer}}
```

`ctx.ui.wants_keyboard()` is false on a desk while no window has the
focus, so the game's own keys keep working beside open windows. A tool bar
belongs on the desk as well, beside the windows: its buttons take clicks,
which those of a HUD don't, and clicking one leaves the game its keys. Escape
on a desk closes the focused window and never pops the desk.

The built-in words ("Close", "Collapse", "Expand", the names screen
readers read for the title bar's buttons) come from the string table when
it has `ui.window.close`, `ui.window.collapse` and `ui.window.expand`, else from
[the engine's own](options-page.md#its-words). A
title in a right-to-left script puts the buttons on the left (with the
`text-shaping` feature, which knows the script's direction). There is no
modal window: a modal screen is `push_modal`.

## Key-binding fields

A key-binding field names its key the way the player knows it: the letter
their keyboard layout has on it (Z for `Key::W` on a French keyboard), and
the button's name on the controller they use ("Cross" on a PlayStation pad,
"A" on an Xbox one). It changes when they switch the layout or pick up another
controller, and keeps the last names when one is unplugged.

While it listens it shows its placeholder, or "Press a key". A [string
table](localization.md) translates that with `ui.key_binding.listening`, and
the names with `input.` and the name of the picture that goes with them:

| Key in the string table | English |
|---|---|
| `ui.key_binding.listening` | Press a key |
| `input.key.space`, `input.key.enter`, `input.key.left_shift` | the keys without a letter |
| `input.mouse.left`, `input.mouse.right` | Left Mouse, Right Mouse |
| `input.pad.playstation.south`, `input.pad.xbox.south` | Cross, A |
| `input.gesture.swipe_up` | Swipe Up |
| `input.joystick.button`, `input.joystick.hat` | Joystick {number}, Joystick hat {number} {direction} |
| `input.joystick.up`, and `down`, `left`, `right` | up |

[`ctx.binding_label`](actions.md#what-a-binding-is-called) gives the same name
for a text of your own.

## Colour picker

The colour picker has a square for saturation and value, with the hue
along a strip under it. It has no colour wheel: the square's two axes
are the arrow keys' and the d-pad's two axes, and the parts are
rectangles that lay out and hit-test like the other widgets. Optionally
it has an opacity strip, a hex field and RGB and HSV number fields (the
text and number fields of the gallery), a palette row and the recent
colours. There is no eyedropper.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_windows.rs:picker}}
```

</div>
<div>

C and C++ have no colour picker yet.

</div>
</div>

`color_picker` is the inline form. `color_button` is a swatch button
that opens the compact form below itself (above it, near the bottom of
the screen). Changes in the pop-up are the button's: its events, its
`ui.color(button)`. Cancel closes the pop-up and puts back the colour it
opened with.

Dragging raises `ColorChanged` every frame the colour changes, and
releasing raises one `ColorCommitted`: show the colour while it moves,
keep it (an undo step, a saved setting) when it is committed. A key step,
a field kept with confirm, a hex value typed in, a swatch and a tap each
raise both.

```rust
{{#include ../../examples/ui_windows.rs:events}}
```

Colours are the engine's `Color`, which holds sRGB values. HSV is
computed on those sRGB values, as image editors do (`Color::hsv` and
`Color::to_hsv`); the RGB fields show them as 0 to 255, the hex field as
`#rrggbb`, or `#rrggbbaa` with opacity. A picker without opacity keeps
its colours opaque. A gray keeps the hue it had, so moving to black and
back doesn't lose it. The square is drawn from a small texture of exactly
those colours, since the UI blends in linear light and a blend of
gradients would show other colours.

Recent colours are shared by every picker of a `Ui`: the newest first,
twelve at most, one per run of changes in one picker. `recent_colors`
and `set_recent_colors` save and restore them. The built-in words come
from the string table when it has them: `ui.color.r`, `.g`, `.b`, `.h`,
`.s`, `.v`, `.a` (the field labels), `ui.color.red`, `.green`, `.blue`,
`.hue`, `.saturation`, `.value`, `.opacity`, `.hex` and `.area` (what a
screen reader reads), and `ui.color.recent`.

## Tables and charts

`examples/ui_data.rs` (`cargo run --example ui_data`) is a market of
100 000 goods: a sortable table, a line chart that moves every tick, a bar
chart and a sparkline. `tests/ui_table.rs` and `tests/ui_chart.rs` drive
them headless, and `src/render/ui_data_render_test.rs` checks what each
one draws.

A table has columns with a header each. A column is `UiColumn::new(title)`
with a fixed width (`with_width`) or a share of what the fixed ones leave
(`with_flex`), never narrower than `with_min_width`, and its cells aligned
with `with_align`. Like a list, a table keeps nodes only for the rows on
screen: give it a length and fill the cells it shows.

```rust
{{#include ../../examples/ui_data.rs:table}}
```

Every frame (or when `RowsShown` says the rows changed), the game writes
the shown rows' text. `table_shown` is the range of rows on screen and
`table_cell(table, row, column)` the node showing one:

```rust
{{#include ../../examples/ui_data.rs:fill}}
```

A cell is a label by default. `set_table_cells(table, column, make)` gives
a column any node instead: `make` builds it inside each cell, and
`table_cell` returns what it built (a progress bar, a button, a
sparkline).

Clicking a header, or confirming on it, sorts by its column: ascending
first, then descending. The header shows an arrow and the table raises
`Sorted { table, column, direction }`. The table sorts nothing itself: the
game sorts its own data, and the next fill shows it. A column made with
`with_sortable(false)` raises a plain `Clicked` for its header instead.
Dragging the edge between two headers resizes the column on its left,
unless it was made `with_resizable(false)`. The header stays at the top
while the rows scroll.

`Changed` on the table says the chosen rows changed: `table_selection` is
their range. With `UiTableOptions::with_multi_select(true)`, Shift with a
click or an arrow extends the range. `Submitted` is Enter, a gamepad's
South or a double click on a row. Every other row is a shade lighter; turn
that off with `with_zebra(false)`.

```rust
{{#include ../../examples/ui_data.rs:events}}
```

A chart has series: `add_series(chart, name)` adds one with a legend entry
and returns its index. `set_series` replaces its values, and `push_series`
appends one: a line chart keeps the last `capacity` values of each series
in a ring (`UiChartOptions::with_capacity`) and drops the oldest. Appending
makes no node and lays nothing out, so a chart can take a value every
tick. A bar chart has categories (`set_chart_categories`), and value `i`
of each series is its bar in category `i`, side by side or stacked
(`UiChartKind::StackedBar`).

```rust
{{#include ../../examples/ui_data.rs:charts}}
```

`UiChartOptions` turns on a line's fill and its points, and turns off the
axes, the grid, the legend or the tooltip. It also fixes the y range
(`with_y_range`; otherwise the range fits the values) and sets the x value
of the first point and the step between points (`with_x_start`,
`with_x_step`). The axes get "nice" ticks: steps of 1, 2 or 5 times a
power of ten. The numbers are written in the locale's style (decimal
comma, digit groups and digits; see [Localization](localization.md)), so
German shows `1.500.000` and `2,5`. Hovering a chart, or focusing it and
stepping with the arrows, shows the nearest value in a tooltip with its
series' name; `chart_point_at(chart, point)` is the same hit test for the
game.

Series take their colors from the theme's `palette`, eight colors in
order. The default palettes are the Okabe-Ito colors, which stay apart for
the common kinds of color blindness: one ordered for the dark theme, one
for the light theme.

Charts are drawn with the UI's own sprites, the same batch as every other
widget: grid lines, bars and fills are rectangles, line segments are thin
rotated quads, and points are discs. That needs no extra pipeline and works
headless and on every backend. To keep a long line cheap, a line chart
draws at most four points per pixel column: for each column, its first,
lowest, highest and last value, in order. A spike of a single value in
100 000 still shows, and the cost follows the chart's width, not its
length.

What a frame of each costs, the game's update, the UI's frame and its
draw list together. These are medians of 300 frames, in a release build on
an Apple M4 Max (`cargo run --release -p ponko_bench -- ui/table`, and
`-- ui/chart`):

| Case | Per frame |
|---|---|
| A 760 × 520 table of 100 000 rows standing still, the game setting every shown cell's text | 0.040 ms |
| The same table scrolled three rows a frame | 0.073 ms |
| A 760 × 320 line chart of 100 000 points, one value appended a frame | 0.39 ms |
| The same chart with the pointer moving over it (the tooltip following) | 0.39 ms |

A table's cost follows the rows on screen, not its length. A chart that
takes no new value and isn't resized is not fitted again; one that does
looks at each of its values once to fit its range and its pixel columns.

## Themes

`UiTheme::dark()`, which is the default, and `UiTheme::light()` are the two
built-in themes.
Besides colors, a theme has four tokens the widgets read: `spacing` (the
room inside pop-ups, rows and tabs; a control's text stays three quarters of it in
from the control's sides), `radius` (corner rounding, 0 for
square corners), `control_height` (the least height of a control whose layout
sets none: 32, and 44 where the player has a touch screen) and `tooltip_delay`
(seconds of hovering before a tooltip shows). Both built-in themes give text in every control at least 4.5:1
contrast against the control's fill in each state (idle, hovered, focused,
pressed, disabled), the WCAG minimum for body text; a test checks this.
To make a custom theme, start from either one:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_widgets.rs:theme}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:widgets_theme}}
```

</div>
</div>

In C, `PonkoUiThemeEx` holds the whole theme, the tokens included. Fill
one with `ponko_ui_theme_ex_dark` or `ponko_ui_theme_ex_light`, then
apply it with `ponko_ctx_ui_set_theme_ex`.

## Immediate widgets with the same names

The immediate UI (`ctx.immediate_ui()`) uses the same names for the
widgets it shares, so debug panels read like the retained tree:
`toggle(rect, label, &mut on)`, `slider(rect, &mut value)` and
`progress_bar(rect, value)`, next to `button`, `label` and `panel`. C has
`ponko_ctx_ui_toggle`, `ponko_ctx_ui_slider` and
`ponko_ctx_ui_progress_bar`. In C++ they are `ctx::ui_toggle`,
`ctx::ui_slider` and `ctx::ui_progress_bar`.

```rust
# use ponko::prelude::*;
# fn debug(ctx: &mut Ctx, paths: &mut bool, volume: &mut f32) {
let ui = &mut ctx.immediate_ui();
ui.toggle(Rect::new(20.0, 20.0, 160.0, 24.0), "Paths", paths);
ui.slider(Rect::new(20.0, 50.0, 160.0, 20.0), volume);
ui.progress_bar(Rect::new(20.0, 80.0, 160.0, 8.0), 0.4);
# }
```

## Screen readers

Every widget has a role: combo box, tab list, tab, tab panel, radio
group, radio button, progress bar, spinner, spin button, list, list item,
grid, grid cell, menu, menu item, splitter, window, colour well, table,
row, cell, column header or chart.
`UiAccessNode` adds what the role needs:
- `selected` for the chosen entry,
- `expanded` for a dropdown that is open or closed,
- `position` for "3 of 12",
- a number value with its range and step.

C reads these with `ponko_ui_access_state_ex`, and C++ with
`ui::access::state_of`. [Screen reader records](ui-accessibility.md)
explains how the tree reaches the system's screen reader.
