# Retained game UI

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS) (Coin Dash's menus and settings).
> Tests: `tests/ui_retained.rs`, `tests/ui.rs`, `tests/coin_dash_menus.rs`,
> `ui_render_test.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: the packaged games run in
> a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
> 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and
> WebKit on WebGL2; offscreen render tests, required on Windows (DirectX 12 on
> the WARP software adapter) and run on Linux and macOS only where a GPU is
> found. Missing: screen readers are checked by hand (Screen reader records).
> Also missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

Build a tree once in `ctx.ui`, then update its text, values and styles.
The engine handles layout/input before frame systems and draws the tree above
scene sprites. The retained tree is the game's UI: menus, HUDs, shops, dialogs.
The immediate widgets, `ctx.immediate_ui().panel`, `label` and `button`
([Camera and UI](camera-ui.md#ui)), are for debug overlays and quick prototypes.

```rust
use ponko::ui::UiLayout;

let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 214.0).padding(24.0).gap(10.0)).id();
ctx.ui.title(menu, "Paused");
ctx.ui.button(menu, "Continue").primary().focused();
ctx.ui.button(menu, "Options");
ctx.ui.button(menu, "Quit to title");
ctx.ui.push_modal(menu);
```

![A dark panel with round corners: the title Paused, an orange button and two grey ones](images/ui-default-look.png)

This is what a menu looks like before anyone styles it. Text is easy to read
on every part, controls light up under the pointer and give a little when
they are pressed, the focused one has a ring, and on a touch screen they are
big enough for a finger. `.primary()` marks the one button a screen is about.

A menu can also be a file, that you change while the game runs and open with
one line: [Menus as files](ui-files.md). This chapter is about what both are
made of.

A node can hold a string table key instead of text and follow the game's
language ([Localization](localization.md)).

In C++ the tree is `ctx.ui_retained()`, a `ponko::ui::tree`; layouts start from
a preset (`ui::fill()`, `ui::row(40)`, `ui::fixed(220, 40)`, `ui::centered(360, 180)`)
or `ui::layout()` and are refined by chaining (`.padding(24).gap(12)`), and
paints are chained too (`ui::paint().wrap()`). In C it is the `ponko_ctx_ui_*`
functions with a flat `PonkoUiLayout` (from `ponko_ui_layout_row`, `_column`,
`_fill`, `_fixed`, `_anchored`, `_centered` or `_default`) and `PonkoUiPaint`
(see [C and C++](c-cpp.md) and below).

The tree is owned by `Ui`, independently of ECS entities. Stable `UiId` handles
identify widgets and events. Removing a subtree invalidates its IDs permanently.
Taffy supplies flexbox, grid, percentage sizes, min/max constraints, padding,
margin, gap and absolute positioning behind `UiLayout`, the one layout type. It owns
neither the renderer nor the event loop. Ponko owns interaction and appearance.

## A shop and inventory grid

A shop in code. The example `cargo run --example ui_shop` is one too, made of
[files](ui-files.md#lists).

<div class="lang-pair">
<div>

```rust
# use ponko::ui::UiLayout;
let ui = &mut ctx.ui;
let root = ui.root().layout(UiLayout::fill().padding(24.0).gap(12.0)).id();
let title = ui.label(root, "General store — choose an item");
title.layout(UiLayout::fixed(400.0, 32.0)).name("title");
let note = ui.text_input(root).text("Your order note");
note.layout(UiLayout::fixed(360.0, 36.0)).name("note");
let scroll = ui.scroll_area(root).layout(UiLayout::fill().height(360.0)).id();
// 95% wide, so the scrollbar doesn't cover the last column.
let cells = UiLayout::grid(3, 76.0).gap(8.0).width_fraction(0.95);
let grid = ui.panel(scroll).layout(cells).id();
for i in 1..=36 {
    let item = ui.button(grid, format!("Item {i}\n{} coins", i * 3));
    let item = item.layout(UiLayout::auto().padding(8.0)).wrap().border_width(1.0).id();
    ui.set_name(item, format!("item.{i}"));
}
ui.toggle(root, "Gift wrap")
    .layout(UiLayout::fixed(220.0, 28.0))
    .name("gift");
let buy = ui.button(root, "Buy selected item").primary();
buy.layout(UiLayout::fixed(220.0, 40.0)).enabled(false).name("buy");
ui.set_name(root, "shop");
ui.push_modeless(root);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shop_tree}}
```

</div>
</div>

In Rust, `ui.label(parent, text)`, `ui.title(...)`, `ui.button(...)`, `ui.panel(...)`,
`ui.scroll_area(...)`, `ui.text_input(...)`, `ui.toggle(...)`, `ui.slider(...)`
and `ui.image(...)` add a node and return a builder; chain its layout, text and
paint, and end with `.id()` when you need the id again. `ui.root()` makes a
detached panel to push as a screen. The builders are shorthand for `add_child`
plus the setters, which keep working.

An image takes no clicks. For a map the player clicks on, put the image in a
button, and work out the place from the mouse:

```rust
# use ponko::prelude::*;
/// The place on the map under a click, from 0 to 1 both ways.
fn clicked_place(ctx: &mut Ctx, map: UiId) -> Option<Vec2> {
    let rect = ctx.ui.clicked(map).then(|| ctx.ui.rect(map))??;
    Some((ctx.input.mouse_pos() - rect.min) / rect.size())
}
# let _ = clicked_place;
```

`UiLayout` has the words for where things go, so no screen needs its own
layout helpers:

| You want | You write |
|---|---|
| a menu in the middle, a clock in a corner | `UiLayout::auto().pin(UiPin::Center)`, `.pin(UiPin::TopRight).offset(-16.0, 16.0)` |
| a size | `.width(300.0)`, `.height(40.0)`, `.width_fraction(0.5)`, `.fill_width()`, `.fill_height()`; `fixed(w, h)` never shrinks |
| limits, a fixed shape | `.min_width(..)`, `.max_width(..)`, `.min_height(..)`, `.max_height(..)`, `.aspect(16.0 / 9.0)` |
| children below each other or side by side | `.vertical()`, `.horizontal()`, `.wrapping()` to go on in the next line |
| a grid | `UiLayout::columns(4)`, columns of different widths with `columns_of([3.0, 1.0])`, rows of one height with `grid(4, 48.0)`; a child over several cells: `.spanning(2, 1)` |
| space | `.gap(8.0)` between children, `.padding(16.0)` inside the edge, `.margins(l, t, r, b)` outside it; `.gaps(x, y)` and `.paddings(l, t, r, b)` for each side |
| children in the middle, at the end | `.align(UiAlign::Center)` across the flow, `.spread(UiSpread::Between)` along it, `.align_self(..)` for one child |
| the space that is left | `.grow(1.0)` |
| the edges of the window, under a notch too | `.bleed(true)` |
| left and right the same in every language | `.mirrored(false)` |

`fill()`, `row(height)`, `column(width)`, `centered(w, h)` and
`anchored(x, y, w, h)` (in fractions of the parent, of the window for a screen
root) are shapes to start from. A pinned node is out of the flow: it takes no
room from its siblings. [One menu for every screen](ui-layout.md) has more on
flow and pins, with pictures.

```rust
use ponko::ui::{UiLayout, UiPin, UiSpread};

let screen = ctx.ui.root().layout(UiLayout::fill()).id();
let bar = UiLayout::auto().pin(UiPin::Top).fill_width().horizontal().spread(UiSpread::Between).padding(12.0);
let bar = ctx.ui.panel(screen).layout(bar).id();
ctx.ui.label(bar, "Level 3");
ctx.ui.label(bar, "120 coins");
let map = UiLayout::auto().height(320.0).aspect(1.5).pin(UiPin::Center);
let map = ctx.ui.panel(screen).layout(map).id();
let town = UiLayout::fixed(20.0, 20.0).pin(UiPin::TopLeft).offset(150.0, 90.0);
ctx.ui.button(map, "").layout(town).radius(10.0);
ctx.ui.label(map, "Old road").rotated(-0.6).layout(UiLayout::auto().pin(UiPin::Center));
```

In C++ the words are those of `ponko::ui::layout`:

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_pins}}
```

`hidden()` takes a node and its subtree out of layout, drawing, input and the
accessibility tree; set the layout again without it to show the node.

