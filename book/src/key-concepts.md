# Key concepts

<!-- Maturity: not a feature. An overview of the ideas the other chapters
     build on; each feature it names carries its level on its own chapter. -->

A Ponko game is made of five things: a **`Game`** that you configure and
run, a **`Ctx`** that every piece of game code receives, the **world** that
holds your entities and data, **systems** that change the world every tick or
every frame, and **assets** loaded from files. This page shows each in a few
lines and links to the chapter that goes deeper. The examples are in Rust;
the [C and C++](c-cpp.md) chapter has the same ideas for those languages.

## Game: the builder

`Game::new(title, width, height)` starts a builder. You add systems and
startup code to it, then run it:

```rust
# fn movement(_: &mut Ctx) {}
# fn draw(_: &mut Ctx) {}
# fn spawn_player(_: &mut Ctx) {}
let game = Game::new("My Game", 800, 600)
    .sim_system(movement) // game rules, at a fixed rate
    .system(draw)         // once per drawn frame
    .setup(spawn_player); // once, before the first system
game.run();               // or game.run_headless(600) in a test
```

- `run()` opens a window and returns when the game quits.
- `run_headless(ticks)` runs that many simulation ticks with no window and
  no GPU, and returns the world, so a test can check it. See
  [Headless runs and testing](headless.md).
