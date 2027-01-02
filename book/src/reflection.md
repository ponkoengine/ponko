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
Entities are `uint64_t`, which is how Rust saves an `Entity` too. A `char name[24]`
is a string, UTF-8 and up to 23 bytes long (in C the kind is
`PONKO_FIELD_TEXT + sizeof(name)`). Fields you
leave out keep what `T{}` gives them in values made from JSON, and editing a
field leaves them alone.

In C, `ponko_component_reflect(world, id, fields, count)` takes the same
list as `PonkoField { name, kind, offset }`, with `offsetof` for the
offset. The Rust side of this is `World::reflect_fields`, for components
that are registered at runtime and have no Rust type.

## What tools know of a field

The editor, agents and Blender see the fields of your components with their
types, without a list by hand: the shape is asked of the type's own
`Deserialize`, so names, skipped fields and the variants of an enum are the
ones a save has. The doc comment is the help text. What a type can't say is
an option of `#[field(..)]`:

```rust
# use ponko::prelude::*;
# use serde::{Deserialize, Serialize};
/// How the crab moves.
#[derive(Component, Serialize, Deserialize, Default)]
#[serde(default)]
struct Crab {
    /// Steps per second. Above 8 the animation looks wrong.
    #[field(range = 0.0..=10.0, unit = "m/s")]
    speed: f32,
    /// Where it looks.
    #[field(angle)]
    view: f32,
    /// Played when it snaps.
    #[field(asset = "sound")]
    snap: String,
    #[field(handle = "points")]
    patrol: Vec<Vec2>,
    mood: Mood,
    target: Option<Entity>,
}

#[derive(Serialize, Deserialize, Default)]
enum Mood { #[default] Sleepy, Angry }
```

| Option | What it says |
|---|---|
| `range = 0.0..=10.0` | What a slider goes over. Leave an end out for none: `0.0..`. |
| `limit = 0.0..=1.0` | A range that tools don't let anyone leave: an agent's `set_component` outside it is an error. |
| `unit = "m/s"` | What is counted. |
| `angle` | Saved in radians, shown in degrees. |
| `asset = "sound"` | The kind of file it names: `image`, `model`, `sound`, `prefab`, `level`, `material`, `look`, `terrain`, `skeleton`, `menu`, `theme`, `font`, `shader`, `text`, `tilemap`, `graph` or `light`. |
| `handle = "points"` | What an editor draws in the level to drag it by: a `radius`, a `point`, a list of `points` or a `box`. A `box` is a size, with the entity in the middle, or a struct with `min` and `max`; `points` are the corners of a closed shape as `Vec2` and a path as `Vec3`. All are seen from the entity, and turned and scaled with it. |
| `layers` | Each bit of the number is a layer or group that is on or off. |
| `read_only` | The game works it out; setting it does nothing. The editor shows it only of the running game. |

- These are for tools. Nothing stops your code from writing another value.
- A type with one field and no name for it (`struct Speed(f32)`) takes them too:
  `struct Speed(#[field(unit = "m/s")] f32);`.
- On a vector or a list, a range, limit or unit is for each number.
- A misspelled option is a compile error that names it.
- The first paragraph of a doc comment is used. Comments and file names stay
  out of release builds.
- `#[derive(Resource)]` takes the same comments and options, and for an event
  or a type inside a component `#[derive(Describe)]` does. (Without it, only the shape is known,
  as for `Mood` above.) Reflect an event with `ctx.events.reflect::<Died>()`.
- A field that reads any JSON and sees what fits (`#[serde(untagged)]`,
  `serde_json::Value`) is opaque to tools. For a whole type like that, say
  the shape with `world.describe_component("Name", ValueSchema::..)`.

