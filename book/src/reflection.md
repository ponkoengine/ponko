# Reflection: components and resources as JSON

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/reflect.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the
> list of checks). Graphics: not involved. Missing: a reference game that uses
> it.

Reflection lets code that doesn't know your types read and change them by
name: the agent bridge (MCP), the inspector, and save/load all use it. It's
built on [serde](https://serde.rs): a component that derives `Component`,
`Serialize` and `Deserialize` is reflected by itself, with no call in setup.

```rust
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[derive(Component)]
struct Health { current: f32, max: f32 }

Game::new("Arena", 1280, 720)
    .setup(|ctx| {
        let e = ctx.world.spawn((ponko::d2::Transform::default(), Health { current: 10.0, max: 10.0 }));

        // Read: {"current": 10.0, "max": 10.0}
        let hp = ctx.world.get_json(e, "Health").unwrap();

        // Write only some fields; the rest keep their values.
        ctx.world.set_json(e, "Health", json!({ "current": 3.0 })).unwrap();
    })
    .run();
```

Add `serde = { version = "1", features = ["derive"] }` to your `Cargo.toml`.

A component without the serde derives isn't reflected: it isn't in saves, and
the first save that leaves it out says so in the log. Mark what needn't be
saved, and that line leaves it out too:

```rust
# use serde::{Deserialize, Serialize};
#[derive(Component)]
#[component(no_reflect)] // worked out again after a load
struct PathCache(Vec<Vec2>);

#[derive(Component, Serialize, Deserialize)]
#[component(name = "DungeonDoor")] // in saves and tools, instead of "Door"
struct Door { open: bool }
```

`#[component(no_reflect)]` on a component with the serde derives keeps it out of
saves, tools and the [world hash](determinism.md#one-number-for-the-state).

The derive can't do it for these; call `ctx.world.reflect::<T>()` in setup:

| Type | Why |
|---|---|
| a generic one (`Slot<Key>`) | each argument makes another component |
| one whose crate uses `ponko_ecs` without `ponko`, or that has `impl Component` by hand | its derive doesn't know the engine |
| any, in a world you make with `World::new()` | only a `Game`'s world has the list |

The list is made by the linker, on desktop, phones and the web, and in a Rust
game built as a static library for a C program too. (There, a component that no
code of the game ever uses may be missing.) If a type is missing, the save's log
line and the load's error name it and the call to add.

## C and C++ components

C++ has no serde, so a C++ component lists its fields with
`world.reflect<T>`. From then on it is a reflected component like any other:
agents read and write it through `ponko-mcp`, and saves include it, under
the type's name (`Unit`, or `game::Unit` in a namespace) or the one you pass
first: `world.reflect<Unit>("Soldier", {...})`.

```cpp
{{#include ../../examples/cpp/guide.cpp:reflect}}
```

Fields can be `float`, `double`, the fixed-width integers, `bool`,
`ponko::prelude::vec2` (`[x, y]` in JSON) and `ponko::color` (`{"r", "g", "b", "a"}`).
Entities are `uint64_t`, which is how Rust saves an `Entity` too. Bytes
no field covers (padding, fields you leave out) are zero in values made
from JSON, and editing a field leaves them alone.

In C, `ponko_component_reflect(world, id, fields, count)` takes the same
list as `PonkoField { name, kind, offset }`, with `offsetof` for the
offset. The Rust side of this is `World::reflect_fields`, for components
that are registered at runtime and have no Rust type.

## Resources

Game-wide state (a score, the current round, rules an agent might want to
tweak) lives in resources. Reflect them the same way:

<div class="lang-pair">
<div>

```rust
# use serde::{Deserialize, Serialize};
# use ponko::reflect::json::json;
#[derive(Serialize, Deserialize)]
struct Score { red: u32, blue: u32 }

world.reflect_resource::<Score>();
world.insert_resource(Score { red: 0, blue: 0 });

world.resource_json("Score")?;                          // {"red": 0, "blue": 0}
world.set_resource_json("Score", json!({ "blue": 3 }))?; // only blue changes
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:reflect_resource}}
```

</div>
</div>

Reflected resources show up in `ponko-mcp` (`list_resources`,
`get_resource`, `set_resource`) and are part of [world saves](determinism.md#saving-and-loading-the-world).
Resources hold whatever Rust type you like, so the ones that can't be JSON
(a nav grid, a GPU handle) just stay unreflected. A C++ resource is saved
under its type name with namespaces (`game::Score`); C names it in
`ponko_resource_reflect`.

## Names

A component's name is its type name without the module path:
`my_game::units::Health` is `"Health"`, and
`State<my_game::screens::Screen>` is `"State<Screen>"`, so moving a type to
another module keeps its saves. Names with the paths inside, as saves had them
before, still load.

A name always means one type. When two components have the same one
(`dungeon::Door` and `shop::Door`), the log says so after setup, and saving a
world with either of them, or using the name in a prefab or a tool, is a
`ReflectError::NameClash` that names both. Give one another name with
`#[component(name = "..")]`, keep one out with `#[component(no_reflect)]`, or, for a
type from another crate, call `ctx.world.reflect_as::<shop::Door>("ShopDoor")`
in setup. The engine's names count too: with `.physics()` on, `Velocity`,
`Collider` and `RigidBody` are taken.

`Transform2D`, `Sprite`, `Animation`, `ParticleEmitter2D` and `Attached` are
reflected in every game already. A sprite's texture is written as the name
of its image in `assets/` (`"texture": "crab.png"`), and setting one loads the
image; a [sprite-sheet animation](tiles.md#animation) names its sheet's image
the same way. Sprites of textures made in code (`create_texture`) have no
file to name, so they're left out of saves. Whole entities with `NotSaved`
are left out of `save()` too ([levels and saves](tiles.md#levels-and-saves)).

## The methods

All of them come from `WorldReflect`, which `use ponko::prelude::*;` brings in.

| Method | Does |
|---|---|
| `reflect::<T>()` | makes `T` visible to reflection, where the derive can't |
| `reflect_as::<T>(name)` | the same under another name; renames a reflected one |
| `reflected_components()` | names of all reflected components |
| `get_json(e, name)` | one component as JSON |
| `set_json(e, name, value)` | writes it; adds it if missing; objects merge field by field |
| `remove_json(e, name)` | removes it; `Ok(true)` if it was there |
| `entity_json(e)` | all reflected components of `e`, keyed by name |
| `spawn_json(value)` | spawns from the `entity_json` format; on error spawns nothing |
| `reflect_resource::<R>()` | makes resource `R` visible to reflection |
| `reflected_resources()` | names of all reflected resources |
| `resource_json(name)` | one resource as JSON |
| `set_resource_json(name, value)` | writes it; inserts it if missing; objects merge field by field |

Merging goes into an enum too: `{ "Patrol": { "speed": 2.0 } }` changes the
speed of an `Ai` that is patrolling and keeps its other fields. Another variant
(`{ "Chase": { "target": 7 } }`) replaces the old one, so it has to be complete.

`entity_json` and `spawn_json` round-trip, so a snapshot of an entity can be
copied, saved, or sent over the wire:

```rust
# let e = world.spawn((ponko::d2::Transform::default(),));
let snapshot = world.entity_json(e)?;   // {"ponko::d2::Transform": {...}, "Health": {...}}
let copy = world.spawn_json(snapshot)?;
```

Components that aren't reflected are left out of `entity_json`.

## The JSON types

The values are `ponko::reflect::JsonValue`, and save migrations hand an
entity's components over as a `ponko::reflect::JsonMap` (a JSON object).
They are `serde_json`'s `Value` and `Map<String, Value>` themselves under
names that come with the engine: a game names them without adding
`serde_json` to its own dependencies, and values pass to and from code that
uses `serde_json` directly unchanged. `json!` (in the prelude) builds them.
The `serde_json` crate itself is `ponko::reflect::json` (`json::from_str`,
`json::to_string_pretty`, ...).

```rust
use ponko::reflect::{JsonMap, JsonValue};

# world.reflect::<ponko::d2::Transform>();
# let e = world.spawn((ponko::d2::Transform::default(),));
let snapshot: JsonValue = world.entity_json(e)?;
let components: &JsonMap = snapshot.as_object().expect("an object, keyed by name");
assert!(components.contains_key("Transform2D"));
```

Which `serde_json` stands behind them follows the compatibility promise for
re-exported crates in `STABILITY.md`; the names don't change how saves are
written. The MCP server crate has the same aliases, `ponko_mcp::JsonValue`
and `ponko_mcp::JsonMap`, plus `ponko_mcp::json!` for writing a request.
C and C++ have no counterpart to these names: the native API passes JSON
as text, and native games use their own JSON library to read it.

## Errors

Every call returns a `ReflectError` that says what went wrong:
`UnknownComponent`, `NameClash`, `NoSuchEntity`, `MissingComponent`,
`MadeInCode` (a mesh, texture or material without a file), `UnknownResource`,
`MissingResource`, or `BadValue` (with serde's message, such as
`invalid type: string "seven", expected struct Health`).

## Tips

- `#[serde(default)]` on a struct lets `set_json` add the component from a
  partial value. `Transform2D` has it.
- Reflection is for tools, not hot loops: it goes through JSON. Use queries
  inside systems.
