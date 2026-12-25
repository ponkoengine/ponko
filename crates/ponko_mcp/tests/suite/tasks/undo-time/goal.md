A small 2D game, a Rust crate (`Cargo.toml`, `src/main.rs`), is built and
running headless and paused, with its control endpoint on; reach it with
the ponko-mcp tools. A runner (`Runner`, `Transform2D`) runs to the right
at the speed in `assets/run.json` and takes the coins it reaches (`Coin`,
`Transform2D`), which `Score.coins` counts.

Goal: give the player a power over time. While the key R is held, the whole
game runs backwards at twice the speed: each simulation tick takes it two
ticks back. The runner goes back the way it came, the coins it took lie
there again, and the score goes down with them. When R is let go, the game
runs on from there as if nothing had happened. It must reach back at least
five seconds. The engine can do this by itself: use that rather than your
own record of positions.

Don't change `assets/run.json` or what the game does without R. After
changing the code, rebuild and restart the game: `quit_instance`, then
`launch` with `cwd` the game's folder and `release: false` (a debug build
takes seconds; a release build would compile the engine again).
`submit_task` builds and starts the game from your files itself.
