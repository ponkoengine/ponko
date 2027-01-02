# Troubleshooting

<!-- Maturity: not a feature. The first problems people hit and their fixes;
     the features involved carry their own levels. -->

The problems people run into first, with the message you see and what to do.
For an error your own game reports while it runs, read [When something
fails](errors.md). If your problem is not here, [open an
issue](https://github.com/ponkoengine/ponko/issues) with the full message and
your operating system and GPU.

## I spawned it and I can't see it

Ask the game. With the [inspector](inspector.md) open, select the entity in the
list: if it isn't on the screen, the lines under its name say why, with a button
where one helps (**Go there**, **Bring it here**, **Show it**). In code and in
tests, also without a window:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, crab: Entity) {
println!("{}", ctx.why_not_visible(crab));
# }
```

```text
it is 3,200 units left of what the camera shows: it is at -3,216, 300, and the camera shows 0, 0 to 800, 600
```

In the [developer console](cookbook/menus.md#add-a-developer-console) it is `why
Crab` or `why 1234`, and for tools `entity.why_not_visible` on the [control
endpoint](control.md). It lists every reason there is:

| It says | What to do |
|---|---|
| it doesn't exist | Entities spawned with `commands` are there after the system that spawns them. |
| it, or its parent, is hidden or disabled | `ctx.world.set_hidden(e, false)`, `set_disabled(e, false)`. |
| nothing on it can be drawn | Give it a `Sprite` (2D) or a `Model` (3D). A texture in a component of your own isn't drawn by itself. |
| it has a `d3::Transform`, but a Sprite is placed by a `d2::Transform` | Both are called `Transform`: write `d2::Transform` or `d3::Transform`. |
| its transform isn't a number, or has a scale of 0 | Look for a division by 0. It may be the parent's. |
| its color is see-through | Its alpha is 0. |
| none of its particles lives now | The emitter has stopped, or its `rate` and `burst` are 0. |
| its mesh was freed, or its picture is 0 x 0 pixels | Keep it while something shows it; look at the `region` of the Sprite. |
| it is on a layer no camera shows | Its `RenderLayers` and a camera's `layers` have none in common. |
| nothing lights it | Give `ctx.scene3d.lighting` a sun or ambient light. |
| it is so far left, right, above, below or behind | Move it or the camera. |
| it is smaller than a pixel | Scale, zoom, or a level of detail that ends too early. |

If it says `visible`, something may lie over it: the answer names a sprite with a
higher `z` or a part of the interface over its middle. It can't know what a
shader of your own leaves out, or whether a wall stands before a 3D model.

## Linux: the build stops in `alsa-sys` or `libudev-sys`

On Linux, the engine's sound (the `audio` feature) needs the ALSA
development files, and its gamepads (the `gamepad` feature) need the udev
development files. Both features are on by default. Without the files,
`cargo build` stops in a build script with a message like this:

```text
The system library `alsa` required by crate `alsa-sys` was not found.
The file `alsa.pc` needs to be installed and the PKG_CONFIG_PATH environment variable must contain its parent directory.
```

or, for gamepads:

```text
The system library `libudev` required by crate `libudev-sys` was not found.
The file `libudev.pc` needs to be installed and the PKG_CONFIG_PATH environment variable must contain its parent directory.
```

Install the development packages:

| Distribution | Command |
|---|---|
| Debian, Ubuntu | `sudo apt-get install libasound2-dev libudev-dev` |
| Fedora | `sudo dnf install alsa-lib-devel`, plus the package that provides `libudev.pc` |

On other distributions, install the packages that provide `alsa.pc` and
`libudev.pc`; your package manager's file search finds them.

Both crates find the libraries through `pkg-config`. If the message says
**"The pkg-config command could not be found"**, install `pkg-config` first;
the message lists the command for the common package managers.

A project made with `ponko new --headless` turns the default features off
and needs neither package.

## "no compatible GPU found"

A game that opens a window needs a GPU driver with Vulkan (Linux), Direct3D
12 or Vulkan (Windows) or Metal (macOS). When none is found, the game stops
at start with:

```text
ponko: no compatible GPU found (...): install or update the graphics driver (Vulkan on Linux, Direct3D 12 or Vulkan on Windows, Metal on macOS), turn on GPU acceleration in a virtual machine, or on a machine without a GPU use `Game::run_headless`; `WGPU_BACKEND` (`vulkan`, `dx12`, `metal` or `gl`) picks the backend to try
```

The part in brackets is the graphics library's own reason. What to try:

- Install or update the graphics driver. On Linux, check that a Vulkan
  driver for your GPU is installed.
- In a virtual machine, turn on GPU acceleration in its settings.
- Pick another backend for one run: `WGPU_BACKEND=gl cargo run` (or
  `vulkan`, `dx12`, `metal`).
- On a machine with no GPU at all (a server, a CI runner), run the game
  headless: `Game::run_headless(ticks)` runs the simulation systems with no
  window and no GPU. A `ponko new` project does this with
  `HEADLESS=1 cargo run`. See [Headless runs and testing](headless.md).

If the game started and stopped later with "the GPU device was lost" or "the
GPU ran out of memory", see
[The GPU stops while the game runs](errors.md#the-gpu-stops-while-the-game-runs).

Two related messages come from the same start-up step:

- **"could not create a GPU surface (...): the window was refused a drawing
  surface"**: update the graphics driver; on Linux, check that a Wayland or
  X11 session is running.
- **"the GPU can't draw to this window: its surface offers no format this
  adapter can show"**: the only adapter is often a software fallback, such
  as a virtual machine's. Update the driver or try another `WGPU_BACKEND`.

`try_run` returns these as an `Error` of kind `ErrorKind::Unsupported`
instead of stopping, so a game can show them its own way
([Recoverable startup](getting-started.md#recoverable-startup)).

## The window opens but stays empty

An empty window shows the background color, a dark blue-gray unless you
called `ctx.gfx.clear(...)`. If nothing else appears, check these in order.

**The drawing runs only once.** Immediate drawing (`ctx.gfx.draw`,
`draw_rect`, `draw_text`) puts things on screen for one frame only: the
engine empties its list of draws after every frame. Draw from a frame
system (`.system(...)`), or from the closure `setup` returns, so it runs
every frame. A draw call in setup shows for the first frame at most. For
things that stay, spawn an entity with a `d2::Transform` and a `Sprite`:
the built-in `draw_sprites` system draws it every frame ([Drawing](drawing.md)).

**The drawing is in a simulation system.** A `sim_system` runs at the fixed
rate, 60 times a second by default, not once per frame. On a display faster
than that, some frames have no simulation tick, and what the system drew is
missing from them: it flickers. Draw from a frame system, and let the
simulation system change the world it reads.

**It is outside the view.** The default 2D camera puts world point `(0, 0)`
at the window's top-left corner, with y growing downward, one world unit to
one window pixel. Something at `(0, 0)` sits in the top-left corner, and
something at a negative x or y is outside the window. Put it at half the window
size to see it in the middle, or move the camera with
`ctx.camera.look_at(point)` ([Camera, text and UI](camera-ui.md)).

## Enemies don't move

Ask the agent: `agent.status()` of a `d3::NavAgent` says why it stands still.
The first two of these are also a warning in the log.

| `status()` | What to do |
|---|---|
| `NoNavMesh` | Bake a mesh with `NavMesh::bake_level` and insert it as a resource, in [`on_level`](scenes.md#when-a-level-begins): a save doesn't hold it, and `on_level` comes after a load too. |
| `NoRoute` | It isn't above the mesh: it stands beside the level, or the mesh was baked before the level was spawned. `DebugView::NavMesh` draws the mesh. With `stay_if_unreachable`, it can also be that nothing leads to its destination. |
| `AsNearAsPossible` | Nothing leads any nearer: a door is closed, a step is too high, or a passage is narrower than the `agent_radius` of the bake. |
| `InvalidSettings` | Its `radius` is larger than the one of the bake, or its `speed` is 0. |
| `Idle` | It has no `destination`. |

More in [3D navigation](navigation3d.md).

## Builds are slow, or the game is slow in a debug build

**The first build.** The first `cargo build` compiles the engine and all of
its dependencies. For a fresh `ponko new` 2D project that took 45.8 seconds
on an Apple M4 Max with the dependencies already downloaded
([Build times and download sizes](performance.md#build-times-and-download-sizes));
a machine with fewer cores takes longer. Later builds compile only your
crate: under half a second after a one-line change on the same machine.

**The game runs slowly in `cargo run`.** A plain debug build doesn't
optimize the engine. The templates' `Cargo.toml` builds the engine and the
other dependencies with full optimization and your code with light
optimization, and keeps debug checks in your code. A project you made by
hand doesn't have this: copy the profile from [The fast debug
profile](getting-started.md#the-fast-debug-profile). For anything with many
entities, and for every measurement, use `cargo run --release`.

**`Blocking waiting for file lock on build directory`.** Projects made with
`ponko new` share one folder for what cargo compiles, so one waits while
another is being built, or while an editor's code checker works on it. How to
turn that off, and how to empty the folder when it has grown: [One built
engine for all projects](performance.md#one-built-engine-for-all-projects).

**The game hangs for a moment now and then.** In a debug build it says why in
the terminal: `slow frame 4812: 43 ms`, and the file, the system or the shader
that took the time. See [When the game hangs for a
moment](profiling.md#when-the-game-hangs-for-a-moment).

**Rebuilds after a change are slow.** Most of a rebuild after a small change
is compiling your crate and linking. The templates' `.cargo/config.toml` has
faster linkers to switch on for Linux on ARM, older Rust and Windows
([The fast debug profile](getting-started.md#the-fast-debug-profile)).
`cargo build --timings` writes a report of what each crate cost
([Where a clean build goes](performance.md#where-a-clean-build-goes)).
