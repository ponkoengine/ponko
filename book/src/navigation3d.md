# 3D navigation meshes

> **Maturity: [tested](maturity.md).** Game: Shard Grove (crawlers on the
> navmesh), headless only. Tests: `tests/navmesh3d.rs`,
> `tests/navmesh3d_large.rs`, `tests/nav_links.rs`,
> `tests/navmesh3d_rebake.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not involved.
> Missing: Shard Grove's package played on each OS.

Enable `navmesh` for pure Rust Recast baking and Detour pathfinding. It implies
`3d`, but needs no window, GPU, physics, Bevy or async runtime. Servers can build
with `--no-default-features --features navmesh`. The existing 2D `NavGrid` and
`FlowField` are independent.

Bake for the character that walks on it: `NavBakeSettings::for_character` takes
its radius, height, steepest slope and highest step, so no path leads it to a
step it can't climb.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::render::MeshData;
use ponko::d3::{Character, NavMesh, Transform};
use ponko::nav::{NavBakeError, NavBakeSettings, NavSource};

fn bake(level: &MeshData, hero: &Character) -> Result<NavMesh, NavBakeError> {
    let level = NavSource::from_mesh(level, Transform::default());
    NavMesh::bake(&[level], NavBakeSettings::for_character(hero))
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_bake_for}}
```

</div>
</div>

For characters of several sizes on one mesh, bake for the largest radius and
height and the smallest step and slope. Without the `physics3d` feature there is
no `Character`: fill in `NavBakeSettings` yourself, as below.

Gather static geometry as world-space `NavSource` triangle soups, or use
`NavSource::from_mesh` with a `MeshData` and `d3::Transform`. Include solid walls,
ceilings and platforms, not only floors. Floors face up with counter-clockwise
winding. Sources are copied: later mesh edits require another bake.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/navmesh3d.rs:bake}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_bake}}
```

</div>
</div>

A level made of solid things (from a [level file](scenes.md) or spawned in
code) needs no list of meshes: with the `physics3d` feature, `bake_level` takes
every collider that stands still, terrain included, so foes walk where the
player can and around what stops them. Bake again for every level, which is what
[`on_level`](scenes.md#when-a-level-begins) is for (or
[only the part that changed](#baking-while-the-game-runs)):

```rust
# use ponko::prelude::*;
# use ponko::nav::NavBakeSettings;
fn find_ways(ctx: &mut Ctx, _: &LevelBegan) {
    let settings = NavBakeSettings::default().with_agent_radius(0.5);
    match d3::NavMesh::bake_level(ctx, settings) {
        Ok(mesh) => ctx.world.insert_resource(mesh),
        Err(e) => ponko::error!("nobody can walk here: {e}"),
    }
}
# fn f(game: Game) -> Game {
game.on_level(find_ways)
# }
```

C and C++ have no `bake_level` yet: they pass their triangles.

The ground may go on under a building or a rock: inside a closed shape without
dents (a box, a ball, a capsule, a convex hull) nothing is walkable. For that,
each such shape needs a `NavSource` of its own, which `bake_level` and a glTF
scene's `nav_sources()` see to. The floor in a closed shape with dents, such
as a house of walls and roof in one mesh, stays walkable, but no path leads
in there.

Settings use world units, and `max_slope` is in radians, as every angle
(`45f32.to_radians()`). Recast voxelizes triangles,
filters low ceilings and ledges, erodes for the agent radius, partitions regions,
and builds tiled polygons with detail heights. Radius and height round up to
cells; `step_height` rounds down, so it must be at least `cell_height`. The baker
sees a slope as small steps: one that rises more than `step_height` over two
cells is not walkable, however large `max_slope` is. Heights count in cells as
well: agents stand on the level's largest flat floor and on every floor that is
whole cells above or below it, and up to one cell over other ground. Smaller cells improve accuracy and cost more baking
work and memory. Bake uses bounded backend budgets and returns `NavBakeError`
on invalid inputs or resource exhaustion. A scene with no walkable surface may
produce an empty mesh.

### Large levels

The level is baked as a grid of square tiles, `tile_size` cells (default 40,
6.4 m at the default cell size) on a side, and a navmesh holds at most 16,384
tiles. When a level would need more, the baker grows `tile_size` for you, up to
255 cells, so kilometre-wide terrain bakes with the default settings: 0.8 km
square at the default cell size keeps 40-cell tiles, and the grown tiles reach
about 5.2 km. It can be 8191 `cell_height`s high, 409 m at the
default. Beyond that, raise `cell_size`; the error says which limit was hit
and which setting to change. Bake time grows with the number of cells
([a table](#baking-while-the-game-runs)), so use a coarser `cell_size` and
`cell_height` (for example 0.5 and 0.25) for the largest levels. Smaller tiles
make carving cheaper, which is why the default is not larger.

A world that shifts its origin ([Large worlds](terrain.md#large-worlds)) keeps its
navmesh: `ponko::origin::shift` moves the agents' destinations and paths and
the obstacles with everything else, and the `NavMesh` resource turns each
position at the way in and out, so agents walk on without planning again. A
mesh loaded from bytes is in the coordinates it was baked in, so load it
before shifting.

Sample explicitly when accepting a distant click or spawn position. Sampling
uses Euclidean distance, including vertical distance. `find_path` accepts endpoints
close to the surface (two cells horizontally and a step plus two cell heights
vertically) and returns string-pulled world-space corners, never a partial route.
Without one it says why: `NavPathError::NoRoute` when nothing leads there, and
`NavPathError::SearchLimit` when the search gave up at its cap of 8192
polygons, so there may be a way (ask for a nearer point, or bake with larger tiles).
In C++, `navmesh_find_path` returns no corners then, and its last argument (C:
`ponko_ctx_navmesh_find_path_ex`) gets a `PonkoNavPathResult`.
Agent route preparation also caps surface samples at one million; an oversized
route leaves the agent stopped.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/navmesh3d.rs:query}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_query}}
```

