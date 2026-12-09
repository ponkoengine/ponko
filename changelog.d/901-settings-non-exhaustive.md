<!-- area: API and crate layout -->
### Breaking changes
- The settings and descriptor structs a game fills in are `#[non_exhaustive]`: `render::SceneSettings`, `water::WaterDesc`, `nav::NavBakeSettings`, `render::InstanceBatchOptions`, `input::GestureSettings`, `d3::AudioSettings`, `audio::SoundParams`, `d3::CollisionMeshOptions`, `net::InterestConfig`, `net::SnapshotConfig` and `ponko_lobby::load::LoadConfig`.
  STABILITY.md promises that structs which will grow are `#[non_exhaustive]`, and these grow with nearly every release; without the attribute, a new setting after 1.0 would be a break. Reading and assigning fields works as before. A struct literal, with or without `..Default::default()`, no longer compiles outside Ponko. Every one of them except `SceneSettings` and `WaterDesc` has a `with_<field>` builder for each field now; `WaterDesc` keeps its constructors (`lake`, `river`, `sea`) and `with_*` methods. C and C++ are unchanged: their descriptors are versioned.
  Instead: start from `default()` (or a `WaterDesc` constructor) and use the `with_*` builders, or assign the fields of a `let mut` value.
  Before:
  ```rust
  # use ponko::nav::NavBakeSettings;
  # let music: Sound = todo!();
  ctx.audio.play_ex(music, SoundParams { volume: 0.5, looping: true, ..Default::default() });
  let settings = NavBakeSettings { agent_radius: 0.4, carving: true, ..Default::default() };
  let lake = WaterDesc { underwater: false, ..WaterDesc::lake(Vec2::ZERO, vec2(30.0, 30.0), 2.5) };
  ```
  After:
  ```rust
  # use ponko::nav::NavBakeSettings;
  # use ponko::water::WaterDesc;
  # let music: Sound = todo!();
  ctx.audio.play_ex(music, SoundParams::default().with_volume(0.5).with_looping(true));
  let settings = NavBakeSettings::default().with_agent_radius(0.4).with_carving(true);
  let mut lake = WaterDesc::lake(Vec2::ZERO, vec2(30.0, 30.0), 2.5);
  lake.underwater = false;
  # let _ = (settings, lake);
  ```
