<!-- area: Rendering -->
### Added
- Graphics settings a game's options screen needs, each applied while the
  game runs: `Graphics::set_anisotropic_filtering(level)` (1, 2, 4, 8 or
  16; 8 as before by default) rebinds every 3D material, terrain's
  included, to a new sampler; `Graphics::set_vsync(on)` and
  `Graphics::vsync()` switch vsync by configuring the window's surface
  again (`Game::vsync` still chooses how the window opens).
- `Post::msaa` takes 1 (multisampling off) and 8 as well as 2 and 4. A
  count the GPU can't take falls back to the most below it that it can (4
  always works). 2, 4 and 8 switch while the game runs; turning
  multisampling off or on applies only before the 3D frame is first made
  (set it in setup), since every pass reads the scene's depth differently
  without it.
- `Post::motion_blur`: camera motion blur from the depth buffer and the
  last frame's camera, 0 to 1 (off by default), held to
  `Post::MAX_MOTION_BLUR` of the screen's height and skipped at a reported
  cut. One full-screen pass while it is on.
- `Post::film_grain` and `Post::film_grain_response`: animated film grain
  after tone mapping, lighter on bright parts by the response (off by
  default; no pass of its own).
- `Sky::fog_sun_tint` and `Sky::fog_away_tint`: tint the height fog (the
  ground mist) toward the sun and away from it, blended linearly by the
  cosine of the angle to the sun; the distance fog keeps its plain color.
  White (the default) changes nothing.
- `WindowSettings::borderless_window(monitor, size)`: a borderless window
  of a chosen resolution centered on a monitor, without changing the
  display's mode. Refused on the web, as other desktop-only settings are;
  on Wayland it opens where the compositor puts it.
- Rust only for now: the C and C++ bindings don't have these yet.