</div>
</div>

Insert a `d3::NavMesh` resource, then spawn entities with `d3::Transform` and
`d3::NavAgent`: they walk. The engine moves them every tick at the end of
`AfterPhysics`, so a destination or an obstacle that a `sim_system` sets counts in
the same tick. This works in `run_headless` and obeys the simulation clock.
To have the step elsewhere, add `systems::step_navmesh3d` there (C++:
`game::add_builtin`), or call it from a system of yours in every tick: the engine then
doesn't run its own. `Game::remove(Systems::STEP_NAVMESH3D)` leaves it out.
[Who runs when](systems.md#physics-navigation-characters-and-interpolation-who-runs-when)
has the order with physics; `systems::step_navmesh3d_access()` is its access declaration. An agent's `radius` may not be
larger than the one the mesh was baked for: it stands still then, and the log
says so.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/navmesh3d.rs:agents}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_agents}}
{{#include ../../examples/cpp/guide.cpp:nav_agent_spawn}}
```

</div>
</div>

An enemy that chases the player needs no more than this:

```rust
# use ponko::prelude::*;
# #[derive(Component)]
# struct Player;
fn chase(ctx: &mut Ctx) {
    let mut players = ctx.world.query::<&d3::Transform>().filter::<With<Player>>();
    let Some(at) = players.iter().map(|t| t.position).next() else { return };
    ctx.world.query::<&mut d3::NavAgent>().for_each(|enemy| enemy.destination = Some(at));
}
```

A player who jumps, flies or stands on a crate that isn't in the bake doesn't
stop it: a destination in the air means the ground below it, on the floor the
player is on. When nothing leads to the destination (a table, a roof, a closed
room, a click on a tree), the agent goes as near as it can and stands there with
the status `AsNearAsPossible`, until something opens. One with
`stay_if_unreachable: true` doesn't set out at all then, and says `NoRoute`. An
agent that is itself above the mesh, such as one that was thrown, comes down to
the ground below it at its speed, and walks on.

Build a `d3::NavAgent` like any other component, with struct-update syntax:
name the settings you change (`speed`, `radius`, `acceleration`,
`destination`, the avoidance settings) and end with `..Default::default()`.
That ending is required: the agent's progress (its path, crowd slot and speed
reached) lives in the opaque `state` field, which only `Default` fills. In
return, new settings can arrive without breaking the literal. Setting fields
on a `NavAgent::default()` one by one works too.

The follower accelerates up to its speed and follows a surface-sampled path.
Its transform represents its feet. It has no gravity, physical collision response,
or turning inertia. Agents walk around each other (see
[Crowd avoidance](#crowd-avoidance)), and a group that goes to one spot is best
sent with [one order](#sending-a-group). Do not also attach a physics body or character
controller that writes the same transform. Use a separate presentation offset if
your model origin is above its feet. Bake for the largest agent radius and height;
components with radius larger than the bake radius stop.

`d3::NavObstacle` is a world-space obstacle component. The sim system gathers
all obstacles each tick. An agent plans a new route when its destination
changes, when it is teleported, when the mesh resource is replaced, and when an
obstacle that was added, moved or removed can affect its route: a polygon on
the route closed or was carved again, or one opened that could make the way
shorter. The other agents walk on, so one moving obstacle doesn't make a whole
level plan again. A replan keeps the agent's speed (a teleported agent starts
from a standstill), so an agent can follow a target that moves every tick.
Agents that can't reach their destination wait as near to it as they got, until
it changes or something opens. An
agent trapped inside a newly blocked polygon stops; it is not automatically
pushed out.

After each navigation step an agent says how it is getting on: `status()` is
`Idle` (no destination), `Moving`, `Arrived`, `AsNearAsPossible` (nothing leads
there), `Crossing` (on [a ladder or another link](#jumps-ladders-and-drops)),
`NoRoute` (nor does it try, or it isn't above the mesh), `NoNavMesh` (it has a
destination, but no `NavMesh` is in the world, as after loading a save) or
`InvalidSettings` (it can't move, for example with a radius larger than the
bake's),
`velocity()` is for its walk animation, and `remaining_distance()` is the way
left along its route. In C, `ponko_ctx_nav_agent_state` fills a
`PonkoNavAgentState` with the three.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/navmesh3d.rs:status}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_status}}
```

</div>
</div>

Unless `avoidance` is off, `Arrived` means within the agent's radius of the destination,
and the distance left goes along the next four corners and straight on from
there: exact near the end, a little short before.

### Sending a group

Fifty units with the same destination want to stand on the same point: they
push each other around it and never arrive. `ctx.order_move` gives each one a
place of its own instead, on ground that leads to the target:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
use ponko::flow::{Formation, OrderId};

fn send(ctx: &mut Ctx, squad: &[Entity], at: Vec3) -> Option<OrderId> {
    let order = ctx.order_move(squad, at, Formation::Loose)?; // `None`: no ground there
    for place in order.places() {
        // a marker for each unit
    }
    Some(order.id)
}

fn are_they_there(ctx: &mut Ctx, order: OrderId) -> bool {
    ctx.order_done(order)
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_order}}
```

</div>
</div>

| Formation | They stand |
|---|---|
| `Formation::Loose` | around the target, close together, the big ones in the middle |
| `Formation::Rows { columns: 5 }` | in lines across the way they come; `.facing(direction)` turns them |
| `Formation::Keep` | as they stand now, moved |

- Places are 2.75 times the radius of the biggest agent apart. No place is in a
  wall, on the other side of one or up on a roof.
- They take places that don't make them cross each other, and trade them on the
  way when that is shorter. A new order starts from where they are.
- Who stands on its place, or can't get closer because others stand in the way,
  stays there and stops pushing. The status is `Arrived`, or `AsNearAsPossible`.
- `.at_one_speed()` keeps the group together: all walk as fast as the slowest,
  until the first is there.
- The order is in the agents: it is saved, rolled back and replayed with them. A
  `destination` you set yourself takes an agent out of it.
- Large groups plan their ways over a few ticks, 64 agents in each.

The [strategy example](https://github.com/ponkoengine/ponko/blob/main/examples/strategy.rs)
sends its units this way. In 2D, `ctx.order_move_2d` does the same over a
[`NavGrid`](pathfinding.md#agents-that-walk-by-themselves). C and C++ don't get
the list of places yet.

### Roads, mud and water

Not all ground is alike. Number your kinds of ground with `NavArea`, say where
they are, and what a metre on each costs. Agents then take the longer way over a
road when it is cheaper than the short one through mud:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::render::MeshData;
use ponko::d3::{NavAgent, NavMesh, Transform};
use ponko::nav::{NavArea, NavBakeError, NavBakeSettings, NavRules, NavSource, NavZone};

const MUD: NavArea = NavArea::new(1);
const WATER: NavArea = NavArea::new(2);

fn bake(level: &MeshData, pond: &MeshData) -> Result<NavMesh, NavBakeError> {
    let mut sources = vec![
        NavSource::from_mesh(level, Transform::default()),
        // A mesh of its own kind,
        NavSource::from_mesh(pond, Transform::default()).with_area(WATER),
    ];
    // or a box that paints the ground inside it.
    sources.extend(NavZone::cuboid(vec3(0.0, 0.0, 5.0), vec3(8.0, 2.0, 4.0), MUD).map(NavSource::zone));
    let mut nav = NavMesh::bake(&sources, NavBakeSettings::default())?;
    nav.set_area_cost(MUD, 4.0); // for everybody; now or at any time
    Ok(nav)
}

// One agent's own rules:
fn cat() -> NavAgent {
    NavAgent { rules: NavRules::default().never(WATER), ..Default::default() }
}
fn duck() -> NavAgent {
    NavAgent { rules: NavRules::default().with_cost(WATER, 0.5), ..Default::default() }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_ground}}
```

</div>
</div>

- There are 15 kinds: 0 is `NavArea::GROUND`, which everything is that you
  don't name. Where two lie at the same height, the higher number counts; zones
  are painted over both, the later over the earlier.
- With `bake_level`, put a `NavArea` on an entity with a collider: a solid one is
  that kind of ground, a sensor is a zone.
- The kinds are in a [saved mesh](#baking-ahead-of-time), the costs aren't: set
  them after loading it. Agents plan again when a cost changes.
- `never` closes a kind for one agent only, on the same mesh. `find_path_for`
  answers for such rules without an agent. A level's agents may have up to 16
  different `NavRules`.

### Jumps, ladders and drops

Some ways aren't walked. Spawn a `NavLink` for each, from ground to ground, and
agents take it when that is the shorter way:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
use ponko::d3::{NavAgent, NavLink, NavLinkKind};

fn build(ctx: &mut Ctx) {
    // Up and down between the yard and the roof, 3 m higher.
    ctx.world.spawn((NavLink::ladder(vec3(8.4, 0.0, -2.0), vec3(8.6, 3.0, -2.0)),));
    // Over the ditch, one way; `.both_ways()` for both.
    ctx.world.spawn((NavLink::jump(vec3(-1.1, 0.0, 1.0), vec3(1.1, 0.0, 1.0)),));
    // Off the roof.
    ctx.world.spawn((NavLink::drop(vec3(8.6, 3.0, -5.0), vec3(7.9, 0.0, -5.0)),));
}

fn animate(ctx: &mut Ctx) {
    ctx.world.query::<(&NavAgent, &mut ponko::anim::CharacterAnimator)>().for_each(|(agent, body)| {
        match agent.crossing().map(|on| on.kind) {
            Some(NavLinkKind::Ladder) => body.play("climb"),
            Some(_) => body.play("jump"),
            None => body.play("walk"),
        };
    });
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_links}}
```

</div>
</div>

![Two agents walk around a field of mud, jump over a ditch and climb a ladder onto a roof](images/nav-links.jpg)

| Link | The engine moves the agent |
|---|---|
| `NavLink::ladder(foot, top)` | straight up at half its speed, then onto the edge; down the same way |
| `NavLink::jump(from, to)` | in an arc |
| `NavLink::drop(from, to)` | over the edge, falling |
| `NavLink::door(from, to)` | not at all: it waits, status `Crossing`, until your game calls `finish_crossing()` |
| `NavLink::teleport(from, to)` | at once |

- While it is on a link an agent's status is `Crossing`, and `crossing()` has the
  kind, the link's entity, both ends and the progress from 0 to 1.
- `seconds` sets how long it takes; `by_game: true` leaves any link to your game,
  such as a lift: move the agent, then call `finish_crossing()`.
- Set `open` to false for a door that is locked or a bridge that is up. Agents on
  their way look for another one, and come back when it opens.
- A link costs its length, times what its `area` costs. Agents whose rules `never`
  take that area, or are `without_links()`, stay off.
- The ends may be right at a wall or an edge: they snap to the nearest ground. A
  link with no ground at one end says so in the log.
- Up to 32 links can end on one tile of the mesh (6.4 m square at the defaults).

### Obstacles while they walk

Dynamic obstacles **block entire overlapping polygons**, tested against the
obstacle's real footprint grown by the agent radius, and vertically from the
agent height below it to its top. This is conservative: a small obstacle may
close a much larger polygon, especially with large tiles. Opt-in carving instead
cuts new polygon edges around the exact shape from cached heightfield layers.
Non-carving changes scan all polygons; no spatial obstacle
index is maintained. Use geometry in the bake for permanent walls and holes.
For manual queries without the sim system, call `set_obstacles`; when registered,
the system owns the obstacle list and replaces it from ECS components.

With `avoidance: false`, no path queries or heap allocations occur in steady agent movement; replans build
paths and sample their heights.
With 200 agents crossing a 100 m level of 100 pillars while one obstacle moves
every tick in a corner, the median tick took 0.012 ms, and 0.9 ms with
avoidance (`cargo run -p ponko_bench -- nav3d/200`, Apple M4 Max). Bake large
levels [on another thread](#baking-while-the-game-runs). Ordered source geometry,
settings and updates are deterministic; the backend enables `libm` for consistent
math. This does not establish cross-platform determinism for the rest of a game.

The backend is `navmesh-rs`, a Rust port of Recast/Detour. It avoids a native C++
build and keeps generation and 3D queries together. Landmass would still require
a baker, Polyanya requires extra 3D surface handling, and oxidized_navigation is
a Bevy plugin. The C API and C++ wrapper expose baking, queries, agents, avoidance and obstacles.


### Obstacle shapes

An obstacle is an upright prism, `size.y` tall, around `center`. Its
`shape` (`d3::NavObstacleShape`) picks the footprint and `yaw` turns it
around world Y, in radians, the way `Quat::from_rotation_y(yaw)` turns a
model:

| Shape | Constructor | Footprint |
|---|---|---|
| `Box` (default) | `NavObstacle::cuboid(center, size)` | `size.x` by `size.z`, turned by `yaw` |
| `Cylinder` | `NavObstacle::cylinder(center, height, radius)` | `size.x` wide along the obstacle's X and `size.z` along its Z |
| `Convex(polygon)` | `NavObstacle::convex(center, points, height)` | a convex polygon of 3 to 8 `(x, z)` offsets from `center` (`d3::NavConvexPolygon`), turned by `yaw` |

```rust
# use ponko::prelude::*;
# fn add(ctx: &mut Ctx) {
let mut crate_box = ponko::d3::NavObstacle::cuboid(vec3(4.0, 0.5, 0.0), vec3(2.0, 1.0, 1.0));
crate_box.yaw = 0.6;
let pillar = ponko::d3::NavObstacle::cylinder(vec3(-3.0, 1.5, 2.0), 3.0, 0.4);
let ramp = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(0.0, 1.5)];
// None when the points are not a convex polygon.
let wedge = ponko::d3::NavObstacle::convex(vec3(0.0, 0.5, 5.0), &ramp, 1.0).unwrap();
ctx.world.spawn((crate_box,));
ctx.world.spawn((pillar,));
ctx.world.spawn((wedge,));
# }
```

Blocking tests polygon bounds against the box or polygon itself, and against
a 16-sided polygon drawn around a cylinder; carving cuts the cells whose centres
are within the agent radius (plus half a cell) of the exact shape. An obstacle
with a nonfinite center, size or `yaw`, or a negative size, fails closed: it
blocks the whole mesh (a carving one stops navigation until it is corrected).
Shapes and turns are Rust-only for now: the C and C++ obstacle calls make
unturned boxes, as before.

## Baking ahead of time

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

A big level costs a bake at every start, before any agent can path: 1.7 s for
the example's village of a thousand houses. `NavMesh::to_bytes()` keeps the
bake in a file and `NavMesh::from_bytes(&bytes)` (or `NavMesh::load(ctx, path)`,
from `assets/` or an added asset source, with the path in its error) brings it
back without baking: the same polygons, so every `find_path`, `sample_position`
and agent route answers exactly as the baked mesh did, and a mesh baked with
`carving` carves exactly as it did. Bake in a tool or a build step, as the
`navmesh3d_bake` example does
(`cargo run --release --features navmesh --example navmesh3d_bake -- bake village.nav`),
and put the file with the game's assets; `ponko cook` is not the place for it,
since it turns one asset file into another and a navmesh is made from
colliders and settings in your code.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/navmesh3d_bake.rs:save}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_save}}
```

