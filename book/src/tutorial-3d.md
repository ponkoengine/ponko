# Tutorial: a first 3D game

> **Maturity: [tested](maturity.md).** Game: none (the tutorial's own game).
> Tests: `tests/tutorial_3d.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks); the web build is linted for
> `wasm32`. Graphics: not involved. Missing: a reference game that uses it.

This tutorial builds **Lantern Yard** from an empty project: a walled yard
loaded from a glTF file, a character you walk around it with a camera behind
it, lanterns that light up when you reach them, crates to push, and a HUD.
At the end you test it without a window and package it.

**Rust only.** The tutorial is written in Rust. The engine's C and C++ API
covers the same features ([C and C++](c-cpp.md)), but this walkthrough has
no C++ version yet.

Every piece of code below is pulled from the finished game,
[`examples/tutorial_3d`](../../examples/tutorial_3d)
in the engine's repository, which `cargo build --workspace --examples` compiles and
[`tests/tutorial_3d.rs`](../../tests/tutorial_3d.rs)
walks. As in the [2D tutorial](tutorial-2d.md), each step is one
[plugin](systems.md#plugins) and only adds code, so the game builds and runs
after every step. Doing the 2D one first helps, but isn't needed.

## Step 0: a new project

```sh
cargo install ponko_cli
ponko new lantern_yard --3d
cd lantern_yard
cargo run
```

A window opens with a spinning cube, a pillar and a ball. This tutorial
needs Ponko 0.2. For the engine's `main` branch instead, add
`--git https://github.com/ponkoengine/ponko` to `ponko new`.

The game uses 3D physics, which the template has already turned on in
`Cargo.toml`: `features = ["3d", "physics3d"]`.

**The yard.** Copy
[`assets/tutorial_3d/yard.glb`](../../assets/tutorial_3d)
from the engine's repository into your project's `assets/tutorial_3d/`. It is
a small glTF scene made for this tutorial (under the engine's license, MIT
or Apache-2.0): ground, walls, a platform with a ramp, stairs up to a ledge
and a pillar, in three materials. Any glTF file works the same way; Blender
and most 3D editors export them. Without a clone of the repository, from the
project's folder:

```sh
mkdir -p assets/tutorial_3d
curl -L -o assets/tutorial_3d/yard.glb https://raw.githubusercontent.com/ponkoengine/ponko/main/assets/tutorial_3d/yard.glb
```

**The walker.** Step 2 needs a character too: the hero of
[Shard Grove](shard-grove.md), a model by
[Quaternius](https://quaternius.com) that is free to use for anything (CC0),
with the clips `idle` and `walk`:

```sh
mkdir -p assets/shard_grove
curl -L -o assets/shard_grove/warden.glb https://raw.githubusercontent.com/ponkoengine/ponko/main/assets/shard_grove/warden.glb
```

**Start from a clean project.** The template's own game isn't used here.
Delete its level, its numbers and the tests about its cube (step 6 writes
new ones):

```sh
rm -r assets/levels assets/settings.json tests/game.rs
```

Coding agents read `AGENTS.md`: take the lines about the level and
`settings.json` out of it too. Then empty `src/lib.rs` and start it with:

```rust
{{#include ../../examples/tutorial_3d/game.rs:use_yard}}
```

The three lines are the whole import map of the game. `ponko::prelude`
holds what every game needs, among it `Model` (the component that draws a
mesh), the math types, keys and gamepads, and the UI; `ponko::d3` holds the 3D names that have a 2D twin:
`Transform`, `RigidBody`, `Collider`, `Character`, `PointLight`; and the
mesh and material types live in `ponko::render` (`Mesh`, `MeshData`,
`MaterialDesc`). The same lines are at the top of
`examples/tutorial_3d/game.rs`.

## Step 1: a glTF scene

The game, as it will look at the end. Add it with only `.plugin(Yard)` for
now, and each other line at its step:

```rust
{{#include ../../examples/tutorial_3d/game.rs:game}}
```

As in the template, `game() -> Game`: a game ready to `run()`. The title and the
window are in the [project file](project.md), your `assets/project.json`
(`ponko::project!()`); take the template's `"start"` and `"physics"` out of it,
as the plugins hold the rest. `src/main.rs` stays
as the template wrote it, and the tests in [step 6](#step-6-test-it) add
their settings to the same `game()`.

The yard:

```rust
{{#include ../../examples/tutorial_3d/game.rs:yard}}
```

- **`ctx.gfx.load_mesh`** loads the file's meshes and materials into one
  `Mesh`, drawn wherever an entity with a `Model` of it stands
  ([Meshes and materials](3d-models.md#meshes-and-materials)).
- **To make it solid**, `ctx.load_collision_mesh` makes a collision mesh of
  the same file's triangles. The entity gets a `Collider` of that mesh, so
  what you walk on is exactly what you see
  ([3D physics](physics3d.md#bodies-colliders-and-terrain)). A triangle mesh
  suits level geometry that never moves.
- **A collider brings what it needs.** A `Collider` requires a
  `RigidBody`, fixed unless the spawn gives another, and a body requires a
  `Transform` (here the origin) and a `Velocity`: the entity gets them with
  the collider ([Required components](ecs.md#required-components)). Name
  them only where they differ.
- **`.physics3d(vec3(0.0, -9.81, 0.0))`** turns 3D physics on, in meters,
  with +Y up. The game then ticks 50 times a second, the physics' rate.
- **The sun**: `sun_direction` is which way the light travels; a low sun
  gives long shadows ([Light and shadows](3d-light.md#light-and-shadows)).
- **`land_color`** is what lies past the walls, up to the horizon. In the
  color of the grass, the yard stands in a wide meadow. The
  camera looks at the yard from above until step 2 moves it.

`cargo run` shows the yard in the evening sun.

## Step 2: a character controller and a camera

Named actions first, as in 2D ([Named input actions](actions.md)): a 2D
`move` axis for WASD, the arrow keys, the left stick and the d-pad (`move2d`
binds them all), a `turn` axis for Q, E and the right stick, and `jump`.

```rust
{{#include ../../examples/tutorial_3d/game.rs:bindings}}
```

Then the walker:

```rust
{{#include ../../examples/tutorial_3d/game.rs:walker}}
```

- **`Character`** is the engine's character controller: an upright capsule
  that walks at its `velocity`, slides along walls, climbs slopes and steps,
  stays on the ground going down, falls by gravity and pushes things. Its
  transform is at its **feet**. After each physics step, `grounded` says
  whether it stands on something
  ([A walking character](physics3d.md#a-walking-character)).
- Its look is a glTF character. `load_character` reads the model, its
  skeleton and its clips; spawned, it plays `idle`. `control` says every
  frame which clip to see, and a change fades in
  ([A character and its clips](3d-animation.md#a-character-and-its-clips)).
- **The camera** is a `ThirdPersonCamera` rig kept as a resource, and the
  walker has a `CameraTarget`: every frame the engine puts the camera
  behind and above the walker, looking at its head, and brings it in front
  of any wall between them ([Camera rigs](3d-camera.md#camera-rigs)). There is no
  camera system.
- `control` is a frame system: it turns the rig by the `turn` axis, walks
  relative to the camera (the rig's `walk_direction` makes the way on the
  ground from the stick), and jumps only from the ground. The physics owns
  the position; the rotation is ours to set, and `turn_towards` turns the
  walker's front to where it walks, a little each frame
  ([Which way is forward](3d.md#which-way-is-forward)).

Add `.plugin(Walker)`. Walk up the ramp onto the platform and up the stairs;
the walls and the pillar stop you.

## Step 3: lights

Lanterns: an iron post and a glass ball with a **point light** in it,
dark until lit.

```rust
{{#include ../../examples/tutorial_3d/game.rs:lanterns}}
```

- A `PointLight` on an entity with a `Transform` shines in every direction,
  up to its `range` ([Point and spot lights](3d-light.md#point-and-spot-lights)).
  Here it starts at intensity 0.
- The glass has two meshes from the same `MeshData`, one with a dull
  material and one with an `emissive` color, which shines without any light
  on it. `set_lit` swaps the `Model` and turns the light up or down.
- The post is one line: `ctx.gfx.shape` gives a `Model` of a simple shape in
  one color.

Add `.plugin(Lanterns)`. The lanterns stand dark around the yard; the next
step lights them.

## Step 4: physics

Crates that fall and can be pushed, and a **sensor** around each lantern
that lights it when the walker steps in:

```rust
{{#include ../../examples/tutorial_3d/game.rs:bodies}}
```

- A dynamic `RigidBody` with a box `Collider` falls, stacks and tumbles.
  The body brings a `Velocity` component, which lets you read or set its
  speed. The walker pushes
  crates as it walks into them (light ones: `density` is in kg/m³).
- `.sensor()` makes a collider that reports overlaps and blocks nothing.
  Inserted alone, it makes the post a fixed body.
  The walker sets off sensors.
- `light_touched_lanterns` runs after the physics step (`sim_system`) and
  lights each lantern the walker began to touch: `ctx.touched_by::<Lantern>`
  asks for exactly those ([Collisions](physics.md#collisions)).
- This plugin's setup finds the lanterns with a query, so it is added after
  `Lanterns`, whose setup spawns them: plugins set up in the order they
  were added.

Add `.plugin(Bodies)`, walk into a lantern and it lights up; walk into the
crates and they topple.

## Step 5: UI

A counter in the corner and a panel when every lantern is lit, with the
[retained UI](ui.md). Its names (`Ui`, `UiEvent`, `UiLayout`) come with the
prelude, so the plugin is all you add:

```rust
{{#include ../../examples/tutorial_3d/game.rs:hud}}
```

- The counter is a label on a **HUD**, shown at setup with `show_hud`: it
  is always drawn, under every screen, takes no input and Escape never
  closes it ([HUDs](ui.md#huds)). The panel is a second root, pushed on top
  with `push_modal` as a **modal** screen (it dims what is below and takes
  all input) when the last lantern is lit. It opens with "Play again" focused
  (`.focused()`), so Enter presses it.
- `hud` sets the counter's text every frame from the lanterns themselves,
  so it can't drift from the game.
- "Play again" (or Escape, which closes the top screen and sends
  `ScreenPopped`) puts the lanterns out and the walker back at the start:
  setting a character's transform moves it there.
- Nodes have names (`hud.count`, `hud.again`) that tests and tools find
  them by.

Add `.plugin(Hud)`. Light every lantern to see the panel.

## Step 6: test it

Like the 2D game, this one runs without a window or GPU in `cargo test`
([Headless runs and testing](headless.md)): `headless_frames(true)` runs the
frame systems and the UI, and an [input scenario](actions.md#input-scenarios)
holds keys and clicks buttons on given ticks. Make a new `tests/game.rs`
with tests like these; it starts with `use lantern_yard::*;` and:

```rust
{{#include ../../tests/tutorial_3d.rs:uses}}
```

Walking and colliding:

```rust
{{#include ../../tests/tutorial_3d.rs:walk}}
```

The whole round, with the walker moved from lantern to lantern by a small
system of the test's own, and the panel's button clicked by name:

```rust
{{#include ../../tests/tutorial_3d.rs:all_lit}}
```

[`tests/tutorial_3d.rs`](../../tests/tutorial_3d.rs)
also turns, walks up the ramp and lets the crates fall.

## Step 7: package it

The title and `"id"` in `assets/project.json` name the app: give it a
reverse-DNS id you own, such as `com.example.lantern-yard`.

```sh
ponko package          # for this computer, in target/package/
ponko run --web        # play it in your browser
ponko package --web    # a folder for any static web host
```

`ponko package` builds a release with the yard and the license notices,
packs it for this computer and starts the packaged copy once, headless, to
check that it runs ([Packaging any game](packaging.md#packaging-any-game-ponko-package)).
`ponko run --web` fetches what a web build needs the first time; browsers draw
the game with WebGPU or WebGL2 ([Web builds](web.md)).

## The yard from Blender

The yard here is plain geometry: `load_mesh` draws the file and
`load_collision_mesh` makes it solid, and the lanterns and crates are
placed in code. A level made in Blender can carry all of that itself:
give its objects custom properties (`ponko:collider` = `trimesh` on the
walls, `ponko:spawn` = `player` on an empty where the walker starts,
`ponko:prefab` = a lantern prefab on each lantern's empty, your own
components by name) and spawn the exported file as a prefab:

```rust
# use ponko::prelude::*;
# fn yard(ctx: &mut Ctx) -> Result<(), Error> {
let yard = ctx.spawn_prefab("levels/courtyard.gltf", vec3(0.0, 0.0, 0.0))?;
let start = ctx
    .world
    .query::<(&ponko::d3::Transform, &ponko::d3::SpawnPoint)>()
    .iter()
    .find(|(_, p)| p.name == "player")
    .map(|(t, _)| *t);
# let _ = (yard, start);
# Ok(()) }
```

Each object is then an entity with its model, collider and components,
and exporting again while the game runs updates the yard in place.
[From Blender to the game](blender.md) lists the properties and the
export settings.

## Where next

- [A small 3D adventure](small-adventure.md): two levels, an enemy, menus,
  sounds and a save, on one page.
- Shadows from the lanterns: `PointLight` has a `shadows` switch
  ([Shadows from point and spot lights](3d-light.md#shadows-from-point-and-spot-lights)).
- Sound in 3D: a lantern that hums where it stands
  ([Sound in 3D](audio.md#sound-in-3d)).
- More about the walker's clips:
  [Skinned meshes](3d-animation.md#skinned-meshes) and [animation state machines](3d-animation.md#animation-state-machines).
- Save which lanterns are lit with `ctx.storage`, as the
  [2D tutorial](tutorial-2d.md#step-5-saving) does.
