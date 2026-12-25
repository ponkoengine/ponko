# The inspector: look inside a running game

> **Maturity: [tested](maturity.md).** Game: none. Tests: the inspector's unit
> tests. Platforms: Linux, macOS and Windows,
> headless (the workspace tests in the list of checks). Graphics: not
> involved. Missing: a recorded run of the overlay in a window.

Press the backquote key (`` ` ``, left of 1) in a debug build and a panel
opens on the right of the window. It shows the game as it runs:

- **Sim controls**: pause, step one tick, and the simulation speed
  (drag the `1.00×` box). **Undo** takes back what was changed in the panel,
  or by an agent. The slider [goes back in time](rewind.md): let go of it
  where the game should run on. The tick, frame rate and entity count are below,
  and a graph of the last 240 frame times (the line marks 60 fps; red bars
  are slow frames).
- **The selected entity**: each component it has. Reflected components are
  editable in place: drag numbers, tick booleans, type text (applied when
  you press Enter or click away). An unsigned number stops at 0. An empty
  optional field and an empty list take a typed value (`3`, `gate`,
  `{"x": 1}`). A list gets an item with **+ item** and loses one with **×**;
  a short list of numbers has both in the right-click menu of its numbers.
  **Remove** takes a component off, **Add component** puts one on with its
  default values, **Despawn** removes the entity, **Look at** moves the camera
  to it. A yellow ring marks it in the world.
- **Hierarchy**: every entity under what it hangs off: the entity it is
  [attached](attachments.md) to, the prefab it is a part of (◊ marks a prefab
  instance), or the skeleton it is on. The two checkboxes of a row show or
  hide it, and enable or disable it, each with what hangs off it
  (see [Hidden and disabled](hierarchy.md#hidden-and-disabled)).
- **Entities**: every entity, with its components. Pick a component under
  **With** to list only entities that have it. Click a row to select it, or
  press **Pick** and then click a unit in the world.
- **Why don't they touch?**, with two entities selected: what keeps their
  colliders apart, in words ([`why_no_contact`](physics.md#why-dont-they-touch)).
- **Why it can't be seen**: an entity that isn't on the screen says so under its
  name, with every reason and a button where one helps (**Go there**, **Bring it
  here**, **Show it**; [the list](troubleshooting.md#i-spawned-it-and-i-cant-see-it)).
- **Resources**: reflected resources, editable the same way.
- **Systems**: each system's average time per frame, slowest bars longest.
  Sim systems are marked `(sim)`.
- **GPU passes** (windowed games): each pass's GPU time from the latest timed
  frame. A pass that ran but couldn't be timed (a pass with nothing to do, or
  a backend that writes no timestamps for it) says "not timed" instead of
  0 ms; see [which passes can be timed](performance.md#which-passes-can-be-timed).
- **Collision layers** (with physics): a checkbox for every pair of the game's
  [layers](physics.md#collision-layers). A tick acts on the running game at
  once; **Copy as code** gives the table to paste into the game.
- **Debug drawing**: [debug drawing](debug-draw.md) on or off with how
  much it shows, each built-in view (colliders, navmesh, bounds, lights,
  hierarchy), how far the colliders view draws mesh triangles, and every
  toggle the game and its plugins added with `Game::debug_toggle`, each a
  checkbox. Open by default when the game has toggles.

Only [reflected](reflection.md) components and resources can be read and
edited; others show up by name, marked *not reflected*. The same reflection
is what agents and save files use, so one `reflect` call covers all three.

## Look around while it is paused

To try it: `cargo run --example inspector`, press `` ` ``, then **Pause**.

While the game is paused the mouse in the world belongs to the inspector:

| Do | To |
|---|---|
| Click | Select what is under the mouse: in 2D the top sprite or the nearest entity, in 3D the nearest mesh |
| Shift+click or Ctrl+click (⌘-click) | Add it to the selection, or take it out |
| Right or middle drag, wheel (2D) | Pan and zoom the camera |
| Right drag, with W A S D Q E (3D) | Look around and fly (Shift: faster) |
| Middle drag, wheel (3D) | Pan, and move forward or back |

What you change here is the running game, and it is gone when the game ends.
Levels are made in [the editor](new-editor.md); an agent can build and save
one in the running game through the
[control endpoint](control.md#editing-from-an-agent).

Undoing a despawn brings the entity back as a new entity: handles never
come back to life. Undo keeps finding it under its new id, and the
entities despawned with it (its attachments and prefab parts) point at the
new one, but other components that pointed at it still point at nothing.

## Turning it on and off

The inspector is on by default in debug builds and off in release builds, and
`ponko package` leaves its code out of what players download
([below](#leaving-it-out-of-the-download)). To ship it in a release build for
playtesters, turn it on and package with `ponko package --features dev`:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/reflect.rs:inspector}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:inspector}}
```

</div>
</div>

The environment variable `PONKO_INSPECTOR` overrides the game's choice:
`1` turns it on, `0` turns it off, and `open` turns it on and opens it at
start.

While the inspector is closed it costs nothing: egui doesn't run and no
input goes to it. While it's open, clicks, keys and the mouse wheel over
the panel stay in the panel, and `ctx.ui.wants_pointer()` is `true` there,
so a game that checks it doesn't also act on clicks in the panel. The
panel isn't in screenshots taken with `ctx.gfx.save_screenshot` or by agents.

### Leaving it out of the download

The overlay is built with [egui](https://github.com/emilk/egui), behind the
engine's `inspector` cargo feature, and is 2.5 MB of a small game's web build
([the sizes](performance.md#download-sizes)). The templates and starter kits
have it as a feature of the game, `dev`, that is on by default:

```toml
[features]
default = ["dev"]
dev = ["ponko/inspector"]

[dependencies]
ponko = { version = "0.2", default-features = false, features = ["window", "audio", "gamepad", "image-jpeg", "clips"] }
```

`cargo run`, the editor and `ponko run` build with it. `ponko package` leaves
out a default feature called `dev`, and says so, unless `--features` names it.
Put your own tools for development there too (`#[cfg(feature = "dev")]`). A
project made before this has the engine's default features and ships the
inspector; give its `Cargo.toml` the lines above.

C and C++ games get the inspector from `ponko_ffi`'s `inspector` feature,
also on by default.
