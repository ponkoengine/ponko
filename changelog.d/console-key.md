### Changed
- The developer console opens with F8 instead of Backquote, which opens the
  inspector. `Game::console_key` still picks another key.

### Fixed
- The console opens in a debug build with default features: its key went to
  the inspector. A game that gives both tools the same key gets a warning.
