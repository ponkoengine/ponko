### Fixed
- macOS: a first window opened at a saved position (`WindowSettings::position`,
  as `WindowState::position` reports it) now comes back there; it opened a
  title bar's height higher, as macOS placed it by its content's corner.
