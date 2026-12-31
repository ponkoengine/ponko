# Ponko

Ponko is a free, open-source Rust engine for 2D and 3D games that you write
as plain code, with rendering, physics, UI, audio and networking in one crate.

[![crates.io](https://img.shields.io/crates/v/ponko.svg)](https://crates.io/crates/ponko)
[![docs.rs](https://img.shields.io/docsrs/ponko)](https://docs.rs/ponko/)
[![License: MIT or Apache-2.0](https://img.shields.io/crates/l/ponko.svg)](#license-and-credits)

| [Coin Dash](https://ponko.dev/guide/packaging.html) | [Ember Hop](https://ponko.dev/guide/ember-hop.html) | [Shard Grove](https://ponko.dev/guide/shard-grove.html) |
|---|---|---|
| ![Coin Dash: the player on a grass field among coins](book/src/images/coin-dash.jpg) | ![Ember Hop: the ember spirit in a cave](book/src/images/ember-hop.jpg) | ![Shard Grove: the warden and a crawler in the grove](book/src/images/shard-grove.jpg) |

The three reference games ship with the engine as examples, and the test suite plays them.

## Try it

You need Rust 1.95 or newer. On Linux, also `libasound2-dev` and `libudev-dev`
([Getting started](https://ponko.dev/guide/getting-started.html) has the details).

```sh
cargo install ponko_cli
ponko new my_game
cd my_game && cargo run
```

To start by hand, run `cargo new my_game && cd my_game && cargo add ponko`,
save a picture as `assets/crab.png` next to `Cargo.toml` (for example
[the engine's own](https://raw.githubusercontent.com/ponkoengine/ponko/main/assets/crab.png)),
and put this in `src/main.rs`:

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

Most examples also build for the web: `web/build.sh battle` writes
`target/web/battle/`, ready to serve ([Web builds](https://ponko.dev/guide/web.html) lists what
it needs). The [web gallery](https://examples.ponko.dev/) has 49 of them on
pages of their own, to play in the browser.

## What you get

The word in bold is the feature's [maturity level](https://ponko.dev/guide/maturity.html).
Nothing is **proven** today: that needs the reference games' runs recorded on
Linux, macOS and Windows, and only macOS and a Linux container are recorded
(#474, #500), so the features the reference games use are **tested** until
then.

- **Tested:** an archetype ECS, systems and a fixed-step clock ([Entities, components, queries](https://ponko.dev/guide/ecs.html)).
- **Tested:** 2D drawing, sprite sheets, Tiled tilemaps, text and the camera ([Drawing](https://ponko.dev/guide/drawing.html)).
- **Tested:** 2D physics, 3D physics, characters and vehicles ([Physics](https://ponko.dev/guide/physics.html), [3D physics](https://ponko.dev/guide/physics3d.html)).
- **Tested:** a 3D renderer with PBR materials, glTF, skinned animation, shadows, terrain and water ([3D](https://ponko.dev/guide/3d.html)).
- **Tested:** retained UI, saves, headless runs and sound ([UI](https://ponko.dev/guide/ui.html), [Headless runs and testing](https://ponko.dev/guide/headless.html), [Sound](https://ponko.dev/guide/audio.html)).
- **Tested:** replication and lockstep on loopback; web builds; a C API and C++17 wrapper ([Multiplayer](https://ponko.dev/guide/multiplayer.html), [Web builds](https://ponko.dev/guide/web.html), [C and C++](https://ponko.dev/guide/c-cpp.html)).

## Measured

Three rows of the [scoreboard against Bevy 0.20.1](https://ponko.dev/guide/performance.html#ponko-vs-bevy-the-scoreboard)
([`bench/compare/results/scoreboard.md`](bench/compare/results/scoreboard.md)):
a MacBook Pro with an Apple M4 Max, macOS 27.2.1, Metal, release builds, the
median of three runs, in milliseconds per frame or tick.

| Workload | Ponko | Bevy | Measured |
|---|---:|---:|---|
| ECS: iterate 1M entities (one archetype) | 0.165 | 0.390 | 2026-11-22, `5e5af4ee` and uncommitted changes |
| Sprites: 100k moving, one frame drawn | 1.10 | 11.6 | 2026-11-22, `5e5af4ee` and uncommitted changes |
| 3D: 1,000 skinned characters with a sun shadow | 2.38 | 3.83 | 2026-11-26, `431fae00` |

Bevy has a pipelined renderer, which Ponko lacks. One Windows row is out of
date: with Vulkan, Bevy drew the skinned characters faster (8.35 against
8.72 ms) in a run made before Ponko's skinning was batched, and that
machine has not run it since
([#719](https://github.com/ponkoengine/ponko/issues/719)). The
[method](bench/compare/README.md), the other rows and the Windows tables are
on the [benchmarks page](https://ponko.dev/guide/performance.html).

## Status, and when not to use it

Ponko is at 0.2.0, released on 2026-12-07; `main` becomes 0.3.0 and already
has its breaking changes. There is no 0.2.1. Its first
commit is from 2026-11-02 and its first release, 0.0.1, from 2026-11-08.
[STABILITY.md](STABILITY.md) says what a release may change.

There is no CI: a maintainer runs the list of checks
([`scripts/checks.yml`](scripts/checks.yml)) on a machine and records the
result. What is recorded today:

| System | What is recorded |
|---|---|
| macOS, Apple silicon (M4 Max, Metal) | The whole list that applies to a Mac, with the package smoke runs of the reference games and the browser checks: [check results: macOS](https://ponko.dev/guide/check-results/macos.html) |
| Windows 11, AMD (Ryzen 5 3600, Radeon RX Vega; DirectX 12 and Vulkan) | The render and example fixes found there (#494, #496, #600, #606), [Shard Grove's frame-time baseline](bench/shard_grove/windows-ryzen5-3600-rx-vega/README.md) and the [scoreboard against Bevy](https://ponko.dev/guide/performance.html#windows-desktop-ryzen-5-3600-radeon-rx-vega-directx-12-and-vulkan). A record of the whole list on Windows is not in the repository yet. |
| Linux | The list in a container with Mesa's software drivers, on 2026-12-07: [check results: Linux](https://ponko.dev/guide/check-results/linux.html). A run on a real desktop is next: [#500](https://github.com/ponkoengine/ponko/issues/500) |

When not to use Ponko:

- You want to make the whole game in a visual editor. Use Godot. `ponko editor`
  makes levels, terrain, materials and menus and plays the game, but it is
  experimental, no game has been built with it yet, the rules of the game stay
  code, and you can add commands to it but no panels of your own.
- You want a large ecosystem of plugins, tutorials and people to ask. Use Bevy.
- You need the API to stay put. Ponko is 0.x: every release may break code
  written for the one before.
- You are shipping on consoles. They are not supported
  ([what stands in the way](https://ponko.dev/guide/consoles.html)).
- You need an engine with shipped games and a large team behind it. Ponko has
  two maintainers and no shipped games yet.

## Learn

- [The guide](https://ponko.dev/guide/) ([source](book/src/SUMMARY.md)), starting with [Getting started](https://ponko.dev/guide/getting-started.html)
- [The calls on one page](https://ponko.dev/guide/cheatsheet.html): what nearly every game calls, to print and keep beside you
- Tutorials: [a first 2D game](https://ponko.dev/guide/tutorial-2d.html), [a first 3D game](https://ponko.dev/guide/tutorial-3d.html)
- [The cookbook](https://ponko.dev/guide/cookbook/index.html): small recipes, each compiled and run by a test
- [The examples](examples/README.md), grouped by area
- [The API reference](https://docs.rs/ponko/) on docs.rs
- [Coming from Bevy](https://ponko.dev/guide/from-bevy.html) and [Ponko vs Bevy vs Unity](https://ponko.dev/guide/comparison.html)
- [Project vision](PROJECT_VISION.md), [roadmap](ROADMAP.md) and [architecture](ARCHITECTURE.md)

## Community and contributing

Questions, ideas and things you made go to
[GitHub Discussions](https://github.com/ponkoengine/ponko/discussions).
To make a first change, pick a
[good first issue](https://github.com/ponkoengine/ponko/labels/good%20first%20issue)
and read [CONTRIBUTING.md](CONTRIBUTING.md). [GOVERNANCE.md](GOVERNANCE.md)
says how decisions are made and how soon the maintainers aim to reply. Follow
the [code of conduct](CODE_OF_CONDUCT.md), and report vulnerabilities as
[SECURITY.md](SECURITY.md) says.

## How Ponko is developed

Leon Mamić owns Ponko and directs and reviews the work. Damjan Pavličević is
a second maintainer who helps with it. Much of the code is written by AI
coding agents under that direction, and most commits on `main` name an agent
as co-author. The same rules hold whoever wrote a change:
[AGENTS.md](AGENTS.md) says which checks to run before a merge, and
[`scripts/checks.yml`](scripts/checks.yml) lists all of them: formatting, `cargo test --workspace`, clippy with warnings denied, Miri
for the unsafe code in the ECS and elsewhere, AddressSanitizer and
UndefinedBehaviorSanitizer for the C API, the fuzz targets in
[`fuzz/`](fuzz/README.md), and the guide's code snippets. There is no CI, so
nothing stops a change that skipped one, and `main` has been broken for hours
that way ([#1081](https://github.com/ponkoengine/ponko/pull/1081)). Full runs
on maintainers' machines are recorded in the guide
([check results: macOS](https://ponko.dev/guide/check-results/macos.html)).

## Tools for coding agents

- `ponko-mcp` is an MCP server: an agent can launch a game headless, step it, and read and change its components.
- It also takes screenshots, profiles frames and records traces.
- `ponko new` writes an `AGENTS.md` into every new project, and an `.mcp.json` that registers the server into every new game.
- An acceptance suite of twelve game-development tasks checks the tools at each release.
- [Working with AI agents](https://ponko.dev/guide/agents.html) has the setup and the recorded runs.

## License and credits

Created by Leon Mamić and contributors; see [NOTICE](NOTICE). Dual licensed
under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
Unless explicitly stated otherwise, contributions intentionally submitted for
inclusion are licensed under both on the same terms.

The reference games use CC0 art, sound and music by Kenney, Quaternius, Poly
Haven and OpenGameArt artists (credits in each game's `CONTENT-NOTICES.txt`).

Formerly Crabby Engine; the [naming chapter](https://ponko.dev/guide/naming.html) maps the old names to the new ones.
