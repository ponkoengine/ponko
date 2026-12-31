# Ponko

**A free engine for 2D and 3D games that you write as plain Rust, C or C++.**
Graphics, physics, UI, sound, saves and networking come in one crate. The same
game runs on Windows, macOS, Linux and in the browser, and can be tested
without a window.

[![crates.io](https://img.shields.io/crates/v/ponko.svg)](https://crates.io/crates/ponko)
[![docs.rs](https://img.shields.io/docsrs/ponko)](https://docs.rs/ponko/)
[![License: MIT or Apache-2.0](https://img.shields.io/crates/l/ponko.svg)](#license-and-credits)

## Play something made with it, in your browser

| <a href="https://examples.ponko.dev/coin_dash/"><img src="book/src/images/coin-dash.jpg" width="270" alt="Coin Dash: the player on a grass field among coins"></a> | <a href="https://examples.ponko.dev/ember_hop/"><img src=".github/ember-hop.gif" width="270" alt="Ember Hop: the ember spirit hops through a cave"></a> | <a href="https://examples.ponko.dev/shard_grove/"><img src="book/src/images/shard-grove.jpg" width="270" alt="Shard Grove: the warden and a crawler in the grove"></a> |
|---|---|---|
| **[Play Coin Dash](https://examples.ponko.dev/coin_dash/)** · [code](examples/coin_dash) | **[Play Ember Hop](https://examples.ponko.dev/ember_hop/)** · [code](examples/ember_hop) · [how it is built](https://ponko.dev/guide/ember-hop.html) | **[Play Shard Grove](https://examples.ponko.dev/shard_grove/)** · [code](examples/shard_grove) · [how it is built](https://ponko.dev/guide/shard-grove.html) |

[Many more](https://examples.ponko.dev/), from one sprite to armies of 20,000.

## Make your own

```sh
cargo install ponko_cli
ponko new my_game
cd my_game && cargo run
```

A window opens with a small game in it.
[The first tutorial](https://ponko.dev/guide/tutorial-2d.html) goes on from
there to a platformer with coins, sound and a menu. You need Rust 1.95 or
newer, and on Linux two packages
([which ones](https://ponko.dev/guide/getting-started.html)).

## What the code looks like

A whole game: a crab that walks with the arrow keys.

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

To run this one, make a project with `cargo new my_game && cd my_game && cargo add ponko`
and save a picture as `assets/crab.png` next to `Cargo.toml` (for example
[the engine's own](https://raw.githubusercontent.com/ponkoengine/ponko/main/assets/crab.png)).

## Is it for you?

**Yes, if** you like to write a game as code, want one crate instead of
twenty, and don't mind being early.

**Not yet, if** you
- want to make the whole game in a visual editor (use Godot): `ponko editor`
  makes levels and plays the game, but it is experimental and the rules stay code;
- need many plugins, tutorials and people to ask (use Bevy);
- can't change your code when a new version comes, or ship on
  [consoles](https://ponko.dev/guide/consoles.html);
- need an engine with released games and a large team: Ponko has two maintainers and no released game yet.

## What you get

- An archetype [ECS](https://ponko.dev/guide/ecs.html), systems and a fixed-step clock
- [2D](https://ponko.dev/guide/drawing.html): sprites, sprite sheets, tilemaps, text, lights and a camera
- [3D](https://ponko.dev/guide/3d.html): PBR materials, glTF, skinned animation, shadows, terrain and water
- [Physics in 2D](https://ponko.dev/guide/physics.html) and [3D](https://ponko.dev/guide/physics3d.html), with characters and vehicles
- [UI](https://ponko.dev/guide/ui.html), [sound](https://ponko.dev/guide/audio.html), [saves](https://ponko.dev/guide/storage.html) and an [editor](https://ponko.dev/guide/new-editor.html) for levels
- [Multiplayer](https://ponko.dev/guide/multiplayer.html): replication, lockstep and rollback
- [Headless runs](https://ponko.dev/guide/headless.html): tests that play the game, with no window and no GPU
- [Web builds](https://ponko.dev/guide/web.html), and a [C API with a C++17 wrapper](https://ponko.dev/guide/c-cpp.html)

Each chapter says how well its part is tested; [the list](https://ponko.dev/guide/maturity.html) has them all.

## Measured

Three rows of the [scoreboard against Bevy 0.20.1](https://ponko.dev/guide/performance.html#ponko-vs-bevy-the-scoreboard),
on a MacBook Pro with an Apple M4 Max (macOS, Metal, release builds): the
median of three runs in November 2026, in milliseconds per frame or tick.

| Workload | Ponko | Bevy |
|---|---:|---:|
| ECS: iterate 1M entities (one archetype) | 0.165 | 0.390 |
| Sprites: 100k moving, one frame drawn | 1.10 | 11.6 |
| 3D: 1,000 skinned characters with a sun shadow | 2.38 | 3.83 |

On a Windows desktop with Vulkan, Bevy drew the skinned characters faster
(8.35 against 8.72 ms), in a run that
[hasn't been repeated](https://github.com/ponkoengine/ponko/issues/719) since
that part of Ponko changed. The [method](bench/compare/README.md), the
revisions and all the rows are on the
[benchmarks page](https://ponko.dev/guide/performance.html).

## Status

Ponko is at 0.2.0, released on 2026-12-07; `main` becomes 0.3.0 and already
has its breaking changes. [STABILITY.md](STABILITY.md) says what a release may
change. Most of the testing happens on macOS. What has been checked on which
system is [in the guide](https://ponko.dev/guide/contributing.html#runs-of-the-list-of-checks).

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
