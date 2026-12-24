# Levels and objects

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_world.rs` runs every recipe. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved.

Loading a level, two rooms and a door, a loading screen, spawning a prefab, attaching one entity to another and drawing debug shapes.

## Load a level from a Tiled map

`spawn_level` builds tiles and colliders and gives every Tiled object an entity. The recipe says once what the objects of a class become: where the hero starts, and each coin.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:load_level}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:load_level}}
```

</div>
</div>

## Two rooms and a door

`enter_level` spawns a level that remembers what happens in it, and `leave_level` takes it away: whoever comes back finds the taken coin gone and the chest open. What is remembered is what is reflected, `Chest` here (in Rust `Serialize` and `Deserialize` are enough). World saves hold the memory of every room and which one is open, so [save and load](sound-and-saves.md) need nothing more. Something the game drops in a room stays there when it gets `BelongsToLevel(room)` (C++ `set_level`).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:rooms}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:rooms}}
```

</div>
</div>

## Load a level behind a loading screen

`AssetGroup::scene` reads a level file and everything it names on worker threads, and the bar keeps moving. Once all of it is there the state changes and `load_scene` opens the level without reading a file. For a Tiled or LDtk map use `AssetGroup::level` and `spawn_level_with` or `enter_level` the same way. More about [loading screens](../loading.md).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:loading_screen}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:loading_screen}}
```

</div>
</div>

## Spawn a prefab

Three crabs from one file, each turned its own way. Components in files must be reflected first; after that the file is data, and `get_mut` changes this copy only.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:prefab}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:prefab}}
```

</div>
</div>

## Attach one thing to another

An `Attached` entity follows its parent at an offset and goes when the parent goes. You add no system for it.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:attach}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:attach}}
```

</div>
</div>

## A map that fills in

The land is black until the hero has been near it, and stays visible from then on. A [minimap](../viewports.md#a-minimap-with-icons) shows the same, and the known places are in the save. For walls that hide things and enemies in the dark, see [Fog of war](../fog.md).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:unknown_land}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:unknown_land}}
```

</div>
</div>

## Draw what the AI is thinking

Circles, arrows and text over the world, for you and not for the player. Shapes last until the system runs again, and only show in debug builds.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_world.rs:debug_draw}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:debug_draw}}
```

</div>
</div>