</div>
</div>

**What the file holds.** The bake, and nothing a game did to it afterwards:
the tiles with their kinds of ground, the settings, the layout and (with
`carving`) the cached layers. Obstacles, links, costs, carving and the crowd are
runtime state. A mesh that has been carved
saves as it was baked, and a loaded mesh starts with no obstacles; the
simulation step sets them again from the world's `NavObstacle` components, as
it does after a bake.

**Stale files.** A file made from other geometry or other settings still loads
(it is a valid navmesh, just not this level's), so ask:
`NavMesh::hash_inputs(&sources, &settings)` hashes the settings, every
triangle in order and the baker's own revision; a mesh remembers the hash of
what it was baked from (`nav.inputs_hash()`) and a loaded one reports the
file's. Equal hashes mean the file is what a bake of these inputs by this
version of Ponko would make. The hash is stable across platforms and runs and
costs a pass over the triangles (0.1 ms for 12,000); it tells inputs apart, it
does not resist anyone matching it on purpose. Bake again when it differs:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/navmesh3d_bake.rs:load_or_bake}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_load}}
```

</div>
</div>

**Versions and damage.** A file starts with the magic `PONKONAV` and a format
version, and ends with a SHA-256 of everything before it. A file of another
version is refused by name (`navmesh file: it is format version 0, made by an
older version of Ponko, and this one reads version 1; bake it again`) before
its body is read, so an old file is never misread; one that is cut short or
has a flipped bit fails the checksum. Every error is an `ErrorKind::Decode`
error and the fix is the same: bake again. The loader is safe on bytes it
did not make (a download, a mod): it checks every count against the bytes
left before it allocates, every tile goes through the backend's tile
validation and every cached layer is decoded and compared with its entry, so
nothing in a file can make it panic or allocate more than a small multiple of
the file's size. The `navmesh` fuzz target (`fuzz/`) feeds it both whole files
and the bodies of files with a good checksum.

**Measured.** A village of 1,000 houses on a 160 m floor (`ponko_bench`,
`cargo run --release -p ponko_bench -- nav3d/`, Apple M4 Max, macOS 27.2,
rustc 1.100, with other builds running: load average about 45; medians):

| | Bake | Load | Save | Hash the inputs | File |
|---|---|---|---|---|---|
| plain | 287 ms | 3.7 ms | 5.1 ms | 0.12 ms | 1.3 MB |
| with `carving` | 345 ms | 21 ms | 19 ms | 0.11 ms | 4.8 MB |

Loading is 77 times faster than baking for the plain mesh and 17 times for a
carving one (whose layers are in the file and are checked as they load).
A bigger village scales the same way: the example's 1,000-house village
on a 400 m floor bakes in 1.7 s and is ready from its file, including reading
it and hashing the inputs, in 14 to 18 ms.

C and C++: `ponko_ctx_navmesh_to_bytes`, `ponko_ctx_load_navmesh_bytes`,
`ponko_ctx_load_navmesh`, `ponko_nav_hash_inputs` and
`ponko_ctx_navmesh_inputs_hash` (C++: `ctx.navmesh_to_bytes()`,
`ctx.load_navmesh(bytes)` or `ctx.load_navmesh(path)`,
`sources.hash_inputs(settings)`, `ctx.navmesh_inputs_hash()`). A load that
fails leaves the navmesh the context had.

## Baking while the game runs

A bake uses all cores, and still takes longer than a frame. Do it on another
thread, behind a loading screen or while the player is elsewhere, and put the
finished mesh in when it is there:

```rust
# use ponko::prelude::*;
use ponko::d3::NavMesh;
use ponko::nav::{NavBakeError, NavBakeSettings, NavSource};
use ponko::streaming::Job;

