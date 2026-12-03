### Added
- `Game::first_window`: the game decides the first window's settings once
  the displays are known, before the window is created (no default window
  shows first).
- `WindowSettings::maximized` (saved settings without it read as false) and
  `WindowState::position` / `WindowState::maximized`, so a game can follow
  and keep where the player put the window.
- `Monitor::primary`: whether the OS names the display its primary one, so
  a game can move a window that no longer fits where it was onto it.

### Fixed
- A settings request in a fullscreen mode no longer applies the windowed
  size and position on top of it (a borderless window on Windows stayed at
  the windowed size in the display's corner).
- A window larger than the GPU's largest texture no longer fails the swap
  chain's validation: the surface stops at that size.
