### Changed
- `ctx.quit()` in a browser stops the sound, and the page says that the game
  ended and starts it again on a click or key. Before, the last picture stood
  still while the music played on. A page of your own subscribes with the new
  `onPonkoQuit(callback)` export of `game.js`.
- The 2D and 3D templates of `ponko new` don't quit on Escape in a web build:
  there it is the key that leaves fullscreen.

### Fixed
- A browser game that stopped because of a panic or a lost graphics device is
  silent; its music could play on under the message.
