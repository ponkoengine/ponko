### Added
- `ctx.audio.set_play_while_hidden(true)` (`plays_while_hidden()`; C
  `ponko_ctx_audio_set_play_while_hidden`, C++
  `ctx.set_audio_play_while_hidden`) keeps a browser game's sound playing
  while its page is hidden.

### Changed
- In a browser, hiding the page (another tab, a minimized window, a locked
  phone, a closed page) suspends the game as on a phone: systems read
  `WindowEvent::Suspended` in one last frame and can save, then the sound and
  the music pause with the simulation. Showing the page sends
  `WindowEvent::Resumed`, and all of it goes on from the same place. Before,
  the game was told nothing and its music played on.

### Fixed
- In a browser, sound the browser paused by itself (a phone call, a locked
  screen) starts again at the next click, tap or key press and when the page is
  shown. It stayed silent until the page was reloaded.