- Options such as `.fixed_hz(120)` or `.physics(vec2(0.0, 980.0))` (2D physics
  with this gravity) go on the same builder.
  [Getting started](getting-started.md#setup-on-the-builder) has the order
  the builder accepts calls in.

## Ctx: the world and the services

Every system is a function that takes `&mut Ctx`. `Ctx` is a set of public
fields, one per area of the engine:

| Field | What it is |
|---|---|
| `ctx.world` | Entities, components and resources |
| `ctx.commands` | Changes to the world, applied after the current system returns |
| `ctx.later` | Work for the whole game, done after the current system returns |
| `ctx.events` | Messages between systems |
| `ctx.time` | The frame and simulation clocks, pause and speed |
| `ctx.input` | Keyboard, mouse, gamepads, named actions |
| `ctx.gfx` | Drawing, textures, fonts and, with the `3d` feature, everything on the GPU |
| `ctx.audio` | Sounds and music |
| `ctx.ui` | The retained widget tree |
| `ctx.camera` | The 2D camera (`ctx.scene3d` holds the 3D camera and lighting) |
| `ctx.assets` | Asset sources, data files, saving scenes and prefabs |
| `ctx.storage` | The player's saves and settings |

Because they are separate fields, two of them can be used at the same time:
you can read `ctx.time` or play a sound while a query on `ctx.world` is
running. The API reference of `Ctx` lists every field, and [Ctx and its
services](services.md) explains the few calls that need several areas at
once and stay on `Ctx` itself.

## The world: entities, components, resources

An **entity** is an id. A **component** is a plain Rust type attached to an
entity. A **resource** is a single value of a type, not attached to any
entity: the score, the settings, a level.

```rust
#[derive(Component)]
struct Velocity(Vec2);

struct Score(u32); // a resource needs no derive

// Spawn an entity with two components:
let player = ctx.world.spawn((ponko::d2::Transform::at(vec2(400.0, 300.0)), Velocity(Vec2::ZERO)));

// Visit every entity that has both components:
ctx.world
    .query::<(&mut ponko::d2::Transform, &Velocity)>()
    .for_each(|(t, v)| t.position += v.0);

// Resources:
ctx.world.insert_resource(Score(0));
ctx.world.resource_mut::<Score>().0 += 10;
# let _ = player;
```

While a query is running you can't spawn or despawn in the same world.
Record the change in `ctx.commands` instead; it is applied right after the
system returns, before the next system starts:

```rust
# #[derive(Component)]
# struct Health(i32);
ctx.world.query::<(Entity, &Health)>().for_each(|(e, h)| {
    if h.0 <= 0 {
        ctx.commands.despawn(e);
    }
});
```

What needs the whole `ctx`, such as an effect, a shake of the camera or a
prefab, can't be had in the loop either, because the query has a part of it.
Ask `ctx.later` for it; it is done right after the commands:

```rust
# #[derive(Component)]
# struct Foe { health: f32 }
# fn burn(ctx: &mut Ctx) {
for (t, foe) in ctx.world.query::<(&ponko::d2::Transform, &mut Foe)>().iter() {
    foe.health -= 1.0;
    if foe.health <= 0.0 {
        let at = t.position;
        ctx.later.shake_camera(0.3);
        ctx.later.run(move |ctx| explode(ctx, at));
    }
}
# }
# fn explode(_: &mut Ctx, _: Vec2) {}
```

[Entities, components, queries](ecs.md) covers queries, filters and change
detection; [Events](events.md) covers `ctx.events.send` and
`ctx.events.read`.

## Systems: per tick and per frame

There are two kinds of systems, and the difference matters:

| | `sim_system` | `system` |
|---|---|---|
| Runs | at the fixed rate, 60 times a second unless `.fixed_hz` says otherwise; 0 or more times per drawn frame | once per drawn frame |
| `ctx.time.dt()` | the fixed step (1/60 s by default) | the real time since the last frame (`game_dt()` stands in a [pause](sim-clock.md#what-a-pause-stops)) |
| Use for | game rules, physics, AI: anything that must behave the same at any frame rate | input, the camera, drawing |
| In `run_headless` | runs | doesn't run |

```rust
#[derive(Component)]
struct Velocity(Vec2);

// A simulation system: the same result at any frame rate.
fn movement(ctx: &mut Ctx) {
    let dt = ctx.time.dt(); // the fixed step here
    ctx.world
        .query::<(&mut ponko::d2::Transform, &Velocity)>()
        .for_each(|(t, v)| t.position += v.0 * dt);
}

// A frame system: reads the keyboard once per drawn frame.
fn quit_on_escape(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
}

# let _ =
Game::new("My Game", 800, 600)
    .sim_system(movement)
    .system(quit_on_escape);
```

A system that takes `&mut Ctx` runs alone, with all of `Ctx`, and systems
of one kind run in the order you add them ([Parallel
systems](parallel-systems.md) describes the opt-in exception). Keep the rules in simulation systems and let frame systems turn
input into data the rules read: then a test, or an AI agent, can play the
game headless by setting that data. The project `ponko new` makes is built
this way. [Systems and the frame](systems.md) has the phases, the order of
one frame and the built-in systems; [Game states](states.md) has menus and
pause.

## Assets: files under `assets/`

Textures, sounds, fonts, meshes and data files are loaded by name from an
`assets/` folder. With `cargo run` that is the folder next to `Cargo.toml`;
a packaged game looks next to its executable.

```rust
# #[derive(serde::Deserialize)]
# struct Settings { speed: f32 }
let crab = ctx.gfx.load_texture("crab.png"); // a handle, cheap to copy
ctx.world.spawn((ponko::d2::Transform::at(vec2(400.0, 300.0)), ponko::d2::Sprite::new(crab)));

// A JSON file as a resource:
ctx.assets.load_resource::<Settings>(&mut ctx.world, "settings.json");
```

- A load returns a **handle** (`Texture`, `Sound`, `Font`, ...), a small
  `Copy` value. `ctx.free(handle)` gives the memory back; [Handles](handles.md)
  has the rules.
- `load_*` panics when the file is missing, with a message that says where
  it looked. Each has a `try_load_*` twin that returns a `Result`, for files
  that may be absent ([When loading fails](getting-started.md#when-loading-fails)).
- In debug builds, editing a loaded image or data file changes it in the
  running game ([Data files](data-files.md)).

[Loading screens](loading.md), [Streaming](streaming.md) and [Asset
sources](asset-sources.md) cover larger games.

## Where to go next

- Build a game step by step: [Tutorial: a first 2D game](tutorial-2d.md) or
  [Tutorial: a first 3D game](tutorial-3d.md).
- Copy a small piece: the [Cookbook](cookbook/index.md).
- Something doesn't work: [Troubleshooting](troubleshooting.md) and
  [When something fails](errors.md).
