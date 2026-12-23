# Migrating from 0.2 to 0.3

<!-- Maturity: not a feature. A migration guide for one release. -->

Ponko 0.3 settles the calls every game makes, so that what you learn in one service holds in the next. This page starts with a table of the old and new names to search for; below it, each breaking change has an entry that says what changed, what to write instead, and shows the code before and after. The code after each change is compiled by the guide's checks, so it builds as shown.

The entries come from the release's changelog entries, so the [CHANGELOG](../../CHANGELOG.md) lists the same changes in short form next to the rest of the release. [STABILITY.md](../../STABILITY.md) says what minor releases may break and how a replaced item is deprecated first where that is cheap.

## Old and new names

Search your game for the left column. Files players already have (saves, settings, recordings) keep loading.

### Starting a game

There is one builder, `Game`, and `setup` returns it, so systems, settings and setups come in any order.

| 0.2 | 0.3 |
|---|---|
| `Game::new(..).run(\|ctx\| { .. })` | `Game::new(..).setup(\|ctx\| { .. }).run()` |
| `Game::new(..).run(\|_\| {})` | `Game::new(..).run()` |
| `try_run(closure)` | `.setup(closure).try_run()` |
| `ConfiguredGame` | `Game` |
| `.configured()` | leave it out |
| `run_headless(ticks, closure)`, `try_run_headless(ticks, closure)` | `run_headless_with(ticks, closure)`, `try_run_headless_with(ticks, closure)` |
| `run_headless(ticks, \|_\| {})` | `run_headless(ticks)` |
| `profile_headless(warmup, ticks, closure)` | `profile_headless_with(warmup, ticks, closure)` |
| `run_headless_scenario(scenario, closure)` | `run_headless_scenario_with(scenario, closure)` |
| `run_server(config, closure)` | `.setup(closure).run_server(config)` |

Most of a game's tests move with one search and replace: `.run_headless(` followed by a closure becomes `.run_headless_with(`.

### Saving and loading

A call that reads or replaces the whole world is on `ctx`. `ctx.storage` keeps the slots and files (`world_slots`, `delete_world`, `read`, `write_json`), `ctx.assets` the asset files.

| 0.2 | 0.3 |
|---|---|
| `ctx.storage.save_world(&ctx.world, slot)` | `ctx.save_world(slot)` |
| `ctx.storage.save_world_in_background(&ctx.world, slot)` | `ctx.save_world_in_background(slot)` |
| `ctx.storage.save_world_by_region(&ctx.world, slot)` | `ctx.save_world_by_region(slot)` |
| `ctx.assets.save_scene(&ctx.world, path)` | `ctx.save_scene(path)` |
| `ctx.assets.save_prefab(&ctx.world, entity, path)` | `ctx.save_prefab(entity, path)` |
| `ctx.load_scene_lockstep(path)` | `ctx.load_scene(path)` |

### Loading

`load_<thing>` says what comes back, on every service.

| 0.2 | 0.3 |
|---|---|
| `ctx.audio.load(path)` | `ctx.audio.load_sound(path)` |
| `ctx.audio.try_load(path)` | `ctx.audio.try_load_sound(path)` |
| `ctx.gfx.try_load_environment(path)` | the same, or `ctx.gfx.load_environment(path)` where a missing file is a bug |

### Errors

Every call returns `ponko::Error`, so `?` works in `try_setup` for the engine's errors, `std::io::Error`, `serde_json::Error`, `String` and `&str`.

| 0.2 | 0.3 |
|---|---|
| `std::io::Result<Net>`, `std::io::Result<()>` from `Net`, `NetMessages`, `LobbyClient`, `SteamClient`, `SteamLobby` | `Result<Lockstep, Error>`, `Result<(), Error>` |
| `io::ErrorKind::InvalidInput` from a networking call | `ErrorKind::Invalid` |
| `io::ErrorKind::WouldBlock` (a full queue) | `ErrorKind::Limit` |
| `io::ErrorKind::NotConnected`, `AddrInUse` and the other connection errors | `ErrorKind::Network` |
| `fn read(&self, name: &str) -> std::io::Result<Vec<u8>>` of an `AssetSource` | `-> Result<Vec<u8>, Error>`; a missing file is `Error::new(ErrorKind::NotFound, ..)` |
| `Result<_, String>` in `JoinState::restore`, `SaveSection::restore` and the closures of `Migration` | `Result<_, Error>`; `Err(format!(..))` becomes `Err(format!(..).into())` |
| `NodeProperties::read(..).unwrap_err()`, `"..".parse::<GpuTier>().unwrap_err()` (a `String`) | an `Error`: its text is `.message()` |
| `PerfReport::save`, `Graphics::save_pipeline_cache` (`io::Result`) | `Result<_, Error>` |

### Shortcuts on `ctx`

| 0.2 (deprecated) | 0.3 |
|---|---|
| `ctx.dt()` | `ctx.time.dt()` |
| `ctx.key_down(k)`, `key_pressed(k)`, `key_released(k)`, `mouse_pos()` | the same on `ctx.input` |
| `ctx.draw(..)`, `draw_text(..)`, `load_texture(..)` | the same on `ctx.gfx` |
| `ctx.load_sound(path)`, `ctx.play_sound(sound)` | `ctx.audio.load_sound(path)`, `ctx.audio.play(sound)` |

<!-- changelog.py: entries start -->

<!-- changelog.py: entries end -->
