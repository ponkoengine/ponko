# Widget gallery

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/ui_widgets.rs`, `tests/ui_table.rs`, `tests/ui_chart.rs`,
> `ui_widgets_render_test.rs`, `ui_data_render_test.rs`. Platforms: Linux, macOS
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
| Progress bar | `progress_bar(parent)` / `add_progress_bar` | none (it takes no input) | progress bar (0 to 1) | none |
| Spinner | `spinner(parent)` / `add_spinner` | none | spinner (busy) | none |
| Number field | `number_field(parent, value)` / `add_number_field` | left and right step; digits type a value; confirm keeps it | spin button (value, range and step) | `Changed` |
| List | `list(parent, row_height)` / `add_list(parent, h)` | arrows choose; confirm submits | list, list item (n of m) | `Changed`, `Submitted`, `RowsShown` |
| Grid | `grid_view(parent, columns, row_height)` / `add_list(parent, h, columns)` | arrows move in two dimensions | grid, grid cell | as a list |
| Modal dialog | `push_modal(root)` | Tab and arrows stay inside it; cancel closes it | dialog | `ScreenPopped` |
| Context menu | `.context_menu(entries)` / `set_context_menu` | the secondary button, Shift+F10 or a gamepad's North opens it | menu, menu item | `Chosen(node, entry)` |
| Split panes | `split(parent, axis)` / `add_split` | arrows move the divider | splitter (the first pane's share of the length the divider leaves; 0.5, equal panes, at first) | `Changed` |
| Drag and drop | `.draggable()`, `.drop_target()` / `set_draggable`, `set_drop_target` | confirm picks up; arrows choose a target; confirm drops; cancel puts it back | | `Dropped(item, onto)` |
| Key binding | `key_binding(parent, binding)` / `add_key_binding` | confirm listens (it shows "Press a key"); the next key, mouse or gamepad button binds; Escape stops | button | `Changed` |
| Tooltip | `.tooltip(text)` / `set_tooltip` | shown at once when keys focus the node | the node's description | none |
| Table | `table(parent, columns)` (Rust only) | arrows choose rows (Shift extends with `multi_select`); confirm submits; Tab reaches the headers, confirm sorts | table, row, cell, column header | `Sorted { table, column, direction }`, `Changed`, `Submitted`, `RowsShown` |
| Line chart | `line_chart(parent)` (Rust only) | arrows step through the values (up and down change series) | chart (its tooltip is its value) | none |
| Bar chart | `bar_chart(parent)` (Rust only) | arrows step through the bars | chart | none |
| Sparkline | `sparkline(parent)` (Rust only) | none | chart | none |

"Confirm" is Enter or a gamepad's South button, and "cancel" is Escape or
East. "Arrows" means the arrow keys, the d-pad or the left stick. These
are the same `UiInput` fields the engine fills from the keyboard and from
any gamepad.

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

When a dragged node is let go on a drop target, the UI raises
`Dropped(item, onto)` and moves nothing itself: the game decides. If it
accepts the drop, it moves the node with `set_parent`.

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
entry (`index`). The older `ponko_ctx_ui_next_event` still works but
skips those kinds, and both functions read from the same queue; ABI 3
removes it ([The 1.0 C ABI](c-abi-1.0.md)).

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

`UiTheme::dark()` and `UiTheme::light()` are the two built-in themes.
Besides colors, a theme has three tokens the widgets read: `spacing` (the
room inside pop-ups, rows and tabs; a control's text stays three quarters of it in
from the control's sides), `radius` (corner rounding, 0 for
square corners) and `tooltip_delay` (seconds of hovering before a tooltip
shows). Both built-in themes give text in every control at least 4.5:1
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
grid, grid cell, menu, menu item, splitter, table, row, cell, column
header or chart. `UiAccessNode` adds what
the role needs:
- `selected` for the chosen entry,
- `expanded` for a dropdown that is open or closed,
- `position` for "3 of 12",
- a number value with its range and step.

C reads these with `ponko_ui_access_state_ex`, and C++ with
`ui::access::state_of`. [Screen reader records](ui-accessibility.md)
explains how the tree reaches the system's screen reader.
