# Shard Grove: a 3D game, start to finish

> **Maturity: [tested](maturity.md).** Game: Shard Grove itself, played
> headless. Tests: `tests/shard_grove.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks), its
> package, played from an unrelated folder headless and in a window
> (`package-smoke`), and its web build, played in headless Chromium on WebGPU
> and WebGL2 on a Mac's GPU (`web-examples`). Graphics: not involved. Missing:
> a frame-time baseline for the `baseline` and `webgl2` tiers and a browser
> (the `desktop` tier is recorded on Windows and macOS), and the game opened
> in a visible WebGPU browser and played in a window on each OS (#454).

[`examples/shard_grove`](../../examples/shard_grove)
is the engine's 3D reference game. The other 3D examples each show one
system; Shard Grove puts them together in one small third-person game: a
glTF level that is drawn, solid and walkable for the enemies, skinned glTF
characters whose clips are states of an animation state machine, a character
controller, enemies on a navigation mesh, positional sound, a sun with
shadows and point lights, menus and a HUD, a UI panel in the world, quality
presets, and saves. It packages with `ponko package` and builds for the web.

![Shard Grove: the hooded warden walks past a crawler in the walled grove](images/shard-grove.jpg)

You guide a warden through a walled grove. Six shards are hidden in its
corners, on a platform and behind broken walls; crawlers patrol the grove and
chase you when you come close. Their touch costs a heart (three and the run
is lost); a pulse stuns every crawler around you for a few seconds. The two
shrines save the game when you walk up to them. Once every shard is found,
the gate in the north wall opens: walk through it to win.

```sh
cargo run --release --example shard_grove --features navmesh,physics3d
cargo test --test shard_grove --features navmesh,physics3d   # 19 headless tests
```

| Action | Keyboard | Gamepad |
|---|---|---|
| Move (relative to the view) | WASD, arrow keys | left stick |
| Turn the view | Q / E | right stick |
| Jump | Space | South |
| Pulse | F, Left Shift | West |
| Pause | Esc, P | Start |
| Menus | mouse, or Tab / arrows and Enter; Esc goes back | |

## How the code is laid out

`main.rs` only opens the window. Everything else is in `game.rs`, as five
plugins gathered by `ShardGrove`, so the tests build the same game without a
window:

1. `Controls`: the actions by name, and the keys, buttons and on-screen
   controls bound to them.
2. `Rules`: one sim system is the whole game (moving the warden, the pulse,
   hits, shards, shrines, the gate, the menus' effects). A second moves the
   crawlers on the navigation mesh while the game is played. They read only
   the actions, the menus' `Menu` events and the world, so a test plays with
   the same input.
3. `Presentation`: the camera behind the warden, the shards' spin, the
   gate's glow, the crawlers' hum. None of it changes the game.
4. `Screens`: the title, pause, settings and end menus and the HUD, built
   once with the [retained UI](ui.md) and shown as the game's `Screen`
   resource says, and the sign over the gate.
5. `Ambience`: the wind and the music, looping on their own mixer bus.

This is the layout of [Ember Hop](ember-hop.md), the 2D reference game; the
3D parts are below.

## One glTF file: drawn, solid, walkable

The level is one glTF file (`assets/shard_grove/grove.glb`). It is drawn
with `load_mesh`, made solid with `load_collision_mesh` (the warden walks on
exactly what you see), and its triangles, read on the CPU with
`load_mesh_data`, are baked into the crawlers' navigation mesh
([3D navigation](navigation3d.md)):

```rust
{{#include ../../examples/shard_grove/game.rs:level}}
```

The bake uses the crawlers' size (0.45 m radius, 1.8 m tall); the platform's
ramp is gentle enough to walk up, the walls and pillars are holes in the
mesh. The tests ask the mesh for a path from the start to every shard, both
shrines and the gate, so a level edit that walls something off fails a test.

## Characters and their state machines

The warden and the crawler are skinned glTF characters. A crawler has three
clips and needs no more than `load_character` and one `play` per tick with
what it should look like
([A character and its clips](3d.md#a-character-and-its-clips)). The warden
shows the longer way, for a hero whose moves lead into each other:
`load_mesh` draws it, `load_skeleton` gives it a skeleton to pose, and
`load_clip` reads its clips. They are the states of an `AnimationGraph`
([Animation state machines](3d.md#animation-state-machines)); the rules only set its
parameters, and the transitions pick the clip:

```rust
{{#include ../../examples/shard_grove/game.rs:warden_graph}}
```

The warden gets an `Animator` with the graph and a clone of the skeleton;
the engine advances all animators in the frame's animation step. A glTF file's skeleton holds every node of the
file: the warden's 86 joints are its armature's bones and the nodes of its
four meshes. The warden plays its pulse clip at twice its speed
(`AnimationState::speed`), so the gesture is as quick as the pulse.

## The warden and the crawlers

The warden is a [`Character`](physics3d.md) controller: the rules set its
velocity from the stick, turned by the view's yaw so that "forward" is
where the camera looks, and the physics step moves it along the walls and up
the ramp. The camera follows from behind and above: a
[`ThirdPersonCamera`](3d.md#camera-rigs) kept as a resource, with a
`CameraTarget` on the warden, so the engine moves it every frame and brings
it in front of the walls between it and the warden; the game only sets its
`yaw` to the view's. On the title, with no warden, an `OrbitCamera` circles
the grove.

The crawlers are `NavAgent`s. Each walks between two points of its route
until the warden comes within 8 m, then chases (re-planning only when the
warden has moved half a metre), and gives up beyond 12 m. A stunned crawler
stops. On every menu the rules hold the 3D physics step with
`ctx.physics3d.set_paused`, so the warden stays where it is and keeps its
velocity for when play resumes
([Pausing only 3D physics](sim-clock.md#pausing-only-3d-physics)). The
navigation step runs only while the game is played, so the crawlers hold
still on the pause menu too:

```rust
{{#include ../../examples/shard_grove/game.rs:crawlers}}
```

## Sound and light

Each crawler carries an `AudioSource`, a looping hum that is loud close by
and silent 14 m away ([Audio](audio.md)); the listener follows the camera.
Shards, the pulse, hits, shrines and the gate play where they happen with
`play_at`. The wind and the music loop on an `ambience` bus; the volume
setting turns both buses.

A low sun casts shadows over the grove; each shard and shrine has a point
light (the shrines' cast shadows where the preset allows), and the gate
lights up when it opens.

## Menus, the HUD and a sign in the world

The menus are retained UI screens, one per `Screen`; a late system keeps the
screen stack, the HUD and the texts in step with the game, so the rules
never touch the UI. Escape on a menu pops it, which the game reads as
"back" (or "resume"). The sign over the gate is a `UiPanel`: retained UI
drawn into a texture on a quad in the world
([UI on surfaces in the world](ui.md#ui-on-surfaces-in-the-world)),
counting the shards and saying when the gate is open.

## Quality presets and settings

The settings menu cycles through the four `GraphicsQuality` presets
([Graphics quality](3d.md#graphics-quality)) and the volume, and keeps both in
`settings.json`. Until the player picks a preset, the game asks for the one
recommended for the GPU, `Low` on the web:

```rust
{{#include ../../examples/shard_grove/game.rs:settings}}
```

## Saves

Walking up to a shrine writes the run (the shards found, the hearts left,
the time and the shrine) to `save.json` in `ctx.storage`
([Saves and settings](storage.md)). "Continue" reads it and starts the run
beside that shrine. A file that can't be read, or holds a run that can't be
(a seventh shard, a shrine that doesn't exist), is set aside as
`save.json.bad` and the title says so. Winning deletes the save and records
the best time and the wins in `records.json`.

## Tests without a window

`tests/shard_grove.rs` includes the game's module and plays it with a script
that uses the controls and picks menu entries (`Menu` events) before the
rules run:

```rust
{{#include ../../tests/shard_grove.rs:script}}
```

The tests check the level's paths, the characters' joints and clips, walking
relative to the view, the state machines (with headless frames, so the
animators run), crawlers that chase and hurt, the pulse and its cooldown,
losing and trying again, the gate, saving and continuing, damaged saves, the
settings, pausing, the menus by keyboard, the sign, and the crawlers' hum.
The last one lets an autopilot play the whole game:

```rust
{{#include ../../examples/shard_grove/smoke.rs:autopilot}}
```

It follows paths on the crawlers' own navigation mesh, which the warden can
walk too, and pulses when a crawler comes close. A whole game takes it about
2,000 ticks (40 seconds of play).

## Packaging and the smoke test

The root `Cargo.toml` describes the package in
`[package.metadata.ponko.examples.shard_grove]`: its name, id, the
`assets/shard_grove` folder, the licenses, `CONTENT-NOTICES.txt` and a readme
for players. `ponko package --example shard_grove --features
navmesh,physics3d` builds it, runs its own smoke run and archives it.
`shard_grove --smoke headless|window [--report report.json]` plays the
walk-through: a new game, three shards, a shrine, a pause and back to the
title, "continue", the other shards, the gate, and back to the title. It
writes what it saw as JSON and exits with 0 only if it got to the end. The
list of checks (`package-smoke`) packages the game on Linux, macOS and
Windows and plays the package's walk-through from an unrelated folder with a
data folder of its own: headless, then in a window (a windowed check).

## The web build

```sh
web/build.sh --features navmesh,physics3d shard_grove && python3 -m http.server -d target/web/shard_grove 8000
```

builds it for the browser at the `Low` preset. The game publishes its state
on `<html data-smoke>` (ticks, frames, clicks, the warden's joints, the
screen, the focused menu button, the shards, the tally, the quality, the
storage), in the format of the `web/smoke` fixtures, and the
[web gallery](web.md#the-gallery-of-examples) lists it.

`?smoke=walkthrough` in the page's address makes the game play the
walk-through of `--smoke` by itself in the browser (a page can't quit, so it
stays on the title at the end and reports `finished`). The list of checks
plays the web build in headless Chromium on WebGPU and on WebGL2 (the
`web-examples` job, with the fixtures `shard_grove` and
`shard_grove_walkthrough` of `web/smoke/fixtures.json`):

```sh
node web/smoke/smoke.mjs --fixture shard_grove --chromium-mode new --backend webgl2 --require-gpu
node web/smoke/smoke.mjs --fixture shard_grove_walkthrough --chromium-mode new --backend webgpu --require-gpu
```

The first presses the menus' keys (title to a game, pause, resume, pause);
the second waits for the whole walk-through: three shards, a save at a
shrine, back to the title, "continue", the other shards, the gate, the end
screen and the title again.

## Performance baseline

`PONKO_BENCH=600` on the packaged game measures the title screen, the camera
circling the whole grove at the High preset in a 1280 x 720 window. The
recorded runs, with the hardware, the driver, the settings and the load of
the machine, are in `bench/shard_grove/<machine>/`:

| Machine | Backend | Frame (median of 3) | GPU | Spread |
|---|---|---|---|---|
| Windows 11, Ryzen 5 3600, Radeon RX Vega | DirectX 12 | 3.95 ms (253 fps) | 3.83 ms | 0.0% |
| Windows 11, Ryzen 5 3600, Radeon RX Vega | Vulkan | 3.75 ms (266 fps) | 3.60 ms | 1.3% |
| macOS 27, Apple M4 Max (integrated), 2560 x 1440 pixels | Metal | 5.38 ms (186 fps) | 5.37 ms | 5.1% |

The game is GPU-bound on both machines; screen-space reflections are the
slowest pass on the Radeon, the opaque pass and GTAO on the M4 Max. The Mac's
window is Retina, so it draws four times the pixels, and its runs were taken
while another program drew on the same GPU: the row is the median of the four
runs it left alone (of eight; [its README](../../bench/shard_grove/macos-m4max/README.md)
has all of them, and a forced `baseline` tier run at 821 fps). Still to be
measured: a machine whose own tier is `baseline` or `webgl2`, and a browser.

## Gap list

What the game found missing or awkward, and what is not covered yet:

| Gap | Status |
|---|---|
| 3D physics had no pause like the 2D `ctx.physics.set_paused`; the game held the warden's velocity at zero on menus. | Fixed by `ctx.physics3d.set_paused` (#452) |
| `NavAgent` had private fields, so it couldn't be built with `..Default::default()`; the game set fields on a default. | Fixed: its progress moved into `NavAgent::state`, so it builds with struct-update syntax (#453) |
| A frame-rate performance baseline per GPU tier (`PONKO_BENCH`) needs runs on real GPUs with a window. | Desktop tier recorded on Windows (DirectX 12 and Vulkan) and on macOS (Metal, Apple M4 Max) ([Performance baseline](#performance-baseline)); the other tiers need a person ([the sheet](../../scripts/checklists/shard-grove.md), #454) |
| Opened once in a WebGPU browser and in a window on each OS. | The web build is played headless in Chromium on WebGPU and WebGL2 by the list of checks (`web-examples`: its keys and the whole walk-through, [The web build](#the-web-build)). The packaged game's walk-through in a window is a step of `package-smoke` (windowed; passed on macOS, Metal, 3072 frames drawn). Opened in a visible Chromium-based browser on macOS (Chrome 152, Apple M4 Max) with `?smoke=walkthrough`: `ponko: drawing with WebGPU`, no fallback or error, the level, the characters and the sun's shadows drawn, the walk-through finished (6 shards, a save, a load, the win) and its records still there after a reload (agent run, 2026-12-09). Open: a person playing it by hand in a browser (with sound) and in a window on each OS ([the sheet](../../scripts/checklists/shard-grove.md), #454) |
| The list of checks packaged and played it on every OS, as it does Ember Hop. | Fixed: `package-smoke` packages it with `ponko package --example shard_grove` and plays the package from an unrelated folder, headless and in a window (#454); its headless tests also run in the test job on Linux, macOS and Windows |
| One level: level streaming isn't part of the game. | Open |
| Rust only; no C or C++ counterpart. | No native port planned yet |

## Assets and licenses

The characters, textures, sounds and music are made by people and
dedicated to the public domain under CC0 1.0: the warden and the crawler
are Quaternius' "Hooded Adventurer" and "Crab Enemy" with their animation
sets; the grove's PBR textures (base color, normal and ambient occlusion /
roughness / metalness maps) are from Poly Haven by Rob Tuytel, Dimitrios
Savva and Rico Cilliers; the sound effects are from Kenney's sound packs,
the wind by IgnasD and the music, "Forest Whisper Theme", by Cleyton
Kauffman. The grove's geometry was made for this game and is under the
repository's MIT or Apache-2.0 license, like the code.
`examples/shard_grove/CONTENT-NOTICES.txt` credits each file (pack, author,
link, license), the package carries the CC0 text as `CC0-1.0.txt`, and a
test checks that the list matches what the package ships.