[`ponko schema`](cli.md#ponko-schema) writes all of it to a file:

```json
{ "format": "ponko-schema", "version": 1,
  "components": [
    { "name": "Crab",
      "source": { "package": "beach", "file": "src/crab.rs", "line": 12 },
      "default": { "speed": 0.0, "mood": "Sleepy", ... },
      "schema": { "type": "object", "description": "How the crab moves.",
        "properties": {
          "speed": { "type": "number", "description": "Steps per second. ...",
                     "x-ponko-range": [0.0, 10.0], "x-ponko-unit": "m/s" }, ... } } } ],
  "resources": [ ... ], "events": [ ... ],
  "files": [ { "name": "ponko-material", "schema": ... } ] }
```

Each `schema` is [JSON Schema](https://json-schema.org). What that has no word
for is in keys that start with `x-ponko-`:

| Key | Is |
|---|---|
| `x-ponko-range` | `[from, to]`, `null` for an open end. A `limit` is `minimum` and `maximum` too. |
| `x-ponko-unit`, `x-ponko-asset`, `x-ponko-handle` | the text of the option |
| `x-ponko-angle`, `x-ponko-layers` | `true` for an angle, or for a number whose bits are layers |
| `x-ponko-order` | the fields in the order of the code, where that isn't the alphabet's |
| `x-ponko-opaque` | `true` where the shape isn't known |

`"files"` describes the engine's own files the same way: a
[material](materials.md), a [look](looks.md) and the [project](project.md).

Text with `"format": "collision-layer"` is the name of a
[collision layer](physics.md#collision-layers); its `enum` lists the game's own.

`read_only` is `readOnly`, help is `description`, and the help of an enum's
choices is `enumDescriptions`. An entity is an integer with `"format": "entity"`,
a colour written as `"#rrggbb"` is text with `"format": "color"`.

### In C and C++

A C++ component says it in the list of its fields:

```cpp
{{#include ../../examples/cpp/guide.cpp:field_notes}}
```

In C, call `ponko_world_describe_field(world, "Crab", "speed", &notes)` with a
`PonkoFieldNotes` after `ponko_component_reflect`; what is zero in it says
nothing. A new component starts as `T{}` does in C++; in C, say it with
`ponko_component_set_default(world, id, &value)`. The game writes the same file as a Rust one: run it with
`PONKO_COMPONENTS=<file>` and it does its setup without a window, writes the
file and ends. To write it from your own code, a build step or a test, call
`ponko_ctx_write_schema(ctx, path)` (`ctx.write_schema(path)` in C++) in setup.

## Resources

Game-wide state (a score, the current round, rules an agent might want to
tweak) lives in resources. Derive `Resource` and serde's traits, and the
resource is reflected by itself too:

<div class="lang-pair">
<div>

```rust
# use serde::{Deserialize, Serialize};
# use ponko::reflect::json::json;
#[derive(Resource, Clone, Serialize, Deserialize)]
struct Score { red: u32, blue: u32 }

# world.reflect_resource::<Score>(); // no game's world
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
With `Clone` derived too, it also goes [back in time](rewind.md#what-goes-back)
with the game.

`insert_resource` takes any Rust type, so the ones that can't be JSON (a nav
grid, a GPU handle) just stay unreflected. While you make the game, the first
save that leaves out a resource of yours names it, with what puts it in. Say of
one that it needn't be there, or what else is special about it:

| `#[resource(..)]` | The resource is |
|---|---|
| `no_save` | for tools, but not in saves: numbers to tune, which come from a file |
| `no_reflect` | neither for tools nor in saves: sounds, what is worked out again |
| `no_snapshot` | as it is now when the game goes back in time: what only frames change |
| `name = "Purse"` | called that in saves and tools; two types of one name need it |

```rust
# use serde::{Deserialize, Serialize};
#[derive(Resource, Clone, Serialize, Deserialize)]
#[resource(no_save, no_snapshot)] // settings.json has them
struct Settings { speed: f32 }

#[derive(Resource)]
#[resource(no_reflect)]
struct Sounds { jump: ponko::audio::Sound }
```

For a generic type, one without the derive and in a world you make with
`World::new()`, call `world.reflect_resource::<T>()` and
`world.snapshot_resource::<T>()`. A type that derives neither and was loaded with
[`load_resource`](data-files.md) isn't named: its file has it. A C++ resource is saved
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
are left out of `save()` too ([levels and saves](tiles.md#saves-of-a-level-that-doesnt-remember)).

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
| `reflect_resource::<R>()` | makes resource `R` visible to reflection, where the derive can't |
| `reflected_resources()` | names of all reflected resources |
| `resource_json(name)` | one resource as JSON |
| `describe_field(name, field, notes)` | says about a type of another crate what `#[field(..)]` says about yours |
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
