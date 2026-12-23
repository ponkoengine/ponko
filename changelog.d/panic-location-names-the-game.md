### Changed
- The panicking loaders and constructors (`load_texture`, `load_font`,
  `Audio::load_sound`, `load_mesh`, `load_shader`, `create_material` and the other
  twins of a `try_*` call) and `Game::run`, `run_headless` and
  `profile_headless` are `#[track_caller]`: their panic names the line of
  the game that made the call (`panicked at src/main.rs:4:28`) instead of a
  file inside the engine, which read as a crash in the engine. The messages
  are unchanged.