What these words don't cover (named grid lines, templates) goes through
`UiLayout::unstable_custom(style)`, a style of the layout library
([Taffy](https://docs.rs/taffy/0.15.1/taffy/)) as it is, with
`unstable_style()`, `unstable_style_mut()` and `into_unstable_style()` to read
and edit one. The `unstable_` in each name says that it changes when ponko
moves to another version of that library. In such a style, `Position::Relative`
makes a container the box its pinned children are placed in.

To crop a panel's children to its rectangle, use the Rust builder
`.clip_children(true)`. It clips both drawing and pointer hit tests
while leaving the children's layout and positions intact. For decoration
over an interactive control, use `.pointer_events(false)` so the node is
skipped in pointer hit tests. Its descendants and keyboard interaction
remain available.

Give a scroll view a bounded size; `fill()` shrinks to the space its siblings
leave. `UiWidget::Scroll` clips descendants and supports wheel scrolling,
content dragging and a vertical scrollbar. `set_scroll` uses unscaled layout
units and clamps offsets during layout. Nested scroll views intersect clips.
Navigation scrolls the focused widget into view.

A press in a scroll view is still a click after the mouse moved up to 6 units,
or a finger up to 12; further than that it drags the content, which starts to
move there. `UiNavigation::with_drag_distances` sets the two. Content that is
let go while it moves goes on and slows down, until a press, the wheel or its
end stops it. With [less movement](player-settings.md) it stops at once.

The theme's `radius` rounds panels and controls; `.radius(18.0)` gives one node
its own corners, and `.radius(UiCorners::top(8.0))` or
`.radius([8.0, 8.0, 0.0, 0.0])` (clockwise from the top left) each corner its
own. `.rotated(angle)` turns a node and what is in it about its middle, or about
its `.pivot(..)`: names on a map, a dial's hand, [a card](ui-animation.md#a-hand-of-cards).
It is clicked where it is drawn; its place in the layout stays.

A text field shows `.placeholder("Your name")` until something is typed, and
`.max_length(16)` stops typing and pasting at 16 characters.

A press on a label, a picture or a panel inside a button is a press on that
button, so a card with a picture and a price in it is one button. For a
picture or a label that lies over other things and is not part of them, use
`.pointer_events(false)`.

Pictures are drawn with the colors they have, whatever the theme's text color
is. `.color(..)` tints a picture, as `color` in a menu file does for an `image`.
For a Rust
textured button whose image should show hover or pressed colors, enable
`.texture_state_tint(true)`. The state color multiplies the texture's
normal tint, including alpha, and follows the theme's state transition.

On a plain Rust label, `.label_fit(10.0)` allows the font to shrink as
needed for its content box, down to 10 logical units. If the minimum still
overflows, the existing text clip applies. `.label_vertical_center(true)`
centers its lines vertically and composes with horizontal alignment.
Use a bounded layout such as `UiLayout::fixed(w, h)` when the label needs
to fit within specific dimensions.

Colors and text defaults come from the tree's theme:
`ui.set_theme(UiTheme { panel, control, accent, text, title, text_size, title_size, .. })`.

<div class="lang-pair">
<div>

```rust
let mut tree = ponko::ui::Ui::default();
let mut theme = tree.theme().clone();
theme.accent = Color::rgb(1.0, 0.6, 0.1);
theme.title_size = 32.0;
tree.set_theme(theme); // nodes keep the paint set on them
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_theme}}
```

</div>
</div>

Every new node takes its `UiPaint` from the theme for its widget, and a title
(`ui.title(parent, text)`) takes the theme's title color and size; paint set on
a node (`.color(..)`, `.size(..)`, `set_paint`) overrides it, and a later
`set_theme` changes only the fields a node didn't set. The screen's theme also
styles the immediate widgets: `set_theme` updates `ctx.ui.immediate.style`
the same way (`UiTheme::style()` is the style it gives them), keeping fields
set there by hand, and so do their font and button border (`UiTheme::font`,
`UiTheme::border_width`). C++: `tree.theme()`, `tree.set_theme(t)` with a `ui::theme`;
C: `ponko_ctx_ui_theme_ex`, `ponko_ctx_ui_set_theme_ex` with a `PonkoUiThemeEx`.
Text that stands straight on the game's picture, a HUD for example, has a thin
soft edge that keeps it readable over anything (`UiTheme::text_halo`);
`.text_outline(Color::BLACK, 2.0)` and `.text_shadow(vec2(2.0, 2.0), color)` give
a label a line or a shadow instead, and `UiTheme::text_outline` and
`text_shadow` give them to every text ([Outlines and
shadows](camera-ui.md#outlines-and-shadows)).
The theme's `palette` gives chart series their colors (see [Tables and
charts](ui-widgets.md#tables-and-charts)).
`ui.paint(id)` (C++: `resolved_paint(id)`, C: `ponko_ctx_ui_paint`) reads what
a node is drawn with.

### Finding nodes by name

A system that didn't build a screen finds its nodes by name, so no resource
of ids is needed: `.name("shop.buy")` on a builder (or `ui.set_name(id, ..)`)
names a node, and `ui.find("shop.buy")` returns its id; `ui.name(id)` reads it
back. A name belongs to one node of the tree: naming another node the same
moves it, an empty name takes it off, and removing the node frees it. Dotted
names are only a convention. For a screen that reacts only to clicks, take
the last click, `ui.events().filter_map(UiEvent::clicked).last()` (C and C++
have `take_click`, which does that). C++: `set_name`, `find`, `name`, `take_click`
on the tree; C:
`ponko_ctx_ui_set_name`, `ponko_ctx_ui_find`, `ponko_ctx_ui_name`,
`ponko_ctx_ui_take_click`.

A lookup by name hashes the string, so don't do it every frame: look names
up when an event arrives (as the shop below does), or once after building
the screen, keeping the ids. `ui.try_find(name)` is `find` for a node that
must be there: a name no node has is an error that lists the names there
are, so a typo shows where it was made instead of as a `None` later (C++:
`tree.try_find(name)`, a `ponko::result`; C: `ponko_ctx_ui_try_find`,
`PONKO_NOT_FOUND` with the names in `ponko_last_error`).

`UiPaint` supplies background colors for normal/hover/pressed/disabled states,
borders, font, line height, text color, wrapping and horizontal alignment
(`align`, a `text::TextAlign`:
`Start`, `Center` or `End` of the line, following its writing direction).
Controls show hover, press and focus. A panel, a label or a picture keeps
its background, unless you give it a `hover` or `pressed` color of its own,
as for a card that can be clicked. A drop target does show it while a dragged
item would land there.
Controls (buttons, checkboxes, text fields, ...) draw their text in the
middle of their height, at least ¾ of the theme's `spacing` in from their
sides; buttons centre it across too (`align` is `Center` in their default
paint, `Start` for the rest). Set `texture` for an image or textured panel (all of it, or
a part: `sheet.image(3)`), and `slice` to the source border
size in texture pixels for nine-slice backgrounds; with `tiled` the edges and the
middle repeat instead of being stretched. `mask` shows the node, and everything in
it, only inside a picture laid over it: a round portrait, a minimap in a frame.
`UiWidget::Toggle` uses
zero/one values; `Slider` uses normalized 0..1 values. Read them with `value`
after a `Changed` event. Changes made with setters do not emit user events.

## Named grid areas and repeat tracks

Template areas name rectangular regions. A row is a space-separated list of names;
`.` (or multiple dots) leaves a cell unnamed. All rows must have equal widths and
each name must fill a rectangle. C/C++ rejects invalid templates with a status
message. Names are UTF-8 identifiers using letters, digits, `_` and `-`, without
CSS escapes; reserved CSS keywords and names starting with digits are rejected.

<div class="lang-pair">
<div>

```rust
use ponko::ui::{Ui, UiWidget, unstable_taffy::*};
use ponko::ui::unstable_taffy::style_helpers::*;
let mut tree = ponko::ui::Ui::default();
let dashboard = tree.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::unstable_custom(Style {
    display: Display::Grid,
    size: Size { width: length(600.0), height: length(400.0) },
    grid_template_columns: vec![repeat(2, vec![fr(1.0)])],
    grid_template_rows: vec![length(40.0), fr(1.0)],
    grid_template_areas: Some(GridTemplateAreas {
        row_count: 2, column_count: 2,
        areas: vec![
            GridTemplateArea { name: "header".into(), row_start: 1, row_end: 2, column_start: 1, column_end: 3 },
            GridTemplateArea { name: "side".into(), row_start: 2, row_end: 3, column_start: 1, column_end: 2 },
            GridTemplateArea { name: "main".into(), row_start: 2, row_end: 3, column_start: 2, column_end: 3 },
        ],
    }),
    ..Style::default()
}));
let placement = GridPlacement::NamedLine("main".into(), 0);
let main = tree.add_child(dashboard, ponko::ui::UiWidget::Label, ponko::ui::UiLayout::unstable_custom(Style {
    grid_column: Line { start: placement.clone(), end: placement.clone() },
    grid_row: Line { start: placement.clone(), end: placement },
    ..Style::default()
}));
tree.set_text(main, "Content");
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_grid_areas}}
```

</div>
</div>

C keeps `PonkoUiTrack` and the original flat track arrays unchanged. For repeats,
use `PonkoUiTemplateTrack` arrays in `grid_template_columns`/`grid_template_rows`;
a nonzero component count overrides the corresponding original track array.
`repetition` is 0 for a single `track`, 1 for `count` repetitions of `tracks`,
2 for auto-fill, or 3 for auto-fit. Repeat fragments cannot contain repeats.
C++ accepts `ui::repeat(3, ui::fr(1))`, multi-track fragments such as
`ui::repeat(2, {ui::track_points(40), ui::fr(1)})`, and
`ui::auto_fill(ui::track_points(100))` / `ui::auto_fit(ui::track_points(100))`.
Automatic repeats require fixed point or percentage tracks throughout the axis
and at most one automatic repeat per axis, following taffy's supported subset.

`column_names({"left", "middle split", "right"})` and `row_names(...)` name
line boundaries. With repeats these are component boundaries, rather than every
expanded track; use `ui::repeat(3, ui::fr(1)).names({"start", "end"})` for names inside
a repeat fragment. Supply exactly one more name set than repeated tracks.
`tree.set_grid_named_line(node, 0, false, "middle", 1)` places a column start at
the first matching line (axis 1 selects rows, `true` selects the end). Negative
occurrences count backwards; zero also resolves implicit area start/end names.
Unknown names follow taffy's implicit-line placement rules. Nested repeats are
not supported by taffy.

A named span (CSS `span 2 edge`) reaches the `count`-th line called `name`
from the other edge. It only means something when that other edge is a line
number; against an automatic edge taffy treats it as a span of one track.

<div class="lang-pair">
<div>

```rust
use ponko::ui::unstable_taffy::*;
use ponko::ui::unstable_taffy::style_helpers::*;
let mut tree = ponko::ui::Ui::default();
// Four 100-point columns; lines 3 and 5 are both called "edge".
let strip = tree.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::unstable_custom(Style {
    display: Display::Grid,
    size: Size { width: length(400.0), height: length(40.0) },
    grid_template_columns: vec![length(100.0), length(100.0), length(100.0), length(100.0)],
    grid_template_column_names: vec![vec![], vec![], vec!["edge".into()], vec![], vec!["edge".into()]],
    ..Style::default()
}));
// From line 1 to the second "edge" line: all four columns.
let banner = tree.add_child(strip, ponko::ui::UiWidget::Label, ponko::ui::UiLayout::unstable_custom(Style {
    grid_column: Line { start: line(1), end: GridPlacement::NamedSpan("edge".into(), 2) },
    ..Style::default()
}));
tree.set_text(banner, "Sale");
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_named_span}}
```

</div>
</div>

C: `ponko_ctx_ui_set_grid_named_span(ctx, target, node, axis, end, name, count)`,
with `count` from 1 to 65535.

C can use the layout descriptor fields or change existing nodes with
`ponko_ctx_ui_set_grid_template_areas`, `ponko_ctx_ui_set_grid_line_names`,
`ponko_ctx_ui_set_grid_area`, `ponko_ctx_ui_set_grid_named_line` and
`ponko_ctx_ui_set_grid_named_span`.
Each takes the same screen or world-panel `target` as other UI calls. Inputs
are copied during the call. Passing zero area/name rows clears those definitions;
an empty area name restores automatic placement. `set_layout` replaces the whole
style, including areas and names. The C layout struct grew, so rebuild native
callers against the regenerated header.

## Screen stack and modal dialogs

<div class="lang-pair">
<div>

```rust
# use ponko::ui::UiLayout;
# let ui = &mut ctx.ui;
// A detached screen can be reused after it is popped: 180 pixels from the
// top here (without `top`, in the middle of the window).
let panel = UiLayout::centered(360.0, 180.0).top(180.0).padding(20.0).gap(12.0);
let dialog = ui.root().layout(panel).name("dialog").id();
ui.label(dialog, "")
    .layout(UiLayout::fixed(320.0, 40.0))
    .name("message");
let confirm = ui.button(dialog, "Confirm purchase").primary();
confirm.layout(UiLayout::fixed(240.0, 36.0)).name("confirm");
ui.button(dialog, "Back")
    .layout(UiLayout::fixed(240.0, 30.0))
    .name("cancel");
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shop_dialog}}
```

</div>
</div>

Push a detached root with `push_modeless(root)` for a menu or page, or
`push_modal(root)` for a dialog; `push_screen_with_mode(root, mode)` takes the
`ScreenMode` as a value, for code that decides it at run time. All screens
render in stack order; only the top receives input, even when it is modeless. A
modal screen dims earlier screens, owns pointer input outside its rectangle
too, and is a dialog to screen readers. `ScreenMode` is `#[non_exhaustive]`:
give a `match` on it a `_` arm. (0.3.0 removed `push_screen(root, modal: bool)`;
C has `ponko_ctx_ui_push_screen_with_mode` and C++
`push_screen(root, ponko::ui::screen_mode::modal)`, `push_modal` and
`push_modeless`.) Pop with
`pop_screen()`; nodes remain available for reuse. Popping never removes
them: the game does, with `ui.remove(root)` (the root and everything under
it), and the freed slots go to the next nodes made. Push the same root again
to show a menu you keep; remove a menu you build fresh each time it opens
after you pop it, or every opening adds a menu's worth of nodes for the rest
of the session. Escape/gamepad East pops the
top screen and emits `ScreenPopped`, consuming the rest of that input snapshot.
The previous screen's focus is restored when possible. Even the last screen can
be popped; game code decides whether to reopen it.

### Where the focus starts

A screen opens with nothing focused, so a keyboard or gamepad player would
press Tab or an arrow key before Enter does anything. Mark the node it
should open on with `.focused()` (or `ui.set_initial_focus(id, true)`): every
push of that screen focuses it, so the menu is ready for Enter at
once, and opens on it again the next time it is pushed. `ui.set_focus(id)`
moves the focus from code at any time, and `ui.clear_focus()` takes it away.
Given a row or a whole [UI file](ui-files.md), `set_focus` finds the button in it:
the one marked to start on, or else the first. It returns `false`, and leaves the
focus alone, if there is nothing that can take it: no button, text input, toggle or
slider, or only ones that are disabled, hidden or not on the top screen.

```rust
# use ponko::prelude::*;
# use ponko::ui::UiLayout;
# fn build(ctx: &mut Ctx) {
let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 200.0).gap(12.0)).id();
ctx.ui.button(menu, "Play").layout(UiLayout::row(44.0)).focused();
let quit = ctx.ui.button(menu, "Quit").layout(UiLayout::row(44.0)).id();
ctx.ui.push_modeless(menu); // Play has the focus
ctx.ui.set_focus(quit); // now Quit has it
# }
```

C++: `tree.set_initial_focus(id)`, `tree.set_focus(id)` and
`tree.clear_focus()`; C: `ponko_ctx_ui_set_initial_focus`,
`ponko_ctx_ui_set_focus` (`PONKO_INVALID_ARGUMENT` if nothing in the node can
take the focus) and `ponko_ctx_ui_clear_focus`.

### HUDs

A HUD (a score, a health bar, a counter in a corner) is UI that is always
shown and never takes input. Build it as a detached root and show it with
`ui.show_hud(root)` instead of pushing it: it is drawn below every screen,
Escape never closes it, its nodes take no clicks and no focus (clicks go
through to the world), and it doesn't make `wants_pointer()` or
`wants_keyboard()` true, so the game keeps its keys. Screens open and close
above it as usual. `ui.hide_hud(root)` takes it down (its nodes stay) and
`ui.is_hud(root)` tells whether it is up; assistive technology reads it,
inert, under the screens. Anything the player clicks belongs on a screen, or
on a desk when the game goes on beside it, such as a tool bar.

A panel that fills the screen to hold others takes the clicks meant for the
world under it, on a desk too. `.pointer_events(false)` on it lets them
through; the buttons in it still work.

Floating windows that sit beside the game, the player moving them about
while still playing, go on a desk (`ui.desk()`, see [Floating
windows](ui-widgets.md#floating-windows)): a screen whose bare background
lets the pointer and the keys through to the world.

```rust
# use ponko::prelude::*;
# use ponko::ui::UiLayout;
# fn build(ctx: &mut Ctx) {
let corner = ctx.ui.root().layout(UiLayout::fill().padding(16.0)).id();
ctx.ui.label(corner, "Coins: 0").name("hud.coins");
ctx.ui.show_hud(corner);
# }
```

A root is a panel, painted in the theme's panel color, but a HUD lies over
the game: a HUD root that fills the window (`UiLayout::fill()`, padding
allowed) draws no background of its own, so the game shows around its
labels. Its children draw as usual. Give it a background
(`.background(color)` or `set_paint`) and it draws that one, the theme's
own panel color included (`.background(ctx.ui.theme().panel)`), for a HUD
that is meant to hide what is behind it. A smaller HUD root (a box in a
corner) and every screen keep the theme's panel.

C++: `tree.show_hud(root)`, `tree.hide_hud(root)` and `tree.is_hud(root)`;
C: `ponko_ctx_ui_show_hud`, `ponko_ctx_ui_hide_hud` and `ponko_ctx_ui_is_hud`.

On a phone, give a HUD or a screen `.inside_safe_area()` when it is made
(`ctx.ui.set_inside_safe_area(root, true)`) and it is laid out clear of the
notch, the home bar and the rounded corners, in `ctx.window.safe_area()`; see
[Touch](touch.md#notches-home-bars-and-rounded-corners). Roots are laid out
in the whole window by default (Rust-only so far).

## Events, navigation and ownership

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::ui::UiEvent;
pub fn shop(ctx: &mut Ctx) {
    // UI input and layout ran before this system. Names are looked up only
    // when something was clicked, not every frame.
    let ui = &mut ctx.ui;
    if let Some(clicked) = ui.events().filter_map(UiEvent::clicked).last() {
        let [title, buy, message, dialog] = ["title", "buy", "message", "dialog"].map(|n| ui.try_find(n).unwrap());
        let clicked = ui.name(clicked).unwrap_or_default().to_owned();
        if let Some(item) = clicked.strip_prefix("item.") {
            ui.set_enabled(buy, true);
            ui.set_text(buy, format_args!("Buy item {item}"));
            ui.set_text(message, format_args!("Buy item {item}?"));
        } else if clicked == "buy" {
            ui.push_modal(dialog);
        } else if clicked == "confirm" || clicked == "cancel" {
            ui.pop_screen();
            if clicked == "confirm" {
                ui.set_text(title, "Purchase complete!");
            }
        }
    }
    // Tab/arrows or d-pad navigate; Enter/South confirms; Escape/East pops the top
    // screen, even the shop: nothing else is here, so it reopens. A modal screen
    // also owns the outside pointer.
    if ctx.ui.top_screen().is_none() {
        let shop = ctx.ui.try_find("shop").expect("build named the shop");
        ctx.ui.push_modeless(shop);
    }
    if !ctx.ui.wants_pointer() { /* world pointer actions */ }
    if !ctx.ui.wants_keyboard() { /* world keyboard/gamepad actions */ }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shop_events}}
```

</div>
</div>

A small menu needs neither ids nor a loop. Give a button an action, a word of
yours, and ask for it:

```rust
# let menu = ctx.ui.root().id();
ctx.ui.button(menu, "Quit").action("quit");
// later, in a system:
if ctx.ui.action(menu, "quit") {
    ctx.quit();
}
```

It is true once for each system, for whatever the player used: a button that
was pressed, a toggle, a slider or a list that changed, a text field left with
Enter. With an id, `ctx.ui.clicked(id)` asks the same of a button.

`events()` gives `Clicked`, `Changed`, `Submitted`, `ScreenPopped` and the
other events, oldest first. Every system has its own place in them, as with
`ctx.events`: a menu and a HUD that both read see the same click. Events left
unread (stopping early) are there at the next call; `ui.next_event()` takes one at a time, for a loop that changes the tree
(C++: `tree.events()` or `tree.next_event()`; C: `ponko_ctx_ui_next_event_ex`, one
tagged `PonkoUiEventEx` at a time, `PONKO_NOT_FOUND` when none are left).
Unread events expire by the rule of `ctx.events`: after two frames, and when
the slowest simulation system had its chance. Those of a node that is removed
go with it. `UiEvent` and `UiWidget` are
`#[non_exhaustive]`: a `match` on them needs a `_` arm. Event IDs avoid callbacks borrowing
the context and game state simultaneously.

Tab/Shift-Tab traverses enabled controls. Arrows, d-pad and left stick use spatial navigation;
Enter, Space or gamepad South activates the focused control. Text inputs reserve
left/right, Home/End, Backspace/Delete, Shift-selection and Ctrl/Cmd-A for editing,
and Ctrl/Cmd-C, X and V to copy, cut and paste; Enter submits. Clicking/dragging selects text. Text is UTF-8 with scalar-boundary
editing: the arrows and Backspace go by code point, so an emoji made of several
takes several presses. For IME composition see [below](#typing-with-an-input-method-ime).
Native committed Unicode is available to both UI and games as `ctx.input.typed_text()`.
Custom hosts/tests can supply it through `ctx.input.insert_text()`.

An arrow moves to the nearest control in line with the focused one: going up
or down, one that shares some of its width; going sideways, some of its height.
Where several are side by side in the next row, it takes the one closest to
straight ahead, and only when nothing is in line does it look off to the side.
So Down visits every row of a settings page, whatever the width of its
controls. The rows a scroll area hides come before what is past the area. Where
position isn't enough, name a control's neighbour:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::ui::{Ui, UiDirection, UiId};
# fn wrap(ui: &mut Ui, first: UiId, last: UiId) {
// Up from the first control wraps around to the last one, and back.
ui.set_neighbor(first, UiDirection::Up, Some(last));
ui.set_neighbor(last, UiDirection::Down, Some(first));
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_neighbor}}
```

</div>
</div>

A name goes one way and gives way to position while that control is hidden or
disabled. A control that uses a direction itself (left and right on a slider)
keeps it.

### Held keys and gamepad buttons

The arrow keys, the d-pad, the left stick, Backspace and Delete repeat while
they are held: one step at once, then, after `repeat_delay` seconds,
`repeat_rate` steps a second. Enter, Escape and a gamepad's confirm and cancel
never repeat. A held arrow stops at the end of a list instead of leaving it,
and a direction held while a menu opens waits for a new press. The left stick
counts from half way out, in the one direction it points along most.

`UiNavigation` holds these settings, the buttons that confirm, cancel and open
a context menu, and whether the left stick moves the focus at all. World panels
follow the screen's UI. Offer the delay and rate on an accessibility page:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::input::GamepadButton;
# use ponko::ui::UiNavigation;
# fn apply(ctx: &mut Ctx) {
ctx.ui.set_navigation(
    UiNavigation::default()
        .with_repeat_delay(0.8)
        .with_repeat_rate(5.0)
        .with_confirm(GamepadButton::East)
        .with_cancel(GamepadButton::South),
);
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_navigation}}
```

</div>
</div>

A test or a host that calls `Ui::frame` itself gives what is held in
`UiInput::keys_held` (with `dt`, the frame's time) and gets the same steps.

### Scrolling without a mouse

A scroll area that holds nothing the focus can go to (credits, a licence, quest
text) takes the focus itself while its content doesn't fit. The arrows and the
d-pad then scroll it, and once it is at the end, the next press moves on. An
area with controls in it scrolls as the focus moves through them.
`ui.set_scroll_focus(area, true)` or `false` decides it yourself (C++:
`tree.set_scroll_focus`).

Page Up, Page Down, Home and End scroll the area the focus is on or in, else
the one under the pointer. On a list they move the choice, and in a text field
Home and End move the caret. A gamepad's right stick scrolls the area or list
the focus is on or in. A host that builds its own input gives them in
`UiInput::keys_held` (`page`, `right_stick`) and `UiInput::home` and `end`.

### Typing without a keyboard

A player on the sofa has a controller and no keys. When they confirm a text or
number field, a keyboard opens at the lower edge of the window, in the game's
theme. It takes no code:

- It has the letters of the [game's language](localization.md): QWERTZ with
  umlauts in German, AZERTY in French, Cyrillic, Greek, Hebrew or Arabic
  letters with a key for Latin ones. A language that is written with an input
  method gets Latin letters.
- A key that is held offers its other letters: `é è ê` on `e`, `ß ś š` on `s`.
- A number field gets digits.
- West deletes, North types a space, Start is done and East closes it; the keys
  show these buttons as they are printed on the player's controller. What was
  typed stays either way.
- The field sends the same `Changed` and `Submitted` as with real keys, and the
  screen it is on moves up while the keyboard would cover it.
  `ctx.window.keyboard_inset()` says how much is covered.
- A screen reader reads the keys. Their words (`ui.keyboard.shift`, `.delete`,
  `.space`, `.done`, `.left`, `.right`) can stand in the string tables.

Where the system has a keyboard of its own, that one opens: on a phone, and
[on a Steam Deck](steam.md#steam-deck-and-big-picture-text-input). In a browser,
the engine's keyboard opens for a finger too.

```rust
# use ponko::prelude::*;
use ponko::ui::OnscreenKeyboard;

# Game::new("t", 1, 1).run_headless_with(0, |ctx| {
// For every click on a field too: a kiosk with a touch screen.
ctx.ui.set_onscreen_keyboard(OnscreenKeyboard::Always);
# });
```

`OnscreenKeyboard::Never` leaves confirming a field to the game: it sends
`Submitted`. From C and C++ the keyboard opens by itself as well; there is no
call to change when yet.

### Typing with an input method (IME)

Players typing Chinese, Japanese, Korean and many other scripts compose each
word with an input method editor: they type the sound (`nihon`, `zhongwen`,
`ㅎ` `ㅏ` `ㄴ`), the IME shows it as a *preedit* and offers candidates in a
window near the caret, and picking one *commits* it. Text inputs handle this
on their own:

- While a text input has the focus, the engine allows IME for the window and
  puts the candidate window at the input's caret. It turns IME off again when
  the focus leaves text inputs, so keys in the rest of the game stay keys.
- The preedit is drawn at the caret, underlined, with the IME's own caret in
  it; the part the IME is converting is underlined thicker. It is not part of
  the input's text: `ui.text(id)` is only what was committed, and
  `ui.preedit(id)` is what is being composed.
- The commit is typed like any text (`UiEvent::Changed`). A cancelled
  composition leaves the field as it was.
- While a composition goes on, Enter, Escape, Backspace, Delete, Home, End,
  the arrows and select-all belong to the IME: Enter picks a candidate rather
  than submitting, Escape cancels the composition rather than closing the
  screen.
- If the focus moves (a click, Tab, or `set_focus` from a system) in the
  middle of a composition, the composition is dropped, not committed into the
  next field, and the window system is told to forget it.
- A field for digits, a key binding or a password can refuse IME:
  `ui.text_input(root).ime_allowed(false)` (or `ui.set_ime_allowed(id, false)`).

A game with text widgets of its own does the same with `ctx.input`:
`set_ime_allowed(true)` while its widget has the focus,
`set_ime_cursor_area(rect)` at its caret, `preedit()` and `preedit_cursor()` to
draw the composition, `typed_text()` for what is committed, `composing()` to
leave Enter and the arrows alone mid-composition, and `cancel_composition()`
when the widget loses the focus.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
struct Chat {
    open: bool,
    text: String,
}

fn chat_box(ctx: &mut Ctx, chat: &mut Chat) {
    ctx.input.set_ime_allowed(chat.open);
    if !chat.open {
        return;
    }
    let caret_x = 20.0 + ctx.gfx.measure_text(&chat.text, 18.0).x;
    ctx.input.set_ime_cursor_area(Rect::new(caret_x, 400.0, 1.0, 18.0));
    chat.text.push_str(ctx.input.typed_text()); // committed text, IME or not
    let shown = format!("{}{}", chat.text, ctx.input.preedit()); // the composition, after the text
    ctx.gfx.draw_text(&shown, vec2(20.0, 400.0), 18.0, Color::WHITE);
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ime_own_widget}}
```

</div>
</div>

Tests replay compositions with input scenarios, through the same path as the
window's events: `InputScenario::ime(tick, ImeEvent::preedit("にほん",
Some((9, 9))))`, then `ImeEvent::Commit("日本".into())`; `ImeEvent::cancel()`
cancels. In the JSON format the steps are `ime_preedit` (`text`, optional
`cursor`), `ime_commit`, `ime_enabled` and `ime_disabled`.
`tests/ime.rs` replays Japanese, pinyin and Hangul compositions, cancels, and
focus moving mid-composition. `Ui::frame` takes the composition in
`UiInput::preedit`, `preedit_cursor` and `composing`, and a custom host reads
`ui.wants_ime()`, `ui.ime_area()` and `ui.composition_interrupted()` to drive
its own window.

On the desktop the window system's IME (Windows, macOS, X11 and Wayland)
reaches the engine through winit. In a browser, where the canvas can't take
composition events, the engine focuses a hidden text box at the caret while
IME is allowed and reads the browser's composition events from it. World-space
panels show no preedit and don't place the candidate window. The scripted
tests check everything after the window system's events; each OS's own IME,
and each browser's, is checked by hand.

### Who has the pointer, the keyboard and the wheel

A game that is clicked and dragged in under its UI asks three questions
of `ctx.ui` before it reacts to input in the world. They cover the
retained tree and the immediate widgets alike, and answer for the current
frame from its first system on: the UI takes the frame's input before
any system runs.

- `wants_pointer()`: the pointer is the UI's. True over a widget of the
  top screen or a HUD that takes the pointer (a window, an open pop-up or
  menu), over an immediate widget, the inspector or a world-space panel,
  and while a modal screen is open. A node made with
  `pointer_events(false)` lets the pointer through: a desk's bare area
  between its windows, a see-through overlay. A press belongs to where it
  went down until it is let go: a drag that starts on a window, a slider
  or an immediate widget stays the UI's wherever it goes, and a drag that
  starts in the world (a selection box, a camera pan) stays the game's
  while it crosses windows.
- `wants_keyboard()`: the keys are the UI's: a screen is open and takes
  them, or a text field has the focus (on a desk, a window's text field;
  a desk with nothing focused leaves the keys to the game). A HUD never
  takes them. A click that focuses a text field takes the keys in the
  same frame.
- `wheel_consumed()`: the scroll wheel moved this frame and went to the
  UI (it scrolled a list, a table or a scroll area, or the pointer is over
  UI that stands between it and the world). Zoom the camera only when it
  is false.

On a touch screen the pointer is the first finger. Between touches there
is no pointer: `wants_pointer()` is true in the frame a finger lifts from
a button and false after it, wherever that finger was.

```rust
# use ponko::prelude::*;
struct Tool {
    zoom: f32,
    selecting: Option<Vec2>,
}

fn world_input(ctx: &mut Ctx, tool: &mut Tool) {
    // A click on a window, or a drag that began on one, is the UI's.
    if ctx.input.mouse_pressed(MouseButton::Left) && !ctx.ui.wants_pointer() {
        tool.selecting = Some(ctx.mouse_world());
    }
    if ctx.input.mouse_released(MouseButton::Left) {
        tool.selecting = None;
    }
    // The wheel scrolls the list under the pointer, or zooms the map.
    let wheel = ctx.input.mouse_wheel().y;
    if wheel != 0.0 && !ctx.ui.wheel_consumed() {
        tool.zoom = (tool.zoom * 1.1f32.powf(wheel)).clamp(0.25, 8.0);
    }
    // Typing a name into a window's text field doesn't move the camera.
    if !ctx.ui.wants_keyboard() && ctx.input.key_down(Key::W) {
        ctx.camera.position.y -= 4.0;
    }
}
```

These queries do not erase raw game input: game code uses them to
suppress world actions. UI screen changes cancel pointer capture, so
releasing a dialog button cannot activate an underlying screen.
`tests/ui_pointer_ownership.rs` drives each case headless, with the mouse
and with a finger.

## Rich text

A label with one font, size and color can't show a speaker's name in their
color, an input glyph ("press Ⓐ") or a link without several labels laid out
by hand. A rich node reads its text as a small markup instead
(`ui.set_rich(id, true)`, or `.rich()` on a builder), and the runs wrap,
align and shape together as one paragraph:

| Markup | Shows |
|---|---|
| `[color=#ffcc00]…[/color]` | the text in a color: `#rgb`, `#rrggbb`, `#rrggbbaa`, or `white`, `black`, `gray`, `red`, `green`, `blue`, `yellow` |
| `[b]…[/b]` | bold: the font named `bold`, else the node's font drawn heavier |
| `[i]…[/i]` | italic: the font named `italic`, else the run's own font slanted |
| `[font=name]…[/font]` | a font named with `ui.set_inline_font(name, font)` |
| `[size=24]…[/size]` | a font size in UI units; the line grows to fit it |
| `[u]…[/u]` | underlined |
| `[link=target]…[/link]` | a clickable range, underlined |
| `[img=name]`, `[img=name alt="A"]` | an image named with `ui.set_inline_image(name, texture)`, as tall as the text; a screen reader reads `alt` (else the name) |
| `[action=jump]` | the buttons that an action is bound to, on the device the player uses |
| `[[` | a `[` |

`[b]` and `[i]` work with one font file. Name a bold or an italic face with
`ui.set_inline_font("bold", bold_font)` or `ui.set_inline_font("italic",
italic_font)` and they use it; without one, bold draws the run's font
heavier and italic slants it (12 degrees to the right, from the baseline;
`ctx.gfx.set_italic_slant_degrees(degrees)` sets another angle for all slanted
text). A slanted run measures a little wider than upright, so the lean of
its last letter doesn't touch what follows. The two combine: `[b][i]…[/i][/b]`
is the bold font slanted, and a font asked for inside italics
(`[i][font=mono]…[/font][/i]`) is slanted too. Only a run in the `italic`
font itself is left as it is.

A whole label, button caption, toggle or text input goes italic with
`.italic()` on its builder (`ui.set_italic(id, true)` later), rich or not:

```rust
# use ponko::prelude::*;
# fn shop(ui: &mut Ui, row: ponko::ui::UiId) {
ui.label(row, "Out of stock").italic();
ui.label(row, "Restocks [i]tomorrow[/i] at [b]noon[/b]").rich();
# }
```

For a plain label with an italic font file, set that font on the label
(`.font(italic_font)`) instead. To supply symbols that the engine's fonts lack
for a plain or rich label, register a fallback chain with
`ctx.gfx.set_font_fallbacks(label_font, &[symbol_font])`. An ordinary label
uses `Font::DEFAULT` unless you selected another font.

Tags nest and close with `[/name]`. Anything in brackets that isn't markup
(`[A]`, a color it can't read) is shown as it is, and an image that has no
texture yet shows its `alt` text until `set_inline_image` names one.

"Press E to open" is one tag:

```rust
# use ponko::prelude::*;
# fn hints(ctx: &mut Ctx, root: ponko::ui::UiId, door: Entity) {
ctx.ui.label(root, "Press [action=jump] to jump, hold [action=dash] to dash").rich();
// A sign above a door.
let sign = ctx.ui.label(ctx.ui.world_layer(), "[action=use] Open").rich();
sign.pin_to(door, vec3(0.0, 2.4, 0.0));
# }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_action_hints}}
```

The picture is the key of the player's keyboard or the button of their
controller, and it changes in the frame in which they take the other device or
bind another key. A stick is one picture, W, A, S and D are four. An action that
has no button on this device shows those of another one, and its name if it has
none or the player uses a touch screen. On a screen that belongs to one player
(`set_screen_player`) they are that player's. It works in [string
tables](localization.md) and in the `text` of a [menu's file](ui-files.md) with
`"rich": true`, and an action that doesn't exist is told in the log, with the
one that was probably meant. A screen reader says "Space" or "A". Text drawn as
[`d3::Text`](3d-effects.md#text-in-the-world-sdf) has no markup; pin a label as above, or use a panel.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::ui::{UiEvent, UiLayout};
fn dialogue(ctx: &mut Ctx) {
    let pad_a = ctx.gfx.load_texture("ui/pad_a.png");
    ctx.ui.set_inline_image("pad_a", pad_a);
    let root = ctx.ui.root().layout(UiLayout::fill().padding(16.0)).id();
    ctx.ui
        .label(root, "[color=#ffcc00]Mira:[/color] Press [img=pad_a alt=A] to talk. [link=help]Help[/link]")
        .rich()
        .wrap()
        .layout(UiLayout::auto().width(320.0));
    ctx.ui.push_modeless(root);
}

fn links(ctx: &mut Ctx) {
    while let Some(event) = ctx.ui.next_event() {
        if let UiEvent::LinkClicked(id, index) = event {
            println!("open {:?}", ctx.ui.link(id, index)); // "help"
        }
    }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:rich_text}}
```

</div>
</div>

A click (press and release) on a link sends `UiEvent::LinkClicked(node,
index)`, links counted from 0 in the order they appear, and `ui.link(node,
index)` gives the target. A link inside a button takes the click; the rest of
the button clicks it as before. Links answer the pointer only: put actions a
gamepad or keyboard player needs on buttons.

`ui.accessible_name(id)` (what a screen reader reads) is the text without its
markup, each image as its `alt` text; `ui.text(id)` is still the markup.
Text inputs stay plain.

Rich text works with [localized text](localization.md): the string table
entry holds the markup (`"talk": "[color=#ffcc00]{name}:[/color] Press
[img=pad_a] to talk."`), and each language can place the spans where its
grammar puts them. Text arguments are escaped before they are put in, so a
player called `[b]Ann` is shown as typed. With the `text-shaping` feature
each run is shaped, a right-to-left paragraph starts at the right, and the
runs of a line are put in visual order by their bidirectional levels, so an
Arabic line whose first word is the colored name shows it at the right. A
word split across two spans (half of it colored) is shaped as two pieces,
so letters that join across the split don't.

In C the calls are `ponko_ctx_ui_set_rich`, `ponko_ctx_ui_set_italic`,
`ponko_ctx_ui_set_inline_image`, `ponko_ctx_ui_set_inline_font` and
`ponko_ctx_ui_link`, and the event is `PONKO_UI_EVENT_LINK_CLICKED` with the
link's number in `index`.

## Scale and headless tests

Layout and pointer coordinates use logical window units. DPI already belongs
to the window/text renderer; `set_scale(1.25)` adds a user preference on top,
scaling geometry, text and hit testing together; the
[immediate widgets](camera-ui.md#one-look-for-both-styles) are drawn at that
scale too. Percentage dimensions resolve
against the available logical viewport, so roots can adapt to resolution.

`Ui::frame(viewport, &UiInput)` runs without a GPU and allows deterministic tests
of layout, events and editing. `Ui::layout` resolves geometry without processing
input. Standalone `Ui` measurements use the built-in font; context-owned UI also
measures loaded custom fonts. The engine keeps existing sprite batching and adds
per-batch scissor rectangles; world sprites and immediate UI remain unclipped.

### When layout runs

The engine asks for a layout before the frame's systems and again before
drawing, but the tree is laid out only when something changed since the last
layout: the window size, the scale or the fonts, or a node's layout, text,
font or size, or a node added, removed, shown or hidden. A frame where nothing
changed costs no layout, so a HUD system may write its labels every frame:
`set_text` with the text a label already shows changes nothing, and neither
does `set_layout` with the layout a node already has. When one label's text
changes, only that label is measured again, and only the nodes it moves are
laid out. Scrolling and animations of drawn properties (opacity, scale,
offset, color) move what was laid out without a layout; width and height
tweens lay out each frame they play.

`Ui::layout_passes` counts the layouts (`ponko_ctx_ui_layout_passes` in C,
`layout_passes()` in C++), so a test can check that a screen which should be
still is not laid out every frame:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::ui::{Ui, UiInput, UiLayout};
let mut ui = Ui::default();
let hud = ui.root().layout(UiLayout::fill().padding(16.0)).id();
let coins = ui.label(hud, "Coins: 0").id();
ui.show_hud(hud);
ui.frame(vec2(800.0, 600.0), &UiInput::default());
let laid_out = ui.layout_passes();
for _ in 0..60 {
    ui.set_text(coins, "Coins: 0"); // what the label already shows
    ui.frame(vec2(800.0, 600.0), &UiInput::default());
}
assert_eq!(ui.layout_passes(), laid_out);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_layout_passes}}
```

</div>
</div>

Drawing skips the same way. Each node keeps the sprites it drew (its fill,
border, image, widget parts and glyphs) until something it is drawn from
changes: its rectangle, clip, paint, text, value, scroll, caret or
selection, its state's fill, or an animation of it; or, for every node, the
window size, the scales, the theme or the fonts. A still frame repeats every
node's sprites without laying out a single glyph; when a label's text
changes, that label alone is drawn again, along with the nodes its new size
moves. A spinner is drawn each frame, since its dots go round with the
clock. What is drawn is the same either way.

A change redraws only its own part of the tree. A node added, removed,
shown or hidden is drawn alone, with the nodes its size moves: the nodes
after it in drawing order (a menu over the HUD that just gained a slot)
keep their sprites and only move in depth. A node that moves redraws itself and what is inside it, nothing
else.

Text keeps its glyphs separately from the rest of its node. While a node's
text, font, size, wrapping, alignment and width stay the same, drawing it
again places the glyphs it laid out before where the node is now, in its
color now. Only that placing is redone: each line's origin snaps to the
physical pixel grid again, so the text looks the same wherever it lands. A
node that moves (a scroll area or list scrolled by a fraction of a pixel, a
row whose sibling resized), and a node whose opacity, scale, offset,
background or text color animates, or whose fill fades on hover, is drawn
each frame without its text being shaped, measured or wrapped again. A
virtual list scrolled past a row lays out only the item that came into
view. The tooltip and an item dragged with the pointer lay their text out
once, not on each frame they follow the pointer. Only a focused text field
measures its caret and selection each time it is drawn.

Text that doesn't wrap, plain or rich, is aligned in its box's width as it
is placed, so its width is not part of what its glyphs are kept for: a
label pushed sideways, whose width changes in its last bits as it moves,
or a centred label in a box that grows, keeps them. Wrapped text is aligned
the same way, and only where its lines break depends on its width. Each
decision of where a line ends compares something measured with the width,
so laying it out also finds the range of widths that would take every
decision the same way: it keeps its glyphs while its width stays in that
range. A wrapped label that moves sideways, or whose box grows or shrinks
a little without moving a word to another line, isn't laid out again. A
label whose width goes back and forth between widths that do break its
lines elsewhere keeps the layouts of its last three widths, so it isn't
laid out again for a width it had lately. The layout measures sizes the
same way: it keeps a wrapped label's height for the last four ranges of
widths it was offered, so a label in a row whose sibling resizes back and
forth is measured once for each.

And while nothing happens at all, no node is looked at. The UI counts what
is changed in it. When nothing was since the last frame, nothing is animated
and the player does nothing, its frame ends at once, no layout is asked for,
and the sprites of the whole tree are copied into the frame as they were. The
pointer may rest on a button. Writing what is already there, as a system does
that sets its HUD's text or a bar's value in every frame, is no change either.
A spinner on screen has its nodes drawn in every frame, and a toast or an
animation that plays keeps the frames of the UI going until it ends.

A screen that isn't shown costs nothing, however many nodes it has, whether
the rest of the UI is still or not. Build a game's menus when it starts and
push them when they are needed. The `ui/nodes-...` benchmarks of
`ponko_bench` time rows of a panel with four short labels at 1920 × 1080 (the
UI's frame, its draw list, ordering and batching; an Apple M4 Max; milliseconds):

| Nodes | Nothing changes | One label changes | Hidden |
|---|---|---|---|
| 1,000 | 0.001 | 0.09 | 0.002 |
| 10,000 | 0.002 | 1.9 | 0.002 |

The `ui/draw-...` benchmarks of `ponko_bench` time the UI's frame and draw
list for the same HUD and settings screen, with every glyph pushed as with
a GPU. A frame of the settings screen fading went from about 0.20 ms to
0.030 ms with this, one where 40 labels pulse in color from 0.047 ms to
0.027 ms, and one where a HUD slot is added or removed from 0.21 ms to
0.027 ms; a still frame costs about 0.001 ms. A frame with the settings
screen's list scrolling a fraction of a pixel went from about 0.074 ms to
0.028 ms once moved text kept its glyphs. In `ui/draw-resize`, a panel in a
row of the settings screen switches between two widths each frame, moving a
rich label sideways and giving a wrapped paragraph each width in turn; a
frame went from about 0.105 ms to 0.068 ms with aligned rich lines and
wrapped sizes kept per width, and to about 0.028 ms once the paragraph kept
its glyphs for each width.

Those before-and-after figures were taken in turns on a busy machine. On
an idle Apple M4 Max (2026-11-22, revision `9235ea05`, load average 2.2,
`cargo run --release -p ponko_bench -- ui/draw`, medians of three runs
within 10% of each other) a frame cost 0.022 ms still (before still frames
were left out), 0.028 ms fading,
0.025 ms pulsing, 0.024 ms adding a slot, 0.026 ms scrolling, 0.021 ms
with a tooltip and 0.026 ms resizing.

### Dense screens

A management screen keeps many windows open over the world: tables of
thousands of rows, grids of hundreds of buttons, charts, logs. Only what
can show costs anything:

- A node scrolled out of its scroll area or window, or outside the game
  window, pushes no sprites; it keeps what it drew and lays its text out
  the first time it comes into view. A list and a table keep nodes only
  for the rows on screen.
- A label's clear background pushes no sprite.
- A node's text that fits inside it shares its scroll area's clip with
  the nodes around it, so they go to the GPU in one draw call where
  their textures allow.
- The UI pushes its sprites back to front, so the renderer draws them in
  the order they came without sorting them, and uploads only the sprites
  that changed since the last frame.

The `ui/dense-...` benchmarks of `ponko_bench` time such a screen at
1920 × 1080: eight windows holding a table of 10,000 rows the game fills
every frame, 500 buttons with an icon and a caption in a scrolling grid,
three charts, a log of 200 lines and text in five sizes. Each frame is
split into the UI's frame (input and layout), its draw list, the ordering
and batching, and the comparison the renderer makes to upload only what
changed. On an Apple M4 Max (2026-12-10, `cargo run --release -p
ponko_bench -- ui/dense`, medians of 300 frames, the median of three runs):

| | Before | After |
|---|---|---|
| A still frame | 0.96 ms | 0.25 ms |
| UI frame (input, layout) | 0.14 ms | 0.12 ms |
| Draw list | 0.63 ms | 0.12 ms |
| Ordering and batching | 0.16 ms | 0.002 ms |
| Upload comparison | 0.036 ms | 0.013 ms |
| Sprites | 15,223 | 5,814 |
| Draw calls | 2,873 | 234 |
| Allocations in a still frame | 0 | 0 |
| A frame where one label changes | 0.92 ms | 0.27 ms |

A still frame allocates nothing and uploads nothing.
Since a UI in which nothing changed is left out as a whole, one costs 0.027 ms
(0.37 ms without that, on the same busy machine).
A frame where one label changes lays out that label and the containers
around it, draws that label alone again and uploads about 40 bytes; Taffy's
layout allocates a few scratch vectors for each container it lays out
(12 allocations in this screen). `src/ui/dense_alloc_tests.rs` holds a
still frame of a screen like it to no allocation. A button whose background
is clear pushes no sprite until it is hovered, so the sprites after it move
along by one when the pointer enters or leaves it: on this screen about
20 KB of the list is uploaded again in such a frame (the comparison costs
the same).

The `frame2d/...` benchmarks of `ponko_bench` time a whole 2D frame without a
window (2,000 sprites under a HUD and a settings screen of about 150 nodes):
the UI's input, layout and draw list, the game's systems and the sprite
batching. With layout skipped, a frame where the UI is still went from about
1.07 ms to 0.11 ms of CPU, and one where the score's text changes every frame
from about 1.08 ms to 0.11 ms. Keeping each node's drawing took both to about
0.035 ms (the same frame without a UI takes about 0.017 ms).

## Accessibility semantics

`ui.accessibility_tree()` returns a deterministic snapshot of what assistive
technology reads: each shown node's role (group, dialog, label, button,
image, scroll view, text input, checkbox, slider), name, description, value
(text, checked state or 0..1 range), bounds and states (focusable, focused,
disabled, inert, modal), plus the focused node. Names come from the node's
text; give sliders, text inputs, images and icon-only buttons one with
`.accessible_name("Volume")` or `ui.set_accessible_name(id, "Volume")`. Text
inputs expose their text as the value, never as the name, and their caret and
selection as byte offsets. Names never change layout, focus or events.

New widgets bring new roles, and assistive technology can ask for more than
today's requests, so `UiRole`, `UiAccessValue` and `UiAccessAction` are
`#[non_exhaustive]`: a `match` on one needs a `_` arm (`role.as_str()` names
any role). From C, a role or value that has no C constant yet reads as
`PONKO_UI_ROLE_GROUP` or `PONKO_UI_ACCESS_VALUE_NONE`; the text from
`ponko_ctx_ui_access_text` names the real role.

Two more things a screen reader uses:

- A **description** (`.accessible_description("Starts a new run")`) is read
  after the name: what a control does, or a hint.
- A **live region** (`.live_region(UiLive::Polite)`) is announced when it
  changes while focus is elsewhere: a status line, a score, an error.
  `Assertive` interrupts what is being read; keep it for what can't wait.

Nodes with `display: none` are left out with their subtrees. A modal screen
hides every screen below it; lower screens under a non-modal one stay readable
but inert. The snapshot prints one indented line per node, which suits golden
tests:

```rust
let mut ui = ponko::ui::Ui::default();
let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
ui.button(root, "Play");
ui.slider(root).layout(ponko::ui::UiLayout::row(20.0)).value(0.25).accessible_name("Volume");
ui.push_modeless(root);
ui.layout(vec2(800.0, 600.0));
assert_eq!(
    ui.accessibility_tree().to_string(),
    "group\n  button \"Play\" focusable\n  slider \"Volume\" value=0.25 focusable\n"
);
```

### Requests and changes

Assistive technology also operates the UI. `ui.push_access_action(..)` queues
a request (`Focus`, `Activate`, `Increment`, `Decrement`, `SetValue`,
`SetText`); the next `Ui::frame` applies it by doing what the matching key
does, so the game gets the same `Clicked`, `Changed` and `FocusChanged` events
and needs no second code path. A request for a node that can't take focus
right now (disabled, hidden, removed, under a modal screen) is dropped.
`Increment` and `Decrement` move a slider by 0.05, as the arrow keys do.

`UiAccessTracker::update(&ui)` reports what changed since the last call (the
changed and removed nodes, and whether the screens or the focus changed), so
a backend resends only those. While nothing changed it allocates nothing.

<div class="lang-pair">
<div>

```rust
# use ponko::ui::{Ui, UiAccessAction, UiAccessTracker, UiLayout, UiLive};
# let mut ui = Ui::default();
# let root = ui.root().layout(UiLayout::fill()).id();
# let buy = ui.button(root, "Buy").layout(UiLayout::fixed(220.0, 40.0)).id();
// A slider has no text of its own to be named by.
let volume = ui
    .slider(root)
    .layout(UiLayout::fixed(240.0, 24.0))
    .value(0.5)
    .accessible_name("Volume")
    .id();
ui.set_accessible_description(buy, "Buys the highlighted item");
// A change to a live region is announced while focus is elsewhere.
ui.label(root, "Ready")
    .layout(UiLayout::fixed(400.0, 24.0))
    .live_region(UiLive::Polite);
// A request from assistive technology; the next frame applies it.
ui.push_access_action(UiAccessAction::Increment(volume));
// What changed since the last look, for a backend of your own.
let mut tracker = UiAccessTracker::new();
if let Some(changes) = tracker.update(&ui) {
    for id in &changes.changed {
        let _name = tracker.tree().get(*id).map(|node| node.name.as_str());
    }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ui_access}}
```

</div>
</div>

In C the same calls are `ponko_ctx_ui_set_accessible_name`,
`ponko_ctx_ui_set_accessible_description`, `ponko_ctx_ui_set_live_region`,
`ponko_ctx_ui_access_action`, `ponko_ctx_ui_access_text` (the snapshot as
text) and the `ponko_ui_access_*` functions for the tracker.

### The screen reader adapter

With the cargo feature `accessibility` (off by default) the engine gives
`ctx.ui` to the operating system's accessibility API and brings the screen
reader's requests back as the requests above. Nothing is called from game
code:

```toml
ponko = { version = "0.2", features = ["accessibility"] }
```

Until assistive technology asks for the window's content the adapter does
nothing: no snapshot is taken and nothing is allocated. After that it sends
the whole tree once and then only the nodes that changed. A host that owns
its own window instead of the engine's makes a `UiAccessAdapter` itself
(`UiAccessAdapter::for_ns_view` on macOS, `for_hwnd` on Windows,
`for_atspi` on Linux) and calls `update` once a frame after `Ui::frame`.

What is supported:

| System | Adapter |
|---|---|
| macOS | Yes: `NSAccessibility` on the window's view, through AccessKit (VoiceOver and other `NSAccessibility` clients). |
| Windows | Yes: UI Automation on the window, through AccessKit (Narrator, NVDA, JAWS and other UI Automation clients). |
| Linux | Yes: AT-SPI over D-Bus, through AccessKit (Orca and other AT-SPI clients), on X11 and Wayland. The BSDs use the same adapter. |
| Web | None: the canvas has no accessible content, and AccessKit has no adapter for one. The feature builds and does nothing. |

All three desktop adapters get the same tree, focus and requests: roles,
names, descriptions, values, checked and disabled states, modal dialogs and
live regions; press, focus, set value, increment and decrement.
`UiAccessAdapter::SUPPORTED` says at compile time whether the build has an
adapter. The limits:

- The window is named after the game's title, once: the engine has no call
  that renames its window while the game runs.
- On macOS and Windows a screen reader's questions arrive through the event
  loop. While one is reading the window, the engine leaves the event loop
  idle for 4 ms between two vsync-paced frames, so that it can answer: a
  frame that waits for the display would answer one question per frame
  (measured on macOS: a read of the whole window took 1.7 to 1.9 s, and
  VoiceOver called the game "not responding"; with the pause, 15 ms). A
  game whose frame needs more than the rest of the refresh interval loses
  a refresh while it is being read. The pause stays on once a screen reader
  has asked. On Linux AT-SPI is answered on AccessKit's own thread from its
  copy of the tree, so there is no pause.
- On Linux the adapter starts only while the desktop's accessibility is on
  (a screen reader such as Orca turns it on). If the screen reader quits
  and starts again, the whole tree is sent again. Under Wayland a program
  can't know where its window is, so the positions a screen reader gets are
  relative to the window, not the screen.
- Only `ctx.ui` is exposed. UI on surfaces in the world (`d3::UiPanel`), the
  immediate-mode calls (`draw_text`, `ui_label`) and the inspector are not.
- A text input's text is read and can be replaced, but its caret and
  selection are not sent to the system yet (they are in the snapshot), so a
  screen reader does not follow the caret character by character.
- A scroll view is exposed as a scroll area and its content is read, but a
  screen reader's own scroll requests are not handled.
- C and C++ games get the adapter the same way (it belongs to the engine's
  window) when `ponko_ffi` is built with its `accessibility` feature; there
  is no C call to make an adapter for a window of your own.

`examples/ui_menu.rs` is the sample menu for trying it: a title, a status
line that is a live region, a described Play button, a named slider and text
input, a toggle, and a Quit button that opens a modal dialog.

How it is checked:

- **The adapter's logic** (every run, every system): the tree, the changes
  and the requests as AccessKit data (`ui::access_kit` unit tests), and the
  adapter against a stand-in platform that keeps AccessKit's rules (nothing
  until a screen reader asks, the whole tree first and after a restart,
  requests from other threads), in `ui::access_native`.
- **macOS without a window** (`tests/ui_access_macos.rs`, every run, and
  the list of checks' macOS leg): the adapter is attached to a view that has no window and
  asked what VoiceOver asks (children, role, title, value, help, enabled,
  focused, modal; press, increment, decrement, set value, set focus),
  through this menu from Play to the Quit dialog.
- **Windows through UI Automation** (`tests/ui_access_platforms.rs`, every
  run on Windows, and the list of checks' Windows leg): the menu runs with the adapter on a
  window that is never shown, and a UI Automation client in the same
  process reads names, control types, descriptions, values and toggle
  states, then invokes Play, sets the slider and the name, moves focus,
  toggles Music and opens and closes the Quit dialog, checking each result
  through UI Automation.
- **Linux through AT-SPI** (the same file, with `PONKO_ACCESS_ATSPI=1`
  under `dbus-run-session` with `at-spi2-core` installed; the list of
  checks' Linux leg runs it): the adapter registers with a private accessibility bus, and a
  client finds the window through the AT-SPI registry as Orca does, reads
  roles, names, descriptions, values and states, operates the menu through
  the Action, Value and Component interfaces, and turns accessibility off
  and on again to check that the tree comes back whole.
- **In the engine's own window, offscreen** (by hand, on macOS and
  Windows: `cargo test --features accessibility --test ui_access_window --
  --ignored`): `Game::run` attaches the adapter to its window, which opens
  far off the screen, and the system's accessibility API (`NSAccessibility`
  on macOS, a UI Automation client on Windows) finds Play through that
  window and presses it; the check passes when the game's status line
  changes.
- **In the engine's own window on macOS** (by hand, `PONKO_ACCESS_WINDOW=1
  cargo test --features accessibility --test ui_access_macos
  engine_window`): the game runs with `Game::run`, which attaches the
  adapter to the window's content view; a system of the game asks that view
  the same questions and operates the menu through it. It opens a window
  for about a second, so the list of checks doesn't run it.
- **From another process and with VoiceOver** (by hand, on a machine where
  the terminal has the Accessibility permission and VoiceOver may be
  scripted): the menu was read and operated through the system accessibility
  API from outside the game, and VoiceOver was run over it with its speech
  recorded.

What the automatic checks can't show is what a screen reader makes of the
tree: what NVDA, Narrator or Orca say, how their cursors move, whether they
announce the live region, and whether the engine's own window (made by
winit) is found and focused as expected. Those need the program with a
screen reader on each system, by hand; until such records exist for Windows
and Linux, the claim there is "the system's accessibility API reads and
operates the menu", not "tested with NVDA and Orca".

What each of these read and heard is in
[Screen reader records](ui-accessibility.md).

## Names and bars over things

`pin_to` keeps a node of the UI over an entity: a name, a health bar, a price,
the marker of a goal. Give it `ui.world_layer()` as its parent, which lies under
the HUD and takes no clicks.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, player: Entity) {
let ui = &mut ctx.ui;
ui.label(ui.world_layer(), "Mia").pin_to(player, vec3(0.0, 2.1, 0.0));
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:pin_to}}
```

</div>
</div>

The offset is in the world's units from the entity's position: up is +y in 3D
and -y in 2D, where a `Vec2` does. The tag is placed after the cameras have
moved, so it doesn't trail behind. It isn't shown while the entity is off the
screen, hidden or, in 3D, more than 40 units away, and it is removed with the
entity.

One bar for each enemy, in setup:

```rust
# use ponko::prelude::*;
# use ponko::ui::UiLayout;
# #[derive(Component)] struct Health(f32);
# fn setup(ctx: &mut Ctx) {
ctx.ui
    .pin_each::<Health>(|ui, enemy, health| {
        let bar = ui.progress_bar(ui.world_layer()).value(health.0);
        bar.layout(UiLayout::fixed(48.0, 6.0)).pin_to(enemy, vec2(0.0, -24.0))
    })
    .on_change(|ui, bar, health| ui.set_value(bar, health.0));
# }
```

Every entity that gets a `Health` gets a bar, and the bar goes with the entity
or its `Health`.

Say more after `pin_to`:

| Want to | Call |
|---|---|
| lead to a goal off the screen | `.at_edges(24.0)`: it stays on the screen, 24 inside its edge |
| point at it from there | `ui.set_pin_arrow(tag, arrow)`: `arrow`, drawn pointing right, turns to it and shows only at the edge |
| hide it behind walls (3D physics) | `.behind_walls(BehindWalls::Hide)`, or `Fade` |
| change how far away it shows (3D): 40 units unless said, too near for a camera high above a map | `.max_distance(2000.0)` |
| make it smaller far away (3D) | `.scale_with_distance()` |
| keep names from covering each other | `.keep_apart()` |
| show a damage number | `.for_seconds(0.8)`: it fades and goes, also when the enemy is gone first |
| leave an empty bar for a moment | `.keep(0.5)`: so many seconds after the entity |
| center it on the spot | `.pin_anchor(vec2(0.5, 0.5))` |
| show it in the second player's view | `.in_view(1)` |

A tag is in one view: on a split screen, pin one for each view that should show
it. `ui.set_world_pin(tag, pin)` sets all of this at once, on any node; one with
another parent leaves that parent's layout.
Screen readers are told about a tag only when it has an `accessible_name`.

In C++ it is `ui.pin_to(tag, pin)` with a `ui::world_pin`, whose fields are these
options. `pin_each` is Rust's for now: in C++ pin a bar where you spawn the
enemy, and set its value where the health changes.

## UI on surfaces in the world

A computer screen, a shop terminal or a sign with buttons is a `d3::UiPanel`: a
component with its own `Ui` that the engine draws every frame into a render
target, which a glowing, alpha-blended quad shows. Build `panel.ui` just like the
screen's tree; its widgets are laid out in the target's pixels, so a 600 x 400
panel has a 600 x 400 viewport. `ctx.gfx.create_ui_panel(width, height, size)` makes
the render target, the material and the quad (`size` is in meters, in the
entity's XY plane, facing +Z) and returns the panel and the `Model` to spawn
with it, next to a `d3::Transform`. The quad is an ordinary model: move and
rotate the entity as usual.

In C++ the entity comes first: `ctx.gfx.create_ui_panel(entity, width, height, size)`
gives it the panel and the model, and `ctx.panel_ui(entity)` is the panel's
`ui::tree`, with every call of the screen's tree.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_panel.rs:panel_create}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:panel_create}}
```

</div>
</div>

The mouse uses the nearest panel the camera ray through it hits, at the pixel
it hits, unless the screen's own UI wants the pointer. Clicking a panel also
gives it the keyboard (typing, Tab, Enter) until another is clicked; the others
only see the pointer. `panel.pointer()` is where the aim is on it this frame, in
its pixels (`None` when it is off the panel), and `panel.interactive = false`
turns its input off.

A panel answers only to a player who could use it: from the side it is drawn
on, within `panel.reach`, and with 3D physics only while nothing solid is in
between (sensors, the player's own body and the case the panel is built into
don't count). A press that reaches no panel is the game's, so
`ctx.ui.wants_pointer()` is false and the shot is fired. The reach is 4 m,
counted from the entity with `CameraTarget`, or from the camera when there is
none. Set it higher for a big sign, for a camera high above the level or for a
laser pointer in VR; `f32::INFINITY` is any distance. In C++:
`ctx.set_ui_panel_reach(entity, meters)`.

Events, focus and the screen stack belong to each panel's
own `Ui`: read them from it. Like the screen's UI it stays as it is when the
game [goes back in time](rewind.md), typed text, scrolling and focus included;
the entity it sits on goes back, and a panel that was despawned since comes
back with its widgets. Set what it shows of the game every frame.

When the cursor is locked (a first-person game) or the aim isn't the mouse (a
controller in VR), give panels a ray yourself with `ctx.ui.set_pointer_ray`,
for example from the camera along its forward direction. `None` goes back to the
mouse.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui_panel.rs:panel_events}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:panel_events}}
```

</div>
</div>

Panels are drawn in a pass of their own before the 3D frame that shows them, so
the quad is never a frame behind its contents. Headless runs build and lay out
panels (and `Ui::frame` drives them by hand, like the screen's tree) but draw
nothing and give them no mouse.

## From C

The C API mirrors the Rust one function by function. Nodes are `uint64_t` ids
(`PONKO_UI_NONE` for "no node"); a removed node's id fails with
`PONKO_NOT_FOUND` instead of panicking, and a call that fails changes nothing.

```c
{{#include ../../examples/cpp/guide.c:ui_c}}
```

Retained tree operations take a `target` after the context: `PONKO_UI_SCREEN`
for the screen's own UI, or the entity of a world-space panel to build and read
that panel's UI with the same calls. Node ids are local to the UI that made them;
the same numeric id can exist in several trees. `ponko_ctx_ui_insert_text` and
`ponko_ctx_ui_wants_keyboard` operate on context-wide input and have no target.
Panels are made with `ponko_ctx_create_ui_panel(ctx, entity, width, height, size, &texture)`,
which gives the entity (it needs a `PonkoTransform3D`) the panel and its model;
`ponko_ctx_ui_panel_pointer`, `ponko_ctx_set_ui_panel_interactive`,
`ponko_ctx_remove_ui_panel`, `ponko_ctx_set_ui_pointer_ray` and
`ponko_ctx_clear_ui_pointer_ray` do the rest.

```c
{{#include ../../examples/cpp/guide.c:ui_panel_c}}
```

`PonkoUiLayout` is the Taffy `Style` flattened: display, position, flex
direction, wrap, grow, shrink and basis, the alignment properties, width, height,
min/max sizes, margin, padding, inset, gap, aspect ratio, grid tracks (arrays with
a count, read only during the call) and grid item placement. Lengths are a kind
(automatic, points or a fraction of the parent) and a value. Enum-valued fields
are `uint32_t` holding the constants of the matching `PonkoUi*` enum, and an
unknown value is an error. `PonkoUiPaint` is `UiPaint`; fonts come from
`ponko_ctx_load_font`. Text is read back into a buffer you size with
`ponko_ctx_ui_text` (call once with capacity 0 for the length).

IME composition has the same calls in C: `ponko_ctx_ui_set_ime_allowed`,
`ponko_ctx_ui_ime_allowed`, `ponko_ctx_ui_wants_ime`, `ponko_ctx_ui_preedit`,
`ponko_ctx_ui_ime_area` and `ponko_ctx_ui_composition_interrupted` on a tree;
`ponko_ctx_set_ime_allowed`, `ponko_ctx_set_ime_cursor_area`,
`ponko_ctx_preedit`, `ponko_ctx_preedit_cursor`, `ponko_ctx_composing`,
`ponko_ctx_typed_text`, `ponko_ctx_cancel_composition` and
`ponko_ctx_feed_ime` (a `PonkoImeEvent`) on the context;
`ponko_ctx_ui_frame_ime` runs a frame with a `PonkoUiComposition`, and
`ponko_input_scenario_ime` adds a scenario step.

`ponko_ctx_ui_frame_ex` runs a frame by hand with a `PonkoUiInputEx`, like
`Ui::frame`, which is how the C and C++ tests click buttons without a window.

This chapter's Rust and C++ examples build the same shop: the C++ one is
`examples/cpp/guide.cpp`, compiled and run headless by the native check.
