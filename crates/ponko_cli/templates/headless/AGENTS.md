# Agent instructions

{{project-name}} is a headless simulation (no window, GPU or sound) made with the Ponko engine
(<https://ponko.dev/guide/>).

## Commands

- `cargo test`: the headless tests in `tests/sim.rs`. Run them after every change.
- `cargo run` runs 600 ticks and prints a summary (`TICKS` sets how many).
- `ponko package` builds the download players get (release build, assets, licenses, the host OS's archive) and starts it once headless; `"package"` in `assets/project.json` can say what goes in.
- Never open a window in tests: use `run_headless(ticks)`, which needs no
  window or GPU.

## Layout

- `src/lib.rs`: the game's rules (systems, components, setup). Sim systems
  hold the game logic and read no input directly, so tests and agents can
  drive them headless.
- `src/main.rs`: starts it.
- `assets/project.json`: its name and what `ponko package` ships.
- `assets/`: files the game loads by name (`settings.json` holds the numbers
  to tune).

## Driving the running game (MCP)

`.mcp.json` registers `ponko-mcp`, an MCP server that launches the game,
reads and changes its reflected components and resources, steps ticks,
injects input and takes screenshots. Install it once with
`cargo install ponko_mcp`. Read the guide's chapter on working with agents
before using it: <https://ponko.dev/guide/agents.html>. In short:

- `search_docs` and `read_docs` look things up in the guide and the API of the
  engine version this game uses. Do that before you write engine code: Ponko
  is newer than what you know.
- `launch` (in this folder) builds and starts the game headless and paused;
  `run_ticks`, `get_entity`, `get_resource` and `set_component` inspect and
  change it; `quit_instance` stops it.
- Only reflected types are visible. A component that derives `Component`,
  `Serialize` and `Deserialize` is, by itself; a resource is after
  `ctx.world.reflect_resource::<T>()` (see `setup` in `src/lib.rs`).
- The control endpoint the server talks to opens only in debug builds run
  with `PONKO_CONTROL=1` (`launch` sets it): <https://ponko.dev/guide/control.html>.
