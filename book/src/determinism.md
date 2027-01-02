# Randomness, determinism and saving

> **Maturity: [tested](maturity.md).** Game: Ember Hop's autopilot gives the
> same result on Linux, macOS and Windows with `physics-determinism`. Tests:
> `tests/determinism.rs`, `tests/world_hash.rs`, `tests/physics.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the
> list of checks). Graphics: not involved.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

A simulation that comes out the same every time it runs with the same
inputs is easy to debug, test and compare: replay a bug, check a balance
change against the old version, let an agent run experiments. Ponko
simulations are reproducible by default.

## Random numbers

Get random numbers in systems from `ctx.random()`:

<div class="lang-pair">
<div>

```rust
# #[derive(Component)]
# struct Heading(f32);
fn wander(ctx: &mut Ctx) {
    let random = ctx.random();
    ctx.world.query::<(Entity, &mut Heading)>().par_for_each(|(e, h)| {
        h.0 += random.of(e).range(-0.2, 0.2);
    });
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:random}}
```

</div>
</div>

- `random.of(entity)` is that entity's own stream for this tick and
  system. It doesn't depend on which thread runs the entity or in what
  order, so it's safe in `par_for_each`.
- `random.stream(n)` is for numbers that don't belong to an entity (where to
  spawn food, which event fires).
- Both give an `Rng`, which has the calls below.

A system is known by its name here, the path of its function. So systems that
are added later, a mod's, a bot's or the engine's own with another cargo
feature, don't change anybody's numbers, and an old recording still plays. A
rename does. Several systems of one name, such as closures written in the same
function, are told apart by their order: `.named("rain")` makes one
independent of the rest.

A loot table, a shuffled deck and a shotgun are a line each:

<div class="lang-pair">
<div>

```rust
# #[derive(Clone, Copy)]
# enum Loot { Gold, Gem, Sword }
# fn f(ctx: &mut Ctx, e: Entity, deck: &mut [u32], aim: Vec3) {
let mut rng = ctx.random().of(e);
let loot = rng.weighted(&[(Loot::Gold, 60.0), (Loot::Gem, 9.0), (Loot::Sword, 1.0)]);
rng.shuffle(deck);
let pellets: [Vec3; 8] = std::array::from_fn(|_| rng.in_cone(aim, 0.08));
# let _ = (loot, pellets);
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:random_helpers}}
```

</div>
</div>

| Call | Gives |
|---|---|
| `f32()` | 0 to 1, without 1 |
| `range(low, high)` | a number from `low` to `high`, without `high` |
| `around(1.0, 0.1)` | 0.9 to 1.1: a pitch, a size, some damage |
| `normal(mean, deviation)` | a bell curve: two of three are within `deviation` |
| `below(n)` | a whole number from 0 to `n - 1` |
| `int(1..=6)` | a whole number, both ends as written; `int_between(1, 6)` in C++ |
| `chance(p)` | `true` in a share `p` of the calls |
| `shuffle(&mut items)` | puts them in a random order |
| `pick(&items)` | one of them; `None` (null in C++) if there are none |
| `pick_many(&items, n)` | `n` of them, none twice; all if there are fewer |
| `weighted(&[(item, weight), ..])` | one of them, a weight of 6 six times as often as 1 |
| `angle()` | 0 to 2π |
| `unit_vec2()`, `unit_vec3()` | a direction |
| `in_circle(radius)`, `in_sphere(radius)` | a point around zero, even over the area or the volume |
| `in_rect(rect)` | a point in it |
| `in_cone(direction, half_angle)` | a direction not further off than that, in radians |
| `color_near(color, 0.05)` | the color with red, green and blue a little off |
| `u64()` | 64 random bits |

A weight of 0, below 0 or that is no number never comes, and `weighted` gives
`None` if nothing is left. Every call that gives a single value, except
`unit_vec2`, uses the same count of random numbers each time.

For setup code and tests, `Rng::new(seed)` makes a generator directly.

C++ has the same generator in the header (`ponko::rng`, `ponko::random`),
bit for bit: a C++ system gets exactly the numbers of a Rust system with the
same name.

## Noise: hills, patches, flicker

`Noise` gives smooth random values: close points get close values. It is for
what grows out of a seed: the height of the ground, where the forest is, ore
in the rock, a flickering lamp.

```rust
use ponko::random::Noise;
# use ponko::prelude::*;