struct Baking(Job<Result<NavMesh, NavBakeError>>);

fn enter(ctx: &mut Ctx) {
    let level = NavSource::from_level(ctx); // every solid thing that stands still
    let settings = NavBakeSettings::default();
    ctx.world.insert_resource(Baking(Job::spawn(move || NavMesh::bake(&level, settings))));
}

fn when_baked(ctx: &mut Ctx) {
    let Some(baking) = ctx.world.get_resource_mut::<Baking>() else { return };
    match baking.0.take() {
        Some(Ok(mesh)) => ctx.world.insert_resource(mesh), // agents plan on it from now on
        Some(Err(why)) => eprintln!("no navmesh: {why}"),
        None => {}
    }
}
```

`NavSource::from_level` needs `physics3d`; without it, collect the sources as
above. In a lockstep game, put the mesh in on the same tick on every machine:
the bake is the same everywhere, but not when it ends.

**A part again.** When a wall falls or a house is built, bake only where that
is. `rebake` takes the whole level as it is now and a box around the change, and
does the tiles the box touches:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
use ponko::nav::NavSource;

fn wall_fell(ctx: &mut Ctx, wall: Entity, at: Vec3, size: Vec3) {
    ctx.world.despawn(wall);
    let level = NavSource::from_level(ctx);
    let mesh = ctx.world.resource_mut::<d3::NavMesh>();
    if let Err(why) = mesh.rebake(&level, at, size) {
        eprintln!("{why}"); // it reaches past the level: bake all of it
    }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_rebake}}
```

