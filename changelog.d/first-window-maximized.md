### Added
- `Game::first_window`: the game decides the first window's settings once
  the displays are known, before the window is created (no default window
  shows first).
- `WindowSettings::maximized` (saved settings without it read as false) and
  `WindowState::position` / `WindowState::maximized`, so a game can follow
  and keep where the player put the window.
