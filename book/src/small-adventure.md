# A small 3D adventure, from `ponko new` to the download

> **Maturity: [tested](maturity.md).** Game: none (the page's own game).
> Tests: `tests/small_adventure.rs`. Platforms: Linux, macOS and Windows,
> headless (the workspace tests in the list of checks). Graphics: not covered
> by an image test of its own. Missing: a reference game that uses it.

A weekend's game on one page: a title, two levels, something to use, somebody
to fight, menus, sound, a save, and a download to give to friends. Each step
adds one file, and the game runs after every step.

![The finished game: the title over the meadow](images/small-adventure-title.jpg)

The [3D tutorial](tutorial-3d.md) explains the single calls more slowly, and a
[starter kit](kits.md) is a bigger game to change. This page is the way in
between: the parts of a whole game, and the order in which they go together.

**Rust only.** The [C and C++ API](c-cpp.md) has the same features, but this
page has no C++ version.

## The ten names that carry it

| | What it does here | Chapter |
|---|---|---|
| level and prefab files | Everything that stands in the world | [Scenes and prefabs](scenes.md) |
| `Character` | Walks, slides along walls, falls | [3D physics](physics3d.md#a-walking-character) |
| `CharacterAnimator` | Plays a model's clips by name | [Animated characters](3d-animation.md#a-character-and-its-clips) |
| `ThirdPersonCamera`, `CameraTarget` | Stays behind the player | [Camera rigs](3d-camera.md#camera-rigs) |
| `Usable`, `Uses`, `Used` | "`E` Open", and what comes of it | [Doors, chests and people](cookbook/gameplay.md#doors-chests-and-people) |
| `NavMesh`, `NavAgent` | Enemies find their way | [3D navigation](navigation3d.md) |
| `state`, `state_screen_file` | Title, playing, paused, lost, won | [Game states](states.md), [Menus as files](ui-files.md) |
| events | Rules say what happened, sounds follow | [Events](events.md) |
| `go_to_level` | The next level, and back | [Levels and saves](scenes.md#levels-and-saves) |
| `save_world`, `load_world` | The save | [Saves](storage.md) |

## 1. A new project

```sh
cargo install ponko_cli
ponko new my_adventure --3d
cd my_adventure
```

This page needs Ponko 0.3. Until that is out, take the engine's `main` branch:
`cargo install --git https://github.com/ponkoengine/ponko ponko_cli`, and
`--git https://github.com/ponkoengine/ponko` behind `ponko new`.

In `Cargo.toml`, add `"navmesh"` to the engine's features, beside
`"physics3d"`: that is for the enemies.

The template's spinning cube isn't used here. Take it out, and get this page's
levels, menus and models from the engine's repository:

```sh
rm -r assets/levels assets/settings.json assets/input.json tests/game.rs
git clone --depth 1 https://github.com/ponkoengine/ponko ../ponko
cp -r ../ponko/assets/adventure assets/
mkdir assets/shard_grove
cp -r ../ponko/assets/shard_grove/{warden.glb,crawler.glb,sounds} assets/shard_grove/
```

Write this as `assets/project.json`, the [project file](project.md):

```json
{
  "format": "ponko-project",
  "version": 1,
  "title": "My adventure",
  "id": "com.example.my-adventure",
  "start": "adventure/levels/meadow.json",
  "window": { "size": [1280, 720] },
  "physics": { "gravity": [0, -9.81, 0] },
  "input": "adventure/input.json"
}
```

**What is where.** One file a topic, as the game grows:

| File | Holds |
|---|---|
| `src/lib.rs` | `game()`, the states, what the player has done so far |
| `src/parts.rs` | The components that level files put on things |
| `src/player.rs`, `things.rs`, `enemies.rs`, `menus.rs`, `sounds.rs`, `saves.rs` | The rules, one plugin each |
| `assets/adventure/levels`, `prefabs`, `materials` | The world |
| `assets/adventure/ui`, `input.json` | The menus and the keys |

`src/main.rs` stays as the template wrote it. `src/lib.rs` begins with:

```rust
{{#include ../../examples/small_adventure/lib.rs:head}}
```

Then comes a line for each file the next steps write (`pub mod parts;` is the
first), and:

```rust
{{#include ../../examples/small_adventure/lib.rs:run}}
```

`Run` goes along from level to level and into the save, as a resource stays
when the level changes. `Happened` is for the sounds in [step 7](#7-sound-and-sparks).

## 2. The parts of the world

The levels are files, so what stands in them has to be a component that a file
can name. All of them together, in `src/parts.rs`:

```rust
{{#include ../../examples/small_adventure/parts.rs:parts}}
```

A prefab puts such a part together with the engine's own. This is the key, a
stone with a golden ring on it and a light:

```json
{{#include ../../assets/adventure/prefabs/key.json}}
```

- The first entity is the thing itself. The others are
  [attached](attachments.md) to it, and go when it goes.
- Everything is made of `shape:` meshes. Build a level from boxes first, and
  put models in their place once it is fun: a prefab is changed in one file, and every
  tree in the game is a new one.

A level names prefabs and says where they stand, one line each:

```json
{ "entity": 2, "prefab": "adventure/prefabs/key.json", "components": { "Transform3D": { "position": [-13, 0, -3] } } }
```

You don't write these by hand: `ponko editor` opens `levels/meadow.json`, and
things are dragged to where they belong ([the editor](new-editor.md)). The
fields of your own components are there too, the circle of `notice` as a ring
on the ground.

## 3. Walk around

`src/player.rs`:

```rust
{{#include ../../examples/small_adventure/player.rs:player}}
```

There is no code that makes the player: the level has a `prefabs/player.json`,
and the systems look for the one with a `Player`. So the player can stand
somewhere else in each level. `on_level` is called when a level begins,
whichever way the player got there: this one puts the camera behind them, and
later ones find the ways of the enemies and save the game.

Now `game()` at the end of `src/lib.rs`. This is how it looks when the page is
done. Begin with the lines up to `.plugin(player::Players)` and with
`Screen::Playing` as the first state; the other plugins come with their steps,
each with its `pub mod` at the top. In your project it is
`ponko::project!()` without a path.

```rust
{{#include ../../examples/small_adventure/lib.rs:game}}
```

`cargo run`, and there is a meadow to walk in.

![The player in the meadow, with trees, a wall and a gate](images/small-adventure-walk.jpg)

## 4. Something to use, and a second level

The prefabs of the key, the gates and the crystal have a `Usable`, and the
player has `Uses`. With these two the engine does the rest: it picks the nearest,
shows "`E` Take the key" over it, and sends `Used`. What then happens is yours,
in `src/things.rs`:

```rust
{{#include ../../examples/small_adventure/things.rs:things}}
```

And the way to another level, in `src/lib.rs`:

```rust
{{#include ../../examples/small_adventure/lib.rs:enter}}
```

`go_to_level` remembers the level that is left. Come back through the yard's
gate: the key is still gone, and you stand where you went out. Only
`forget_levels`, for a new game, puts everything back.

![A prompt with the key E over the golden ring](images/small-adventure-use.jpg)

## 5. Somebody to fight

The crawlers' prefab has a `NavAgent`. The engine moves it along the
navigation mesh, and the game says where to. `src/enemies.rs`, first half:

```rust
{{#include ../../examples/small_adventure/enemies.rs:crawlers}}
```

The second half is the fight: the pulse, a bite, and who is thrown back.

```rust
{{#include ../../examples/small_adventure/enemies.rs:fight}}
```

Nothing here has a hit box. In a small game "near enough" is a distance, which
is one line and never misses by a frame.

![A pulse hits a crawler beside the stone with the key](images/small-adventure-fight.jpg)

## 6. Menus

Five screens, each a file in `assets/adventure/ui`. The title:

```json
{{#include ../../assets/adventure/ui/title.json}}
```

`src/menus.rs` ties each to its state, and says what the buttons do:

```rust
{{#include ../../examples/small_adventure/menus.rs:menus}}
```

Now the first state is `Screen::Title`. "Continue" isn't there yet: its
`{saved}` has no value.

![The pause menu over the yard at night](images/small-adventure-paused.jpg)

## 7. Sound and sparks

All rules so far send a `Happened`, and none plays a sound. So one file has all
of it, `src/sounds.rs`, and can be changed without reading a rule:

```rust
{{#include ../../examples/small_adventure/sounds.rs:sounds}}
```

Nothing makes a game better for less work than this step.

## 8. Saving

A save is the whole world as it is, what the levels remember, the `Run` and
the state, so there is nothing to collect. `src/saves.rs`:

```rust
{{#include ../../examples/small_adventure/saves.rs:saves}}
```

That was the last plugin. The game is complete.

![The yard at night, with the crystal at its end](images/small-adventure-yard.jpg)

## 9. Test it

The same game runs without a window, hundreds of times faster, with keys
pressed on given ticks ([Headless runs and testing](headless.md)). In
`tests/game.rs`, after `use my_adventure::{Run, Screen, game, parts::*};`:

```rust
{{#include ../../tests/small_adventure.rs:play}}
```

The whole adventure, from the title to the crystal, in less than a second:

```rust
{{#include ../../tests/small_adventure.rs:whole}}
```

[`tests/small_adventure.rs`](../../tests/small_adventure.rs) also loses,
tries again, goes back to the meadow and pauses.

## 10. Give it to somebody

```sh
ponko package          # for this computer, in target/package/
ponko package --web    # a folder for any static web host
```

[Packaging any game](packaging.md#packaging-any-game-ponko-package) has the
icon, the other systems and what Windows and macOS say about a download from
somebody they don't know.

## What usually goes wrong

| What you see | Why |
|---|---|
| "no reflected component named `Gate`" when a level loads | The level names a part that the code doesn't have: a typing mistake, or its module isn't in `lib.rs` yet |
| Enemies stand still | No `NavMesh` in this level. It isn't in a save: bake it in `on_level`, which is called after a load too |
| Enemies walk through a wall | The wall has no collider. What only a picture shows isn't there for physics or navigation |
| Something spawned in the level isn't there when the player comes back | What the game spawns goes with the level, unless it has the level's [`BelongsToLevel`](tiles.md#levels-that-remember) |
| The save loads, but hearts or keys are wrong | The resource isn't in the save: `ctx.world.reflect_resource::<Run>()` in a setup |
| "Continue" opens the pause menu | The save was made in the pause menu, and the state is a part of it. Save while playing, or set the state after the load |
| The camera flies across the new level | `camera.snap()` in `on_level` |
| The player runs on behind a menu | A system without `.run_if(in_state(Screen::Playing))`, or a state without `.pause_in` |

## Where next

- More levels are more files, and a `Gate` that leads there.
- Another enemy: a component in `parts.rs`, a system in `enemies.rs`, a prefab.
- Somebody who talks: [Sequences](sequences.md) and [Captions](captions.md).
- Models of your own: [From Blender to the game](blender.md).

### The same game in first person

The steps and files stay. What changes is the player, and the
[first-person kit](kit-first-person.md) shows each of these working:

- `FirstPersonCamera` in place of the `ThirdPersonCamera`
  ([Camera rigs](3d-camera.md#camera-rigs)). `Uses` then takes what the player
  looks at, and its prompt needs the eyes where they are: when the player
  crouches, the rig's height goes down too.
- What the player holds is a `HeldItem`, drawn so that it never sticks in a
  wall ([Held items](3d-camera.md#held-items-in-first-person)). A torch is a
  `SpotLight` with shadows.
- At night in a house, a lamp without shadows shines through the walls. Give
  the few that matter shadows, and switch off those in rooms nobody sees.