let noise = Noise::new(7);
// Hills about 300 m wide and up to 40 m high, with smaller ones on them.
let height = |x: f32, z: f32| noise.layers(vec2(x, z) / 300.0, 5) * 40.0;
// Woods where another noise is high.
let woods = Noise::new(8);
let is_forest = |x: f32, z: f32| woods.at(vec2(x, z) / 120.0) > 0.2;
# let _ = (height(1.0, 2.0), is_forest(1.0, 2.0));
```

- `at(point)` and `at3(point)` (in space) give -1 to 1, with bumps about one
  unit wide: divide by the size you want.
- `layers(point, 5)` adds finer and weaker ones on top, still -1 to 1: hills
  and clouds.
- One `Noise` for each thing, each with its own seed, or the woods follow the
  hills.

The same seed gives the same bits on every machine, so a world made from a
seed needs only the seed in its save. `Noise` is in Rust for now.

## Seeds

Every game has a seed, `DEFAULT_SEED` unless you set one:

```rust
Game::new("Colony", 1280, 720).seed(42)
```

Same seed, same simulation. For a different world each run, seed from the
clock.

## What keeps runs the same

The engine guarantees, for a fixed seed:

- systems run in the order they were added, every tick;
- queries visit entities in the same order;
- `par_for_each` gives the same results as a plain loop, as long as each
  entity only writes its own components (the borrow rules make you do that);
- the spatial grid, spatial sorting and commands are deterministic;
- system intervals (`system.every(n)`) and `ctx.time.turns` depend only on the tick.

The engine's own tests run a simulation with all of these at once
(threads, grid queries, sorting, reduced rates, spawning, despawning)
and check that two runs give byte-identical saves.

Things that break determinism, and what to do instead:

| Don't | Do |
|---|---|
| `rand::thread_rng()`, time-based randomness in systems | `ctx.random()` |
| frame systems (`system`) changing simulation state | do it in a `sim_system` |
| iterating a `HashMap` to decide things | `BTreeMap`, or sort first |
| reading wall-clock time in sim systems | `ctx.time.sim_tick()`, `ctx.time.sim_time()` |

## Between a Mac and a PC

On one machine and build all of this is the same every time. Between two kinds
of processor or two systems the last bit of a sine can differ, and after some
seconds of physics that bit is another place. Turn on the feature
`physics-determinism` for a game that needs the same result everywhere:
[lockstep](lockstep.md), or replays that players send each other.

| With `physics-determinism` | |
|---|---|
| 2D and 3D physics: bodies, joints, characters, vehicles, queries | the same everywhere |
| [Attached](attachments.md) things and children, paths, steering and finding the way | the same everywhere |
| Water made of waves (`WaterDesc::sea`, `lake`) and what floats on it | the same everywhere |
| `Vec2`, `Vec3`, `Quat`, `Mat4` in your code, with `normalize`, `from_angle`, `to_angle`, `slerp` | the same everywhere |
| `ctx.random()`, `Noise`, `Ease` | the same everywhere, also without the feature |
| `sin`, `cos`, `atan2`, `powf`, `exp` of an `f32` in your code | **can differ**: they ask the system. `Vec2::from_angle(a)` has the cosine and the sine of `a`, `v.to_angle()` is the `atan2` |
| Waves from a spectrum, places on a planet, the bodies of a 2D skeleton, roads | **can differ**: don't let a lockstep game decide by them |

The number of threads changes nothing, also with [`physics-parallel`](physics.md#thousands-of-moving-bodies).
The maths of vectors runs without SIMD then. [Prediction and
replication](replication.md) don't need the feature: there the server corrects
whatever differs.

`tests/same_everywhere.rs` plays five small worlds for 600 ticks and compares
their [hash](#one-number-for-the-state) with one from a Mac with Apple silicon.

## One number for the state

`ponko::reflect::world_hash(&world)` is one `u64` for everything
[reflected](reflection.md) in the world: every reflected component of every
entity and every reflected resource. Compare it between two runs, between
lockstep peers, or between a game and its [recorded
input](actions.md#recording-live-input) replayed, to find out whether they
are still in the same state:

```rust
use ponko::reflect::world_hash;
# #[derive(Component, serde::Serialize, serde::Deserialize)]
# struct Health(f32);

