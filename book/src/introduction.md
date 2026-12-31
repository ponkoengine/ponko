# Ponko

<!-- Maturity: not a feature. This page introduces the guide; each feature
     chapter carries its own level. -->

Ponko is a general-purpose 2D/3D game engine in Rust, with C and C++ bindings.
It aims to combine serious game-engine capabilities, measured performance,
clear code-first APIs and practical AI-assisted development. Large simulations
are a strength, alongside ordinary 2D and 3D games.

You do not need a large visual editor. Start with `Game::new()`, setup code and
systems; use external asset tools and the optional runtime inspector when they
help. Modular internals should support an integrated experience: common things
work immediately, advanced things can be customized, and neither requires
understanding the whole engine.

Read the [project vision](../../PROJECT_VISION.md),
[architecture](../../ARCHITECTURE.md),
and [roadmap](../../ROADMAP.md) for direction,
current limitations and planned work. The [Bevy and Unity comparison](comparison.md)
explains the tradeoffs; Ponko does not claim feature parity or overall superiority.

## Start small, scale when needed

This whole game loads `assets/crab.png`, moves it with the arrow keys, and
quits on Escape:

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

The C++ wrapper provides `ponko::` through `ponko.hpp`. Continue with [Getting started](getting-started.md) for installation
and the paired API examples.

Grow into [entities and systems](ecs.md), fixed-step simulation and parallel
queries as needed. A [headless run](headless.md) advances simulation without a
window or GPU. Configure a minimal build with Cargo features when those
dependencies should also be omitted. Parallel query iteration is built in,
and systems that declare what they use can opt into
[running at the same time](parallel-systems.md).

## Current tools and future goals

Ponko includes a wgpu 2D/3D renderer, physics integrations, scenes/prefabs,
audio, UI, networking and native bindings. Feature availability and platform
limits vary; use the relevant chapters and roadmap before relying on a complete
workflow. Renderer restructuring and stronger ECS scheduling are gradual
improvements to existing systems, not replacements already delivered.

[AI-agent tools](agents.md) can launch a game, inspect reflected state, step
exact ticks, read logs and measure performance. For visual checks, launch a
windowed instance and request a screenshot. A useful loop is: edit, launch,
run a fixed scenario, inspect state and timings, correct, and repeat with
evidence. The [agent acceptance suite](agents.md#the-agent-acceptance-suite)
replays twelve tasks through these tools and scores them; reliable autonomous
creation of complete games remains a goal.

## How this book is laid out

- **Guide:** practical chapters for game code, assets, rendering, simulation and tools.
- **Reference:** benchmarks, public APIs, compatibility and contribution guidance.

Every page is searchable: press `S` or click the magnifying glass. Use
[performance measurements](performance.md) to understand specific workloads;
benchmark results do not establish a general engine ranking.

## Status and compatibility

Formerly Crabby Engine; [Naming and compatibility](naming.md) maps the old
names to the new ones. This guide follows `main`; an installed release may
differ. Ponko is at 0.x:
[STABILITY.md](../../STABILITY.md)
says what a release may change and what it keeps (API and ABI, MSRV, saved
worlds, MCP and determinism).

Ask a question, share an idea or show what you made in
[GitHub Discussions](https://github.com/ponkoengine/ponko/discussions). Help
improve the engine through [Contributing](../../CONTRIBUTING.md).
