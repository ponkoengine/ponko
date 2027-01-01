# Getting started

<!-- Maturity: not a feature. Setup steps; the features it uses carry their
     own levels. -->

## What you need

| What | For | How |
|---|---|---|
| Rust 1.95 or newer | everything | `rustup update stable` |
| On Linux: the ALSA and udev development files, and `pkg-config` | sound and gamepads, which are on by default | `sudo apt-get install libasound2-dev libudev-dev` (Debian, Ubuntu); other distributions in [Troubleshooting](troubleshooting.md#linux-the-build-stops-in-alsa-sys-or-libudev-sys) |
| A GPU driver: Metal (macOS), Direct3D 12 or Vulkan (Windows), Vulkan (Linux) | games that open a window | headless tests and simulations need no GPU |
| The `ponko` command | `ponko new` and packaging | `cargo install ponko_cli` (below) |

## A new project

The `ponko` command makes a project that builds, tests and can be driven by
an AI agent as it is:

```sh
cargo install ponko_cli
ponko new my_game        # a 2D game; --3d for a 3D game, --headless for a simulation
cd my_game
ponko editor             # edit the level, and play it
cargo run                # the game, in a window
cargo test               # headless tests: no window, no GPU
ponko package            # the download for players: release build, assets, licenses, archive
ponko textures           # GPU-compressed .ktx2 textures from your images (see Drawing)
ponko cook               # runtime-ready assets under the same names (package does it for you)
```

**The first build** compiles the engine and all its dependencies once. For
the 2D template it took 45.8 seconds on an Apple M4 Max (14 cores), with the
dependencies already downloaded; [Build times and download
sizes](performance.md#build-times-and-download-sizes) has how it was measured
and the numbers for the 3D tutorial and release builds. After that,
`cargo run` rebuilds only your crate: under half a second after a one-line
change on the same machine. If the build or the window fails, see
[Troubleshooting](troubleshooting.md).

`ponko_cli` is new in 0.2. The newest from the repository instead: `cargo install ponko_cli --git https://github.com/ponkoengine/ponko`.
[The `ponko` command](cli.md) lists every command and option.

| Template | Engine features | What's in it |
|---|---|---|
| `--2d` (the default) | window, sound, gamepads, clips, `physics`, and the inspector while you develop | a level with a square to move and six coins to collect, and a score |
| `--3d` | the same with `3d` and `physics3d` | a level with a spinning cube, a pillar and a ball on a ground, in sunlight |
| `--headless` | none (`default-features = false`): no window, GPU or sound | a thousand walkers bouncing around a square, and a summary |

A whole small game to change into your own, with a title, saving and levels, is
a [starter kit](kits.md): `ponko new my_game --kit platformer`. For a city
builder, a transport company or a park, [A game of building](builder-games.md)
shows which parts of the engine go together.

Each project has:

- `Cargo.toml` with the engine and a fast debug profile (below);
- `assets/project.json` with the title, the window, the gravity and the level it
  starts with, which the game, the editor and `ponko package` read
  ([The project file](project.md));
- `src/lib.rs` with the rules as sim systems, `src/main.rs` that starts the
  game (`HEADLESS=1 cargo run` runs it without a window), and headless tests
  in `tests/` ([Headless runs and testing](headless.md));
- `assets/levels/main.json` in the two games: the level the game starts with.
  `ponko editor` opens it, and it is the file to change first: move the coins,
  add more, press Play ([The editor](new-editor.md));
- `assets/settings.json`, numbers to tune, which a debug build reloads when
  you save it ([Data files](data-files.md));
- `.mcp.json`, which registers [`ponko-mcp`](agents.md) for your coding agent
  (`cargo install ponko_mcp` once), and `AGENTS.md` (`CLAUDE.md` points at it)
  with the commands, the layout and a pointer to [the agents chapter](agents.md).

[Key concepts](key-concepts.md) explains the parts of the project's code
(the `Game` builder, `Ctx`, the world, the two kinds of systems and assets)
on one page. To build a whole game from here, step by step, follow [Tutorial: a first 2D
game](tutorial-2d.md) (a platformer with a level from a level editor, a menu
and saves) or [Tutorial: a first 3D game](tutorial-3d.md) (a glTF scene, a
character controller, lights and UI). [A small 3D adventure](small-adventure.md)
goes from `ponko new` to the download on one page.

The project depends on the released engine from crates.io. `--git <url>` or
`--path <checkout>` points it at an engine repository or a local checkout
instead (for features that are only on `main` so far, see below).

The same templates work with
[cargo-generate](https://github.com/cargo-generate/cargo-generate), if you
have it. `--tag` takes the templates of the release, which fit the engine on
crates.io (without it you get those of `main`):

```sh
cargo generate --git https://github.com/ponkoengine/ponko --tag v0.2.0 crates/ponko_cli/templates/2d   # or 3d, headless
```

### The fast debug profile

The templates' `Cargo.toml` builds debug builds like this:

```toml
[profile.dev]
opt-level = 1

[profile.dev.package."*"]
opt-level = 3
debug = "line-tables-only"

[profile.dev.package.syn]
opt-level = 0
```

Your own code gets light optimization, and the engine and every other
dependency full optimization, which they get once and keep: games and tests
run faster than in a plain debug build, rebuilding after an edit
stays quick, and your code keeps full debug info and debug checks. The
dependencies keep line tables only, enough for backtraces with files and
lines, and `syn` (which only runs inside derive macros while building) isn't
optimized: together that makes a clean debug build about a quarter faster.
Add it to a project you made by hand too. The templates also have a
`.cargo/config.toml`, which keeps the built engine in one folder for all your
projects ([One built engine for all
projects](performance.md#one-built-engine-for-all-projects)) and has faster
linkers for Linux and Windows to switch on,
and `dist` and `dist-web` profiles for smaller downloads; [Build times and
download sizes](performance.md#build-times-and-download-sizes) has the
numbers.

## Your first game

To start by hand instead, add the engine to a new project from crates.io:

```sh
cargo new my_game && cd my_game
cargo add ponko
```

In `Cargo.toml` the command above writes:

```toml
[dependencies]
ponko = "0.2"
```

Its API reference is [on docs.rs](https://docs.rs/ponko/latest/ponko/).
**This guide matches the `main` branch**, which can be ahead of the release on
crates.io: the note under every page's title names the version `main` is at and
says how many changes it has that no release has yet. A section or call that is
only on `main` says so where that has been noticed: **not in 0.2.0**, on `main`
for 0.3.0. The program below works with both. If another one doesn't compile
with the release, that is the likely reason, and `main` is the way to follow
it. To use `main`, depend on it instead:
`ponko = { git = "https://github.com/ponkoengine/ponko" }` (or
`cargo add ponko --git https://github.com/ponkoengine/ponko`); the guide's
examples compile against that line. The [changelog](../../CHANGELOG.md) lists
what each release added. [The API reference](api.md#which-version-the-guide-matches)
says how to build the reference for `main` locally, with the features the
3D, physics and navigation chapters need.

Then in `src/main.rs` (Rust) or `main.cpp` (C++: the function below, with
`#include "ponko.hpp"` above it and a `main` that calls it; [C and
C++](c-cpp.md#get-the-library) has the whole file, the library to download and
the build):

<div class="lang-pair">
<div>

```rust
use ponko::prelude::*;

struct Crab {
    picture: Texture,
    place: Vec2,
}

fn main() {
    Game::new("My Game", 800, 600).setup(setup).system(frame).run();
}

// Runs once, when the game starts.
fn setup(ctx: &mut Ctx) {
    let picture = ctx.gfx.load_texture("crab.png");
    ctx.world.insert_resource(Crab { picture, place: vec2(400.0, 300.0) });
}

// Runs every frame.
fn frame(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) { ctx.quit(); }
    let crab = ctx.world.resource_mut::<Crab>();
    if ctx.input.key_down(Key::Right) { crab.place.x += 200.0 * ctx.time.dt(); }
    if ctx.input.key_down(Key::Left) { crab.place.x -= 200.0 * ctx.time.dt(); }
    ctx.gfx.draw(crab.picture, crab.place);
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:first_game_full}}
```

</div>
</div>

The game draws `crab.png`, which the engine looks for in an `assets/` folder
next to `Cargo.toml`. Save any PNG there under that name before `cargo run`,
for example the one in the engine's repository:

```sh
mkdir -p assets
curl -L -o assets/crab.png https://raw.githubusercontent.com/ponkoengine/ponko/main/assets/crab.png
```

Without the file, `load_texture` stops the game at start with a message
that names the file, the folders it looked in and what to do:

```text
thread 'main' panicked at src/main.rs:5:28:
ponko: "crab.png" not found in assets/. Looked in:
  /home/you/my_game/assets (next to Cargo.toml, in the working directory; no such folder)
  /home/you/my_game/target/debug/assets (next to the program; no such folder)
Check spelling and case, or place the file under one of these assets/ folders. Nearby names: (none)
Hint: none of these assets/ folders exists: make an assets/ folder next to Cargo.toml (where `cargo run` looks) and put the file in it.
```

That is the message on `main` (**not in 0.2.0**). 0.2.0 names a file inside
the engine instead of your line, lists the folders without the reasons and
the hint, and on macOS follows the message with a second panic ("panic in a
function that cannot unwind"), a backtrace and an abort: the first message
is the one that says what is wrong. A project from `ponko new` (above) needs
no picture: the sprites of its level show the built-in `shape:square` and
`shape:circle`.

`setup` runs once, `frame` is a system that runs every frame, and `Crab` is
what the game remembers in between: a resource, a value the world holds one
of. In C++ the state lives in variables the system captures. For small games
that's all you need; when things grow, move to
[entities and systems](ecs.md).

On `main` (**not in 0.2.0**), `setup` may also return a closure that runs
every frame, and the variables moved into it are the state. Many small
examples in this guide are written that way:

```rust
# use ponko::prelude::*;
# fn main() {
Game::new("My Game", 800, 600)
    .setup(|ctx| {
        let crab = ctx.gfx.load_texture("crab.png");
        let mut x = 400.0;
        move |ctx: &mut Ctx| {
            x += 20.0 * ctx.time.dt();
            ctx.gfx.draw(crab, vec2(x, 300.0));
        }
    })
    .run();
# }
```

Everything here comes in with `use ponko::prelude::*;`: `Game`, `Ctx`,
`Vec2`, `Color`, `Key`, the ECS types and the common components. Add
`use ponko::d2::*;` or `use ponko::d3::*;` for one dimension's names
([Naming and compatibility](naming.md)).

## Run the examples

Clone the repository and run any example:

```sh
git clone https://github.com/ponkoengine/ponko
cd ponko
cargo run --release --example boids
```

| Example | What it shows |
|---|---|
| `window` | The smallest game: a window, input, one sprite |
| `sprites` | Drawing many sprites with tint, rotation and scale |
| `ecs` | Entities, components and systems, with sim controls |
| `bunnymark` / `bunnymark_ecs` | Sprite throughput, immediate mode vs ECS |
| `boids` | Flocking with a spatial grid on all cores |
| `ants` | Ant colonies: pheromone trails, foraging, growth; up to millions of ants |
| `headless` | A million agents with no window or GPU |
| `coin_dash` | A small complete game (title, the engine's options page, rounds, pause, saved progress, sound), tested headlessly, packaged for the desktop and built for the web; see [A complete game, packaged](packaging.md) and [Headless runs and testing](headless.md#a-complete-game-tested-headlessly) |
| `examples/cpp/coin_dash/` | Coin Dash in C++, with the Rust game's scenario tests (see [C and C++](c-cpp.md#a-complete-game-coin-dash-in-c)) |
| `examples/cpp/boids.cpp` | The boids example in C++ (build with CMake, see [C and C++](c-cpp.md)) |

Always use `--release` for anything with many entities, and for every
measurement: a debug build optimizes your code lightly at most, and keeps
its debug checks.

## Setup on the builder

Once a game has systems, its startup work goes on the builder too:
`Game::setup` takes the startup code, and more than one is fine.

<div class="lang-pair">
<div>

```rust
# fn movement(_: &mut Ctx) {} fn spawn_enemies(_: &mut Ctx) {}
# let with_enemies = true;
let game = Game::new("My Game", 800, 600)
    .sim_system(movement)
    .setup(|ctx| {
        let crab = ctx.gfx.load_texture("crab.png");
        ctx.world.spawn((ponko::d2::Transform::at(vec2(400.0, 300.0)), ponko::d2::Sprite::new(crab)));
    });
// Startup chosen at run time: each call adds one more callback.
let game = if with_enemies { game.setup(spawn_enemies) } else { game };
game.run(); // or run_headless(ticks)
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:builder_setup}}
```

</div>
</div>

- Setup callbacks run once, after the window and the renderer exist and
  before any system, in the order they were added. A
  [plugin](systems.md#plugins)'s `setup` is in the same queue, at the place
  the plugin was added.
- Commands recorded in a callback are applied when it returns, so the next
  callback and the first system see what it spawned.
- Systems, options, plugins and `setup` come in any order, so the tests of
  a `ponko new` project take the same `game()` and add what they need:
  frames (`headless_frames`), scripted input (`input_scenario`), a save
  folder of their own (`data_dir`), a `seed`, or systems.
- A game whose startup is all in its [plugins](systems.md#plugins) and
  systems needs no `setup`.
- `setup` may return a closure, which then runs every frame after the
  frame systems, as in the program at the top of this page. Several setups
  may each return one; they run in the order they were added.

A test whose startup code borrows a local variable (a timer, a counter)
passes it to `run_headless_with(ticks, |ctx| ...)`: it runs after the
stored setups, which can't borrow.

## When loading fails

`load_texture`, `load_mesh`, `load_sound`, `load_font` and the other
`load_*` / `create_*` calls are for setup code, where a missing file is a
bug: they panic with a message that says what's wrong and where the engine
looked. Each has a `try_` twin that returns `Result<_, ponko::error::Error>`
instead, for assets that may legitimately be missing (a mod, an optional
skin, a user's file):

```rust
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {
match ctx.gfx.try_load_texture("skins/gold.png") {
    Ok(skin) => { /* use it */ let _ = skin; }
    Err(e) if e.kind() == ErrorKind::NotFound => { /* no skin installed */ }
    Err(e) => eprintln!("{e}"), // "ponko: ..." with the reason
}
# }
```

Match on `e.kind()` (`NotFound`, `Io`, `Decode`, `Shader`, `Invalid`,
`BadHandle`, `Limit`, ...), not on the message text, which may change.
`ponko::error::Error` implements `std::error::Error`, so `?` passes it on into a
`Box<dyn Error>` or your own error type.

Calls that can fail in normal play return `Result<_, ponko::error::Error>` under
their plain name and have no panicking twin: loading a scene and spawning a
prefab (`ctx.load_scene`, `ctx.spawn_prefab`), saving them
(`ctx.save_scene`, `save_prefab`), loading JSON into a component or
resource (`ctx.assets.load_reflected_component_json`, `load_reflected_resource_json`), starting a ragdoll,
baking a reflection probe, and your own decoders (`ctx.assets.load_with`).
In C and C++, `ponko_last_error_kind()` and `ponko::error::kind()` give the
same kinds ([C and C++](c-cpp.md)).

## Recoverable startup

Use `try_setup` to return loader errors with `?`, and a fallible runner to
let the caller decide how to present them. Setup callbacks and plugins run
in registration order; the first error stops startup before any systems run.
Configuration such as `.fixed_hz(60)` can come before or after `.try_setup(...)`.

```rust,no_run
use ponko::prelude::*;

fn main() -> Result<(), Error> {
    Game::new("My game", 800, 600)
        .try_setup(|ctx| {
            let texture = ctx.gfx.try_load_texture("player.png")?;
            ctx.world.insert_resource(texture);
            Ok(())
        })
        .fixed_hz(60)
        .try_run()?;
    Ok(())
}
```

On native platforms `try_run` returns event-loop, window, GPU surface,
adapter and device initialization failures, plus setup/plugin errors.
Startup failures return directly without invoking the panic hook, including
in `panic = "abort"` builds. A GPU that is lost while the game runs ends
`try_run` with an error too (kind `ErrorKind::GpuLost`), after the game had a
frame to save: see
[The GPU stops while the game runs](errors.md#the-gpu-stops-while-the-game-runs).
User panics are not covered. The ordinary `run` and `run_headless` methods
panic with the error's message.

Browser startup is asynchronous. Only event-loop construction errors can
return to the caller. After submission, winit transfers control using a
JavaScript control-flow exception; the call does not return, even on normal
exit. Window/GPU/setup failures after submission are reported in the browser
console as error diagnostics (without invoking the panic hook) and stop
startup. A Rust `main` returning `Result` cannot receive
those later failures; use the console to diagnose them.

The C `ponko_game_run` is built on `try_run`: a refused window, GPU or
event loop comes back as `PONKO_INVALID_ARGUMENT` (not a caught panic), with
`ponko_last_error_kind()` giving `PONKO_ERROR_UNSUPPORTED` and `ponko_last_error()`
the message. C++ `ponko::game::run` throws `ponko::error` from that status.
