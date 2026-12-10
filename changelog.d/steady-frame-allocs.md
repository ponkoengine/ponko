<!-- area: UI, text and input -->
### Fixed
- 3D UI panels (`d3::UiPanel`) no longer build a new `Ui` per panel twice a
  frame (for its input and for its drawing): seven allocations per panel per
  frame, 28 a frame for four panels, now none.
- `Strings::format_into` no longer allocates for the numbers and plurals it
  fills: numbers are localized as they are formatted, and the plural rules
  read the language code without a lowercased copy. A HUD line formatted
  into a kept string every frame now allocates nothing.
- `Storage::exists` no longer allocates: the file name check compares
  Windows' device names ignoring case without an uppercased copy, and the
  path is built in a buffer the storage keeps. Asking every frame whether a
  save is there (for a "Continue" button) was four allocations a frame.
- The renderer keeps the list of the 3D passes' command buffers between
  frames instead of making a new one every drawn 3D frame.

### Added
- `tests/frame_allocs_3d.rs` holds the steady-state allocations of 3D scenes
  (UI on 3D panels, instance batches, terrain with a lake, the water kit's
  floating bodies) to bounds, and `tests/steady_alloc_paths.rs` holds
  `Strings::format_into` and `Storage::exists` to none. The walk-throughs'
  and the drawn 3D frame's bounds are tighter: Coin Dash 13.0 to 8.0
  allocations a frame, Shard Grove 64.7 to 54.7.
