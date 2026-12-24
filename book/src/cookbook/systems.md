# Bigger systems

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_systems.rs` runs every recipe, and all of them together
> with a save in the middle. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not involved.

What makes a game out of a prototype: a bag, a quest log and what the game remembers. They differ too much from game to game to be a part of the engine, so these are longer than the other recipes. Copy them and change them. Each is under a hundred lines, and they fit together: the [last one](#all-together) puts them into one game.

They share three habits:

- **What there is** is in a data file, **what the player has** is in a resource that is saved. The resource names things by their id, never by their place in the list, so a save still loads after you added, sorted or removed items.
- **The menus are [files](../ui-files.md).** The recipe fills them and asks what the player did.
- **Rust saves a list as it is. C++ describes the fields of plain structs**, and those hold no lists: there each slot, flag and quest is an entity of its own. The data is a table in the code, which the JSON library of your game can fill from the same files.

## A bag with slots

`village/items.json` says what there is:

```json
{{#include ../../../assets/village/items.json}}
```

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_systems.rs:bag}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:bag}}
```

</div>
</div>

An item that the game no longer has stays in its slot, can be moved, and counts again when it is back in the file. With [hot reload](../data-files.md) on, a saved `items.json` changes the running game.

## The bag on the screen

The menu is a grid of slots, `village/bag.json`, with `village/slot.json` for each of them. A slot says what can be done with it:

```json
{{#include ../../../assets/village/slot.json}}
```

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_systems.rs:bag_screen}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:bag_screen}}
```

</div>
</div>

Dragging moves, joins or swaps. With a controller confirm picks a stack up, the arrows choose a slot and confirm lets go; cancel puts it back. A chest is a second list in the same file and a second `Bag`: ask for `dropped_row(screen, "slots", "chest")` too.

An item that the game no longer has shows as "?".

## Loot that doesn't fit

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_systems.rs:loot}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:loot}}
```

</div>
</div>

A full bag leaves the rest on the floor, and the hero takes it as soon as there is room. To drop something when an enemy dies, spawn a `Loot` where the [damage recipe](gameplay.md#drop-loot-when-something-dies) says it died. With [rooms](world.md#two-rooms-and-a-door) give it `BelongsToLevel(room)` too, and it lies in that room until somebody takes it.

## Flags for the whole game

"Has the player met the smith?" belongs to no entity: the smith may be in a level that isn't loaded. A set of names is enough.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_systems.rs:flags}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:flags}}
```

</div>
</div>

Keep the names in one place. A slip in a data file is a quest that can't be finished, which nobody sees until a player gets there: `check_flags` says so at the start. `use_things` reads the event of ["Press E"](gameplay.md#doors-chests-and-people).

What happened to one thing of a level, a chest that is empty, needs no flag: [levels remember that](world.md#two-rooms-and-a-door).

## A quest log

`village/quests.json` has the steps. Each waits for one thing:

```json
{{#include ../../../assets/village/quests.json}}
```

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_systems.rs:quests}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:quests}}
```

</div>
</div>

- **A step that is fulfilled when it begins** is done at once, and so may be the next one: what is in the bag and which flags are set is looked up, not counted from events.
- **Kills count from the step on.** Two in one tick count twice, because each is an event.
- **A quest that got shorter** in an update is done for a player who was further. One that is gone keeps its line in the save and does nothing.
- `quest_line` keeps `village/quest.json` open as a HUD, and its panel hides when there is nothing to say.

## All together

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_systems.rs:village}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:village}}
```

</div>
</div>

[Saving and loading](sound-and-saves.md#save-and-load-the-game) needs nothing more: `ctx.save_world` takes the bag, the flags and the progress along with the level.
