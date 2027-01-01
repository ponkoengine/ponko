# The Ponko guide

<!-- Maturity: not a feature. This page introduces the guide; each feature
     chapter carries its own level. -->

Ponko is a free engine for 2D and 3D games that you write as plain Rust, C or
C++.

[![Crab Cove: a crab in front of a pond, with coins above the ground](images/crab-cove.jpg)](https://examples.ponko.dev/tutorial_2d/)

**This is the game that the first tutorial builds.**
[Play it in the browser](https://examples.ponko.dev/tutorial_2d/), or
[build it](tutorial-2d.md).

| I want to … | |
|---|---|
| **make my first game** | [Getting started](getting-started.md), then [the 2D tutorial](tutorial-2d.md): a level, coins, sound and a menu |
| make a 3D game | [The 3D tutorial](tutorial-3d.md): a character, a camera, light and physics. Then [a small 3D adventure](small-adventure.md), from start to download |
| begin with a game that already runs | [Starter kits](kits.md): a platformer, a top-down game, an adventure, first person |
| build levels with the mouse | [The editor](new-editor.md) |
| find out how to do one thing | [The cookbook](cookbook/index.md): short recipes that run |
| look up a call | [The calls on one page](cheatsheet.md) |
| switch from Bevy | [Coming from Bevy](from-bevy.md) |
| use C or C++ | [C and C++](c-cpp.md) |
| let a coding agent run my game | [Working with AI agents](agents.md) |
| know if it fits | [What works today and how well it is tested](maturity.md), and [Ponko next to Bevy and Unity](comparison.md) |

## This is a whole game

It loads `assets/crab.png`, moves it with the arrow keys and quits on Escape:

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

[Getting started](getting-started.md) takes you from an empty folder to this
program.

## How to read this guide

"Start here" in the table of contents is short and meant to be read in order.
Everything after it is for looking up: a chapter for each part of the engine,
in any order. Press `S` to search all of them.

At the top of a chapter stands how well its subject is
[tested](maturity.md). The guide follows the newest code; the note under each
title says which release that is.

## More about Ponko

- Ask a question or show what you made in
  [GitHub Discussions](https://github.com/ponkoengine/ponko/discussions).
- [Contributing](../../CONTRIBUTING.md) says how to help.
- [Stability](../../STABILITY.md) says what a release may change.
- [Vision](../../PROJECT_VISION.md), [architecture](../../ARCHITECTURE.md) and
  [roadmap](../../ROADMAP.md) are for people who work on the engine.
