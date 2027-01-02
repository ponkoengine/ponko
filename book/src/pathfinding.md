# Pathfinding with flow fields

> **Maturity: [tested](maturity.md).** Game: none (the Legions showcase uses
> it). Tests: `tests/flow.rs`, `tests/nav_links2d.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not involved.
> Missing: a reference game that uses it.

When thousands of units head for the same place (a rally point, the
player, the nearest food), searching a path for each of them is wasteful.
A **flow field** does one search from the goal outward and stores, for
every cell of the map, which way to step. Each unit then just looks up the
cell it stands on: one array read, the same cost for 10 units as for a
million.

Two types do this:

- `NavGrid`: the map. A cost per cell: `1` is normal ground, up to `255` is
  slower (mud, shallow water), `NavGrid::WALL` (`0`) can't be entered.
- `FlowField`: the answer. `compute(&nav, &goals)` fills it; then
  `direction_at(pos)` gives a unit vector toward the nearest goal and
  `distance_at(pos)` how far away it is.

## The map

<div class="lang-pair">
<div>

```rust
let mut nav = ponko::flow::NavGrid::new(100, 80, 4.0); // 100 × 80 cells, 4 world units each
for y in 0..60 {
    nav.set_cost(40, y, ponko::flow::NavGrid::WALL);
}
for x in 50..70 {
    for y in 20..40 {
        nav.set_cost(x, y, 6); // mud: six times slower
    }
}
let mut flow = ponko::flow::FlowField::new();
flow.compute(&nav, &[vec2(390.0, 10.0)]); // or several goals: the nearest wins
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:flow_map}}

