# plugin-crate

A plugin for the [Ponko](https://ponko.dev/) game engine.

```rust,ignore
use ponko::prelude::*;

Game::new("My game", 1280, 720)
    .plugin(plugin_crate::PulsePlugin)
    .setup(|ctx| {
        ctx.world.spawn((plugin_crate::Pulse::new(2.0),));
    })
    .run();
```

What it adds to a game:

| What | Name |
|---|---|
| Plugin | `plugin_crate::PulsePlugin` |
| Component (reflected) | `Pulse` |
| System | advances every `Pulse`, in `Phase::AfterPhysics` |
| Debug toggle | `plugin_crate.pulses` (`ctx.debug.set_toggle`, or the control endpoint's `debug.draw`) |
| Control method | `plugin_crate.set_rate` (ponko-mcp: `call_game_method`) |

```sh
cargo test    # the headless tests
cargo doc --open
```

## Versions

This crate follows semver. A game uses it with the same Ponko version that
the crate is built on:

```toml
[dependencies]
ponko = "0.2"
plugin-crate = "0.1"
```

The guide's [Plugins for other crates](https://ponko.dev/guide/plugins.html)
says how to name, version and publish a Ponko plugin.