</div>
</div>

Agents walk on, and take the new way when it is shorter. Obstacles, links and
costs stay. For something that comes and goes, such as a door, a
[`NavObstacle`](#obstacles-while-they-walk) or a
[link](#jumps-ladders-and-drops) costs less than baking.

**How long it takes.** A floor with a house every 12 m, default settings. Apple M4
Max (14 cores), macOS 27.2, rustc 1.100, a development build (`opt-level = 1`),
other builds running (load average about 55); medians of 3 bakes, 15 for a part:

| Level | Houses | Bake, all cores | One core | A house again |
|---|---|---|---|---|
| 100 m square | 64 | 51 ms | 0.45 s | 5 ms (9 tiles) |
| 200 m | 256 | 0.21 s | 1.7 s | 7 ms (4 tiles) |
| 400 m | 1,089 | 0.67 s | 7.2 s | 5 ms (4 tiles) |
| 800 m | 4,356 | 2.6 s | 23 s | 14 ms (4 tiles) |

With `carving` a bake took about as long, and a part 5 to 36 ms. A release build
is much faster: on an idle machine one core baked such an 800 m level in 2.4 s.
In a browser without threads one
core does it all, and a `Job` runs when it is spawned: keep the mesh in a file
there ([Baking ahead of time](#baking-ahead-of-time)).

## Crowd avoidance

Agents walk around each other, and around those that stand still, without a
setting: they are in the backend's DetourCrowd. `avoidance: false` takes one out.
It then follows its path exactly, walks through the others, and they through it.

| | `avoidance: true` (default) | `avoidance: false` |
|---|---|---|
| Other agents | walked around | ignored |
| Arrives | within its radius of the destination | exactly on it |
| 200 agents, one obstacle moving | 0.9 ms a tick | 0.012 ms a tick |
| Good for | enemies, units, townspeople | a single guard on patrol, hundreds of rats |

(The numbers are from `cargo run -p ponko_bench -- nav3d/200` on an Apple M4 Max.)

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
let agent = ponko::d3::NavAgent {
    avoidance_weight: 1.0,   // keep a little closer together than by default
    neighbour_distance: 2.5, // and look less far for others
    destination: Some(Vec3::X * 5.0),
    ..Default::default()
};
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_avoidance}}
```

</div>
</div>

Crowd agents retain radius, maximum speed and acceleration. The nonnegative
`avoidance_weight` controls separation steering, rather than right of way.
`neighbour_distance` must be positive; choose it to cover approaching traffic.
The C equivalent is `ponko_ctx_set_nav_avoidance(ctx, entity, enabled, weight,
neighbour_distance)`. Invalid C parameters return an error; invalid Rust agent
parameters stop that agent and remove it from the crowd. Crowd radii must be
positive and no larger than the bake radius.

The backend uses a proximity grid, keeps the six nearest neighbours and samples
velocities against their predicted motion and local navmesh walls, with a 2.5 s
time horizon. Nearest-neighbour and sampling fixes are enabled. An internal 30%
radius margin reduces penetration from its iterative overlap correction. Movement
uses connected surface corridors, including height, rather than projecting onto a
globally nearest floor. Ticks are subdivided toward 60 Hz, up to 64 substeps.

This is approximate local avoidance, not a collision solver or a guarantee of
progress in arbitrarily dense traffic. Large time steps, excessive speeds, initial
overlaps, narrow passages and opposing bottlenecks can cause penetration or
stalling. Stopped agents can be displaced by overlap correction. Several agents
sharing one destination settle in a region around it: nonzero discs cannot all
arrive at one exact point. [Send them as a group](#sending-a-group) for a place
each. Carving is available as described above;
there is no predictive obstacle velocity.

Slots and corridors persist across ticks, and through a
[rollback](rollback.md#navmeshes). Obstacle changes make the same agents plan
again as without avoidance, and those next to something that opened; a teleport
recreates the agent's slot. The backend currently allocates query
scratch during updates; avoid assuming allocation-free crowd simulation. The
original follower retains its allocation-free steady path. Baking, full-route
validation on a new target, and crowd updates are synchronous and headless.

### Counting the crowd's work

`NavMesh::crowd_stats()` says what the crowd has done since the mesh was
baked, as counts rather than times: `steps` (one a tick, more when a long
tick is split), `agent_steps` (the agents moved, added up over the steps)
and `work` (the backend's work units: corridors, neighbour and wall
queries, steering, velocity sampling). A test can check that every agent
moved every tick, and that `work / agent_steps` stays about the same as
the crowd grows at the same spacing, on a machine of any speed or load.
C reads them with `ponko_ctx_navmesh_crowd_stats` into the versioned
`PonkoNavCrowdStats` (no navmesh is `PONKO_NOT_FOUND`), C++ with
`ctx.navmesh_crowd_stats()`.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn check(world: &World) {
let stats = world.resource::<ponko::d3::NavMesh>().crowd_stats();
let work_per_agent = stats.work as f64 / stats.agent_steps.max(1) as f64;
# let _ = work_per_agent;
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_crowd_stats}}
```

</div>
</div>


## Dynamic carving

Set `carve = true` to cut real holes of the obstacle's exact shape, rebuilt with
the backend's tile-cache layer pipeline (regions, contours, polygons). The default remains
conservative polygon blocking. Carving needs the heightfield layers, which cost
bake time and memory, so bake with `NavBakeSettings::carving` set to `true`
(`carving` in the C struct). Without it, a `carve` obstacle blocks like an
ordinary one. A carving bake builds the mesh, detail heights included, from the
layers alone, so it costs about the same as a normal bake. Tile size is configured in bake settings (8–255
cells, default 32). Static heightfield layers are retained using the raw codec;
updates never rasterize source triangles again.

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
# fn add(ctx: &mut Ctx) {
// Bake with layers: ponko::nav::NavBakeSettings::default().with_carving(true).
let mut obstacle = ponko::d3::NavObstacle::cuboid(vec3(6.0, 1.0, 6.0), Vec3::splat(2.0));
obstacle.carve = true;
ctx.world.spawn((obstacle,));
// step_navmesh3d gathers components and rebuilds one cached layer per tick.
let nav = ctx.world.resource_mut::<ponko::d3::NavMesh>();
let steps = nav.update_carving(0).unwrap();
let pending = nav.carving_pending();
# let _ = (steps, pending);
# }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:nav_carve}}
```

</div>

For manual Rust meshes, `set_obstacles` queues changes and `update_carving(budget)`
advances at most that many layer rebuilds. C/C++ components are gathered by the
simulation before extra manual updates can advance them. A zero budget only
queries pending work. Changes arriving during rebuilds are retained. Movement
under half a cell from the last applied position does not rebuild; size changes
do, and so does a turn that moves the footprint's far edge half a cell. Ordered
obstacle lists supply identity, so reordering can cause extra work.

Only layers touched by changed obstacles are rebuilt; moving or turning an
obstacle touches its old and new bounds. Every changed obstacle is taken at once
and its layers queued in order. All agent paths and
crowd corridors are invalidated after tile updates, conservatively including
agents whose paths do not cross those tiles. Paths see each tile as it completes,
so carving is eventually consistent rather than atomic across tiles.

Simulation stops navigation on an invalid carving obstacle until it is
corrected; a manual update reports the error. Agents already enclosed by a hole
stop rather than being ejected. A budget unit is one layer rebuild; an edit that
touches no layer costs nothing. The simulation uses one unit per tick. Rebuilds
allocate scratch and refresh polygon bounds across the mesh; the budget bounds
tile count, not wall-clock duration. A carving bake keeps every tile's
heightfield layers in memory. A carve obstacle that fully
cuts a corridor leaves the two sides unconnected: `find_path` returns
`NavPathError::NoRoute` and agents wait at the hole until it is removed.

### Detail heights and rebuild cost

Every tile built from the layers, at bake time and after each carve, gets a
detail mesh: the floor heights inside each polygon are sampled from the layer
the way an ordinary bake samples its heightfield (every six cells, within one
cell height), so agents follow uneven ground next to a carved hole as closely
as on an ordinary bake instead of walking the flat plane between polygon
corners. On a 2 m hill, an ordinary bake and a carved one both stay within
about 0.25 m of the ground; the same polygons without detail heights miss it
by up to 2 m.

One layer rebuild (marking the carving obstacles, regions, contours, polygons
and detail heights, swapping the tile and refreshing polygon flags) took
about 0.1 ms per 32-cell tile on a 100 m level, flat or bumpy (median of 200;
`cargo run --release -p ponko_bench -- nav3d/carve`, Apple M4 Max with other
builds running, p95 up to 0.4 ms). Each rebuild runs under the bake's per-tile
memory and work budget.
