<!-- area: Audio -->
### Added
- `Graphics::load_environment` and `load_environment_cube`, the panicking
  twins of `try_load_environment` and `try_load_environment_cube`, for a sky
  the game can't run without.

### Breaking changes
- `Audio::load` and `Audio::try_load` are `Audio::load_sound` and `Audio::try_load_sound`.
  A loader's name says what comes back, as `ctx.gfx.load_texture` does. C and C++ already had these names.
  Instead: call `ctx.audio.load_sound(path)` or `ctx.audio.try_load_sound(path)`; `load_stream` and `load_mixer` keep their names.
  Before:
  ```rust
  let coin = ctx.audio.load("coin.ogg");
  let bonus = ctx.audio.try_load("bonus.ogg").ok();
  ```
  After:
  ```rust
  let coin = ctx.audio.load_sound("coin.ogg");
  let bonus = ctx.audio.try_load_sound("bonus.ogg").ok();
  # let _ = (coin, bonus);
  ```