{{#include ../../examples/cpp/guide.cpp:flow_compute}}
```

</div>
</div>

`nav.origin` (C++: `set_origin`) moves the grid: it is where cell (0, 0)'s
top-left corner is in the world. `nav.cell_at(pos)`, `nav.center_of(cell)`
and `nav.walkable(pos)` convert between world points and cells. `nav.slide(from, to)` is
where a unit gets that wants to go from one point to another: along a wall
instead of into it. To fill a
whole map at once (from a tilemap, an image, a level file), write
`nav.costs_mut()` (C++: `nav.costs()`), one byte per cell, row by row.

A tile map is a grid already: `NavGrid::of_map(&map, origin, |tile| ..)` takes
its cells, with the cost you say for each tile. On hexagons and isometric maps
paths go from cell to cell of that shape, six ways on hexagons, and
`field.steps_at(pos)` says how many steps are left, for the
[range of a unit](tiles.md#isometric-maps-and-hexagons). (Rust only so far.)

A level with [physics](physics.md) has its walls already.
`NavGrid::bake_level` reads them, those of a tile map and of everything else
that is solid and stands still:

```rust
# use ponko::prelude::*;
# use ponko::flow::{FlowField, NavGrid};
# fn f(ctx: &mut Ctx, player: Vec2, slime: Vec2) {
let area = Rect::new(0.0, 0.0, 640.0, 416.0);
let nav = NavGrid::bake_level(ctx, area, 16.0, 6.0); // cells of 16, for somebody 6 wide each way
let mut to_player = FlowField::new();
to_player.compute(&nav, &[player]);
let way = to_player.direction_at(slime);
# let _ = way; }
```

Bake it when a level begins, in [`on_level`](scenes.md#when-a-level-begins), and
again after a door opened. (Rust
only so far. In 3D, [`NavMesh::bake_level`](navigation3d.md) does this.)

Paths move in 8 directions. Diagonal steps cost √2 times a straight one,
and never squeeze between two walls that touch at a corner. Slow ground
counts as longer: a unit walks around a mud pit when the way around is
shorter than wading through.

## Steering

`direction_at` only reads, so any number of threads can use one field at
once. Look it up from a parallel query:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/flow.rs:steer}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:flow_steer}}
```

</div>
</div>

In C++, `flow.view()` gives a `flow_view` whose `direction_at` is inline,
with no call into the engine per lookup. Take a new view after every
`compute`.

Moving a unit straight along the direction can clip a wall corner, so the
example moves with `nav.slide`.

## Agents that walk by themselves

For enemies and units in 2D you don't have to steer at all. Put the `NavGrid`
into the world and give each unit a `d2::NavAgent`: it walks to its
`destination`, around walls and around the others.

```rust
# use ponko::prelude::*;
# use ponko::flow::NavGrid;
# #[derive(Component)]
# struct Player;
fn enter(ctx: &mut Ctx) {
    let area = Rect::new(0.0, 0.0, 640.0, 416.0);
    let nav = NavGrid::bake_level(ctx, area, 16.0, 6.0);
    ctx.world.insert_resource(nav);
    let slime = d2::NavAgent { speed: 60.0, radius: 6.0, ..Default::default() };
    ctx.world.spawn((d2::Transform::at(vec2(500.0, 80.0)), slime));
}

/// A simulation system: all of them chase the player.
fn chase(ctx: &mut Ctx) {
    let mut players = ctx.world.query::<&d2::Transform>().filter::<With<Player>>();
    let Some(at) = players.iter().map(|t| t.position).next() else { return };
    ctx.world.query::<&mut d2::NavAgent>().for_each(|slime| slime.destination = Some(at));
}
```

Agents that go to the same cell share one flow field, so a hundred slimes cost
one search. `status()` says `Moving`, `Arrived`, `AsNearAsPossible` or `NoWay`,
and `velocity()` is for the walk animation. They are saved and rolled back like
any component. Change the grid with `ctx.world.resource_mut::<NavGrid>()`, for
a door say, and they find the new way.

Send a group with one order. Each unit gets a place of its own, in the open and
not in a wall, stands still there, and nobody pushes for the same point:

```rust
# use ponko::prelude::*;
use ponko::flow::{Formation, OrderId};

fn send(ctx: &mut Ctx, squad: &[Entity], at: Vec2) -> Option<OrderId> {
    let line = Formation::Rows { columns: 8 };
    ctx.order_move_2d(squad, at, line).map(|order| order.id)
}
// later: `ctx.order_done(id)`
```

The formations and what else an order does are the same
[as in 3D](navigation3d.md#sending-a-group). C and C++ have the flow fields but
not these agents yet.

## Doors, ladders and ferries

A `d2::NavLink` joins two places that one can't walk between: a door into a
room elsewhere on the map, a ladder, a plank, a ferry. Agents take it where it
is the shorter way, also several in a row.

```rust
# use ponko::prelude::*;
use ponko::d2::NavLink;

# fn enter(ctx: &mut Ctx) {
// Who walks to one end comes out at the other, both ways.
let inn = ctx.world.spawn((NavLink::door(vec2(160.0, 8.0), vec2(480.0, 152.0)),));
// Straight across at the agent's speed; a jump down goes one way.
ctx.world.spawn((NavLink::over(vec2(300.0, 40.0), vec2(300.0, 120.0)).one_way(),));
// A ferry takes its time, and counts as that much longer a way.
ctx.world.spawn((NavLink::over(vec2(20.0, 300.0), vec2(400.0, 300.0)).in_seconds(8.0),));

// Closed for the night: agents take another way, or go as near as they can.
ctx.world.get_mut::<NavLink>(inn).unwrap().open = false;
# }
```

With a `d2::Transform` on its entity the two ends move and turn with it, so a
prefab of a house brings its door along. An end on a wall means the open cell
next to it. In the editor: *Add > Door for Agents*, and drag its ends.

While an agent is on a link nobody pushes it, and `agent.crossing()` says which
link that is and how far it has got, for the climbing animation. If the game
wants a say, set `by_game`: agents wait at the start, `crossing()` says so, and
`agent.finish_crossing()` puts them through once your door has swung open.

All rooms are on one grid, side by side with walls between them; `bake_level`
makes that from a level. A villager who works in the shop until five and sleeps
over the inn is [a recipe](cookbook/time.md#a-villager-with-a-timetable).

If you steer your own units with a `FlowField` on that grid, ask
`flow.link_at(position)`: where it says a place, the way goes on there, and
your game takes the unit over. The direction is zero in such a cell. 3D has the
same links [for navmeshes](navigation3d.md#jumps-ladders-and-drops).

## Goals nobody can stand on

A player who hugs a wall is often on a cell that is marked as wall, and a
click can land on a building, on an island or beyond the edge of the map. The
units don't stop for that: they go to the nearest cell they can stand on, on
their side of the walls. So enemies that chase the player need no more than

```rust
# use ponko::prelude::*;
# use ponko::flow::{FlowField, NavGrid};
struct Hunt { nav: NavGrid, flow: FlowField }

fn chase(ctx: &mut Ctx, player: Vec2) {
    // Ten times a second is often enough.
    if ctx.time.sim_tick() % 6 == 0 {
        let hunt = ctx.world.resource_mut::<Hunt>();
        hunt.flow.compute(&hunt.nav, &[player]);
    }
}
```

and `direction_at` for every enemy, as above. A unit that is on a wall itself,
pushed there by the others or because a door closed on it, is led out to the
nearest open cell.

`status_at(pos)` says how a unit stands to its goal: `Moving`, `Arrived`,
`AsNearAsPossible` (in the nearest cell to a goal it can't reach) or `NoWay`
(outside the grid, or no goal). The direction is zero in all but the first.
`distance_at` is the way to the goal or the nearest place to it; it returns
nothing (`None`, C++ `std::nullopt`) on a wall and outside the grid.

To know whether there is a way at all, say whether a new wall would shut a base
off, use `compute_exact`: it skips goals on walls and gives cells that can't
reach one no direction and no distance.

## When the goal moves

Call `compute` again: the field reuses its memory, so recomputing every
time the player clicks or a target moves is fine. For many different
destinations (each squad to its own target), keep one `FlowField` per
destination, not one per unit.

Measured in release on a MacBook Pro (M4 Max) (`cargo run --release -p ponko_bench -- flow`):

| What | Time |
|---|---|
| `compute`, 256 × 256 cells | 1.25 ms |
| `compute`, 1024 × 1024 cells | 13.0 ms |
| 1 million `direction_at` lookups, parallel | 0.29 ms |

The `flow` example (`cargo run --release --example flow`) has 20 000 units
finding their way around walls and through mud to wherever you click; `H`
shows the distance field. Headless with a million units
(`HEADLESS=1 AGENTS=1000000 cargo run --release --example flow`) a tick
takes 3.2 ms, steering and all.

For a whole game built on flow fields, see the `battle` example: two
armies, one field each, rerouted when you click a new rally point
(`cargo run --release --example battle`).
