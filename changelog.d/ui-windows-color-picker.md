### Added
- Floating windows in the retained UI: `Ui::desk()` and
  `Ui::window(desk, title, UiWindowOptions)`. A window is dragged by its
  title bar, resized from its edges and lower corner within a minimum and
  maximum size, collapsed and closed (`UiEvent::Closed`); a press brings
  it to the front with a stable order. Windows stay on screen when the
  game window or the UI scale changes, and snap to the screen's edges and
  to each other. `UiWindowLayout` (serde) saves and restores a window's
  place, size, open and collapsed state and order. F6 / Shift+F6 or the
  shoulder buttons move between windows (`Ui::focus_next_window`,
  `focus_previous_window`); confirm on a title bar picks a window up for
  the arrows to move or resize; cancel closes it. A desk lets the pointer
  and the keys through to the game wherever no window is
  (`wants_pointer` is false there, and `wants_keyboard` while no window
  has the focus).
- A colour picker: `Ui::color_picker` (inline) and `Ui::color_button` (a
  swatch that opens a compact pop-up). A saturation-value square with a
  hue strip, optional opacity, hex, RGB and HSV fields, a palette and
  shared recent colours, usable with the keyboard and a gamepad.
  `UiEvent::ColorChanged` while dragging, `UiEvent::ColorCommitted` on
  release. New roles `UiRole::Window` and `UiRole::ColorWell`.
- `Color::hsv(h, s, v)` and `Color::to_hsv()`, on the colour's sRGB
  values.
- `examples/ui_windows.rs` and the "Floating windows" and "Colour picker"
  sections of the widget gallery chapter.
