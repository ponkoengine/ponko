### Added
- The web page shows how much of the game has arrived: its `.wasm`, then its
  asset pack. A page of your own gets the pack's progress from the new
  `onPonkoProgress(callback)` export of `game.js`.
- `web-page = "web/index.html"` in `[package.metadata.ponko]` packages your own
  web page in place of the engine's.

### Changed
- The title of a web build's page is the game's name alone, without "· Ponko".

### Fixed
- On phones the game fills the part of the web page that is visible: its bottom
  edge was under the browser's bars. The page reaches under notches, and
  `ctx.window.safe_area()` says what they cover.
