### Added
- `Ui::wheel_consumed()`: this frame's scroll wheel went to the UI (it
  scrolled a list, table or scroll area, or the pointer is over UI). With
  `wants_pointer()` and `wants_keyboard()` it is the one way game code asks
  who has the input; the guide's "Who has the pointer, the keyboard and the
  wheel" covers all three. `camera_controls` zooms only when it is false.
- `ui/dense-...` benchmarks in `ponko_bench`: eight floating windows with a
  10,000-row table, 500 icon buttons, three charts, a log and text in five
  sizes, timed per phase with draw calls, changed bytes and allocations.

### Changed
- A press of the pointer belongs to where it went down until it is let go
  (the frame it is let go in included):
  `wants_pointer()` stays true through a drag that began on a window, a
  widget or an immediate widget wherever it goes, and stays false through a
  drag that began in the world while it crosses windows (a modal screen
  still takes it).
- `wants_pointer()` follows the first finger on a touch screen between
  systems (it followed the mouse position), and is false once that finger
  lifts, but in the frame it lifts.
- `wants_pointer()` is true over a world-space panel's widgets, and
  `wants_keyboard()` while a world-space panel's text field or the
  inspector has the keyboard.
- A dense UI draws for about a quarter of the CPU and a twelfth of the draw
  calls: nodes scrolled out of view push no sprites, clear backgrounds push
  none, text that fits its node batches with its neighbours, the UI's sprites
  need no sort, and clipped sprites look their state up in a map. A screen of
  eight windows went from 0.96 ms to 0.25 ms a frame and from 2,873 draw calls
  to 234.

### Fixed
- Text of a node entirely outside its scroll area could show a one-pixel
  sliver at the node's edge where its clip rounded out to a whole pixel.
