# A game of building

<!-- Maturity: not a feature. It puts parts together that have pages of their own, each with its level. -->

City builders, transport companies, parks, colonies: the player looks at a map
from above, draws and places things on it, reads tables, and lets time run
faster. All parts of such a game are in the engine. This page says which ones
belong together, in the order you need them, and where one can lose an hour.

![Three towns on an island, joined by roads and a bridge, with buses, a tool bar and a window](images/builder.jpg)

The code comes from the example [`builder`](https://github.com/ponkoengine/ponko/blob/main/examples/builder.rs):
three towns, roads drawn with the mouse, a bus line, a table, undo, saving and
loading.

```sh
cargo run --example builder --features 3d
```

| The game needs | The engine has |
|---|---|
| a camera from the street to the whole map | [`MapCamera`](camera-ui.md) and its `ground_under(mouse)` |
| ground that gives way to a road | [`LargeTerrain`](terrain.md#large-terrain) and `refresh_region` |
| roads, rails, walls, fences | [`RoadNetwork`](roads.md) |
| a forest of 10,000 trees | [instance batches](3d-crowds.md#gpu-driven-instances) with a cell for each square of the map |
| water, sky, day and night | [`Water`](water.md), `SkyKit`, `DayNight` |
| a preview that follows the mouse | [`update_mesh`](3d-models.md#change-a-mesh-made-in-code) and a material that is [in front](3d-models.md#change-a-mesh-made-in-code) |
| a price beside it, names over towns | [`pin_to`, `pin_each`, `at_edges`](ui.md#names-and-bars-over-things) |
| windows, tables, charts | [`ui.desk()`, `window`, `table`, `line_chart`](ui-widgets.md#floating-windows) |
| vehicles that take part in no physics | one system and `SmoothMotion` |
| 1x, 4x, 16x with the same result | [`ctx.time.set_speed`](sim-clock.md), `ctx.random().stream(n)` |
| a big world in a file | [`save_world`](storage.md), `SaveFormat::Binary` |
| a vehicle added by a file, or by a mod | [`ctx.assets.files_under`](data-files.md#a-file-for-each-thing) |

## Two halves

Keep the rules apart from the picture, from the first day on. The **rules** are
components, resources and [simulation systems](systems.md): towns, buses, money,
the road network. They know no camera, no mesh and no window. The **picture**
follows them once a frame.

You get four things for it: a test plays half a year in seconds, sixteen times
the speed gives the same result as once, a loaded game needs no code of its own
to be drawn, and neither does an undo.

This is all that a save of the example holds, together with the roads:

```rust
{{#include ../../examples/builder.rs:state}}
```

## The ground

Write the ground as a function from a place to a height, before anything was
built. Everything asks it: the terrain, the roads, the camera, the houses.

```rust
{{#include ../../examples/builder.rs:ground}}
```

The terrain asks that function first and then the roads:

```rust
{{#include ../../examples/builder.rs:terrain}}
```

When the player builds, only the tiles over the change are built again. Trees
stand in squares, one instance cell each, and a square is planted anew when the
ground in it changes: `roads.beside(at)` keeps them off the road.

```rust
{{#include ../../examples/builder.rs:follow}}
```

## The camera

`MapCamera` moves with WASD, the arrow keys, the middle mouse button, the wheel
and two fingers, and turns with Q and E. `with_ground` keeps it above the hills,
and lets `ground_under` find the place under the mouse on them:

```rust
{{#include ../../examples/builder.rs:camera}}
```

## Drawing on the map

The preview is one mesh that is changed in every frame, with a material that
shows through trees and houses:

```rust
{{#include ../../examples/builder.rs:preview}}
```

The tool plans the road anew in every frame and builds it on a click.
[Roads and rails](roads.md) has the details; for houses it is the same with a
place and a turn.

```rust
{{#include ../../examples/builder.rs:tool}}
```

**Undo** takes back what the player built, and what it cost. Not the whole world
as it was: the buses have driven on since, and a copy of thousands of them for
every click is slow.

## Things that move

Vehicles on a road need no physics. One system moves all of them, and
`SmoothMotion` draws them between two ticks, so they glide at any frame rate:

```rust
{{#include ../../examples/builder.rs:drive}}
```

Go through them in an order of your own, here the number each was bought with,
whenever one can take something from another: a place in the queue, the people at
a stop. The order in which the world keeps them is another after a load.

## Bars, windows and tables

```rust
{{#include ../../examples/builder.rs:screens}}
```

A table keeps no texts: give it a length, and fill the cells that are in sight.
[Tables](ui-widgets.md) sort, select and scroll by themselves.

## Speed

`ctx.time.set_speed(16.0)` runs sixteen times as many ticks in a frame, each as
long as ever, so the result is the same at any speed; 0 is a pause in which the
player still builds. Take chance from `ctx.random().stream(n)`, one stream for
each system, and count time in ticks.

## Saves

`save_world` writes the world while the game goes on. For a big
one, choose the smaller and quicker format in setup:

```rust
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {
ctx.storage.set_save_format(ponko::reflect::SaveFormat::Binary);
# }
# let _ = setup;
```

The ground isn't in the save: it follows from the function and the roads. A
resource of your own is, with `#[derive(Resource, Serialize, Deserialize)]`.
Mark what only the picture needs: an entity with `NotSaved`, a resource with
`#[resource(no_reflect)]`.

## Data files and mods

Give every vehicle, house and good a file of its own, and
[a mod can add one](data-files.md#a-file-for-each-thing). Prices and kinds of
road can come from a file too: a `RoadKind` is plain data.

## Test the rules

```rust
{{#include ../../examples/builder.rs:tests}}
```

## Where an hour goes

- **Buttons do nothing.** They are on a HUD: what `show_hud` shows takes no
  clicks. A tool bar belongs on `ui.desk()`.
- **The map takes no clicks.** A panel that fills the screen lies over it. Give
  it `.pointer_events(false)`; its buttons still work.
- **A name over a town never shows.** A pinned label goes 40 units from the
  camera unless you tell it otherwise with `.max_distance(3000.0)`.
- **A small map takes no clicks.** An image doesn't. Put it on a button, and
  work out the place from the mouse and `ui.rect(button)`.
- **Drawing a road gets slower and slower.** A mesh is made in every frame and
  none is freed. Change one with `update_mesh`.
- **The sea has a straight line in it.** The terrain ends there, and with it the
  bottom that is seen through the water. Let the sea bed go on: a dull plane just
  below the lowest ground, as wide as the water.
- **The result is another after a load.** Something goes by the order in which
  the world keeps its entities. Sort by a number of your own.
