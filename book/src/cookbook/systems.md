# Bigger systems

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_systems.rs` runs every recipe, and all of them together
> with a save in the middle; `tests/bags.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not involved.

What makes a game out of a prototype: a bag, a shop, a quest log and what the game remembers. The engine moves the stacks of a bag; the rest differs too much from game to game to be a part of it, so these are longer than the other recipes. Copy them and change them. Each is under a hundred lines, and they fit together: the [last one](#all-together) puts them into one game.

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

`Bag` and `Items` come with the engine in Rust. `name`, `picture` and `stack` (99 without it) are what it uses; everything else about an item is for your game, `items.value::<u32>("key", "price")`. A bag is plain data, a resource or a component, and moves whole stacks or parts of them:

| | |
|---|---|
| `bag.add(items, "wood", 5)` | fills begun stacks, then empty slots; returns how many didn't fit |
| `bag.room_for(items, "wood")` | how many more would |
| `bag.count("wood")`, `bag.has_all(&[("wood", 10), ("stone", 10)])` | what is there |
| `bag.take("wood", 5)`, `bag.take_all(&[("wood", 10), ("stone", 10)])` | takes all of it, or nothing and returns `false`: what a recipe costs |
| `bag.move_to(items, 0, 3)`, `bag.exchange(items, 0, &mut chest, 3)` | joins the same item as far as there is room, and swaps others |
| `bag.send(items, 0, &mut chest)` | into any slots of the other bag |
| `bag.halve(0)`, `bag.tidy(items)` | half of a stack into an empty slot; joined and sorted |

An item that the game no longer has stays in its slot, can be moved, and counts again when it is back in the file; the log says once which it was, and `bag.unknown(items)` lists them. With [hot reload](../data-files.md) on, a saved `items.json` changes the running game. A level file can have chests with something in them, `"Bag": { "slots": [{ "id": "coin", "count": 20 }, null] }`, and items from a [spreadsheet](../tables.md) can be collected into `Items`.

In C++ you copy the bag and change it.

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

`ctx.ui.bags` fills the lists and does what the player does in them, for one bag or several on one screen:

- **Dragging** moves, joins or swaps, also from one list to another. With a controller confirm picks a stack up, the arrows choose a slot in any of the lists and confirm lets go; cancel puts it back.
- **A click on a slot**, or confirm twice, sends the stack to the other bag: the slot's `"action": "send"`. With one bag on the screen, `ctx.ui.action_row(screen, "slots/send")` is yours: eat it, hold it, [sell it](#a-shop).
- **The button** with `"action": "split"` halves a stack.

It returns `true` when something moved, for a sound. A slot's file has the values `full`, `name`, `picture`, `count`, `many` and whatever else is in `items.json`, such as `price`; `ctx.ui.bags_with` adds more, which slot of a tool bar is in the hand, say. An item that the game no longer has shows as "?".

In C++ a chest is a second list in the same file and more slots: ask for `dropped_row(screen, "slots", "chest")` too.

## A shop

```rust
{{#include ../../../tests/cookbook_systems.rs:shop}}
```

The goods are a list like any other, with a button in each row, and the bag below is `ctx.ui.bags` again. Coins are items too, so they are in the save, in chests and in loot without a line for it. A recipe for crafting is the same with `take_all`.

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