# world.reflect::<Health>();
world.spawn((Health(10.0),));
let before = world_hash(world);
world.query::<&mut Health>().for_each(|h| h.0 -= 1.0);
assert_ne!(world_hash(world), before);
```

- **Bit for bit.** Floats are hashed by their bits, so `-0.0` and `0.0`
  differ.
- **Not order.** Each entity's component is hashed with the entity and the
  results are added up, so where entities sit in memory, the order
  components were added in and the order types were reflected in don't
  matter. Entity ids do: the same spawns in the same order give the same ids.
- **Only reflected state.** Components and resources that aren't reflected
  are left out. A component that derives serde's traits is in, so mark one
  that differs between peers (a camera's state) `#[component(no_reflect)]`. Sprites are
  hashed, so a view-only difference (a tint) shows up; hash a world
  without the view's components, or keep your own hash of the rules' state,
  when that matters.
- **Not how far something is that frames play.** Two players never draw at the
  same times, and a server doesn't draw at all. So it leaves out:

  | Component | Left out | In |
  |---|---|---|
  | `Animation` | `time`, and the image and region it gives its `Sprite` | sheet, frames, `fps`, `looping` |
  | `SpriteAnimator` | which clip it has come to and how far, and the same | file, layer, the clip the game asked for, `speed` |
  | 2D `Skeleton`, unless it is `manual` | time, the graph's state and triggers | the clip the game asked for, parameters, skin, attachments, look |
  | `CharacterAnimator` | how far its clips are, and what plays once | file, the clip that loops, speeds, events, fade, root motion |

  Saves keep all of it. Don't let the simulation decide by these (a hit in the
  third frame of a swing, `finished()`): count ticks there. Components that
  aren't reflected, such as the 3D `Animator`, are never in.
- **Fast.** It reads components in place, word by word, without making
  JSON: Rust components through their `Serialize`, components described
  with `reflect_fields` (C) through their fields. Only components with a
  custom reflection (such as models) go through their JSON. 100,000
  entities with three reflected components hash in 0.45 ms, where saving
  the same world as JSON takes 680 ms (`cargo run --release -p ponko_bench
  -- world_hash`; Apple M4 Max, idle machine, 2026-11-22, the median of
  three runs within 6%).
- **Everywhere the same,** on every platform and thread count. The value can
  change between engine versions: compare hashes made by the same build.

C++: `world.hash()`; C: `ponko_world_hash(world, &hash)`. Components and
resources described from C (`reflect<T>({...})`) are hashed through their
fields.

It reads `&World`, so it runs inside a system without taking the world
away: [`world.query_ref`](ecs.md#read-only-queries-on-a-shared-world) is the
read-only query it is built on.

## Saving and loading the world

With [reflection](reflection.md), the whole world saves to JSON:

<div class="lang-pair">
<div>

```rust
let save = ctx.world.save()?;           // ponko::reflect::JsonValue
std::fs::write("save.json", save.to_string())?;

let save: ponko::reflect::JsonValue = ponko::reflect::json::from_str(&std::fs::read_to_string("save.json")?)?;
ctx.world.load(&save)?;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:save}}
```

</div>
</div>

- **Ids are kept.** Loading restores every entity with the id it had, so
  components that refer to other entities (`struct Target(Entity)`) still
  point at the right ones. `Entity` itself saves as its 64-bit id.
- **All or nothing.** `load` checks every component name and value first;
  if anything is wrong, the world is left as it was and you get an error
  saying what.
- **Only reflected components are saved.** The save's `"not_saved"` lists
  the other components by name and count, and the log names each once, so
  nothing goes missing silently.
  A reflected value that can't be written fails the save with an error
  naming the component and entity (see [What can't be
  saved](storage.md#what-cant-be-saved)).
  Reflected resources are saved too (under `"resources"`); other resources
  and the simulation clock aren't (a [save slot](storage.md#clocks) keeps the
  clock). C++ components are saved once
  their fields are described (see [Reflection](reflection.md#c-and-c-components)).
- **For a player's save game**, keep it in the player's storage instead of a
  path of your own: `ctx.save_world("slot1")` and
  `ctx.load_world("slot1")` write it crash-safely to the data folder (or the
  browser's storage) and load it as a scene load does; see [Save
  slots](storage.md#save-slots).

Agents can do the same through `ponko-mcp` (`save_world`, `load_world`):
checkpoint, try something, roll back.
