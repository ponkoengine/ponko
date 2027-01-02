# Scenes and prefabs

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS) (Ember Hop's prefabs, title scene and
> world save slots). Tests: `tests/scenes.rs`, `tests/scene_lifecycle.rs`.
> Platforms: Linux, macOS
> and Windows, headless (the workspace tests in the list of checks). Graphics:
> not involved.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

A **scene** is a whole world kept in a file: a level, a menu, a test
setup. A **prefab** is an entity (or a [tree of them](#prefabs-with-children)),
kept in a file and spawned as many times as you like: a tree, an enemy, a
cart with its wheels. Both live in
`assets/`, both are JSON (so they diff well in git), and the editor,
agents and your own code write them like any other file.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/scenes.rs:scenes}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:scenes}}
```

</div>
</div>

- `load_scene` replaces the world with the scene's entities, which keep
  their ids, so components that refer to other entities still point at the
  right ones. Resources that are [reflected](reflection.md) load too.
- `spawn_prefab` puts the prefab's position at the point you give and keeps
  its saved rotation and scale. A prefab without a `d2::Transform` gets one.
  The file is read once, then kept in memory, so spawning a thousand trees
  reads it once.
- Only [reflected](reflection.md) components go in files: reflect your
  types before loading or saving. `Transform2D`, `Sprite`, `Animation` and
  the physics components are reflected already. A sprite names its image
  (`"texture": "crab.png"`), and loading the scene or prefab loads it; so
  does a [sprite-sheet animation](tiles.md#animation), which also keeps its
  frame.
- Entities with `NotSaved` (`ponko::reflect::NotSaved`) are left out of
  scenes and saves: what the game rebuilds from its own files, such as a
  [level's tiles and colliders](tiles.md#saves-of-a-level-that-doesnt-remember).
  With 3D on, `d3::Transform` (saved as `"Transform3D"`) and `Model` are reflected too: a model names
  its mesh's glTF file (`"mesh": "tree.glb"`), loaded the same way. Scenes
  can also come from Unity ([Importing from Unity](unity.md)).
- Errors say what's wrong and change nothing: a missing scene lists the
  folders searched, and a component that isn't reflected is named.
- An image, model or sound that can't be loaded doesn't stop the scene: the
  log says which one, and pink squares, a pink cube or silence stand in for
  it. Its name is kept, so saving loses nothing, and the file takes its
  place as soon as it is there.
- The files a scene, a prefab or a save names are the game's own: a name that
  leads out of `assets/` counts as missing. Your code may open any file
  (`ctx.load_scene("/home/mara/level.json")`), and that one may name the files
  beside it.

## Saving

[The editor](new-editor.md) makes scenes and prefabs with the mouse. From
code:

`ctx.save_scene(path)` writes the world (its reflected components and
resources) and `ctx.save_prefab(entity, path)` writes an entity, without its
position, with its [children](#prefabs-with-children) if it has any. Both
write over the file in `assets/` if it's there, else create it (and its
folders). A scene file is a *level*: it
[links to its prefabs](#levels-link-to-prefabs) and changes as little as
the world did. To keep a running game as it is at this moment, save the
world instead ([Levels and saves](#levels-and-saves)). Web builds can't save files there; for the player's saves, use
save slots in [`ctx.storage`](storage.md#save-slots), which also work in the
browser.

```rust
# let palm = ctx.world.spawn((ponko::d2::Transform::default(),));
ctx.save_scene("levels/beach.json")?;
ctx.save_prefab(palm, "prefabs/palm.json")?;
```

C++: `ctx.save_scene(path)` and `ctx.save_prefab(e, path)`, which throw on
errors like the rest of the wrapper. C: `ponko_ctx_load_scene`,
`ponko_ctx_save_scene`, `ponko_ctx_spawn_prefab` and
`ponko_ctx_save_prefab`.

## Prefabs with children

A prefab can hold a tree of entities: a cart with two wheels, a driver
on the cart and a hat on the driver. `spawn_prefab` spawns all of them and
returns the root; the root gets `PrefabParts`, the list of the others, and
`despawn_prefab` removes the root with its parts.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/scenes.rs:prefab_tree}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:prefab_tree}}
```

</div>
</div>

- **Transforms are relative to the root.** A part's `Transform2D` (or
  `Transform3D`) in the file is in the root's space: spawning the cart
  turned, scaled or somewhere else puts the parts where they belong on it.
  Parts that are [attached](attachments.md) (`Attached`) then follow the
  root as usual; parts that aren't stay where they were spawned.
- **References follow the copy.** In the file each entity has an id, and
  components name each other by it: an `Attached` part's `to`, a 3D joint's
  bodies, a `SkinOf` or `AttachToJoint` skin target, or your own component
  holding an `Entity`. Every spawn gives the parts new ids, and every value
  typed `Entity` that names an entity of the prefab names the new copy.
  Plain numbers are left alone. A reference to an entity outside the prefab
  can't be found again from a copy: `save_prefab` prints which component and
  field it is, and in every copy it names `Entity::NOBODY`, which is never
  alive. Set it after spawning.
- **Saving.** `save_prefab` on a root saves the tree: its `PrefabParts`
  and everything attached to them (`Attached`, `SkinOf`, `AttachToJoint`,
  and 3D joints between two of them), transforms made relative to the
  root. Saved over the file it was spawned from, every entity keeps its id
  there, and the file's other instances in the world follow.
- **Errors change nothing**: a part with a component that isn't reflected,
  or a file that doesn't fit, spawns none of the tree.
- **Tools.** Over the [control endpoint](control.md) and MCP,
  `spawn_prefab` returns the root and its `parts`, and `despawn_prefab`
  removes a tree. C: `ponko_ctx_prefab_parts` and
  `ponko_ctx_despawn_prefab`; C++: `ctx.prefab_parts(root)` and
  `ctx.despawn_prefab(root)`.

The example `cargo run --example prefabs` rolls three carts and scraps one
whole (`HEADLESS=1` runs it without a window).

### Prefabs that include prefabs

An entity of a prefab can be another prefab: give it `"prefab"` with that
file instead of all its components. Its `"components"` then change the
included prefab's root for this use, field by field, like the
inspector's edits: the cart's wheels are the `wheel.json` prefab, each with
its own place. A field that is an enum can get another variant, written whole:
`"Collider": { "shape": { "Rect": { "size": [4.0, 4.0] } } }` makes a round
collider square and keeps the rest of it.

```json
{{#include ../../assets/prefabs/cart.json}}
```

- Included prefabs nest to any depth up to 16; a prefab that includes
  itself, directly or through others, is refused.
- `"components"` change the included prefab's root; `"remove"` lists
  components its root doesn't get here; `"parts"` changes its other
  entities, each named by its id in the included prefab's file:

  ```json
  { "entity": 2, "prefab": "prefabs/wheel.json",
    "components": { "Transform2D": { "position": [40.0, 0.0] } },
    "remove": ["Squeak"],
    "parts": {
      "3": { "components": { "Hp": 8.0 }, "remove": ["Glow"] },
      "5": { "gone": true }
    } }
  ```

  `"gone"` leaves a part out, with what is attached to it. A part of a
  prefab inside that prefab has both ids: `"4/1"` is entity 1 of the prefab
  that entity 4 includes. A component in both `"remove"` and
  `"components"` is replaced whole instead of field by field.
- Components name an included prefab's parts the same way: `"to": "2/3"`
  attaches an entity to part 3 of the wheel above, `"to": 2` to its root.
- Reordering the entities of a prefab, or adding and removing some, never
  moves a change to another part. The engine and the editor never give an
  id to a second entity of a file (`"next_id"` is there when the highest
  was removed); do the same when you write one by hand.
- A change to a part that isn't in the prefab any more does nothing, stays
  in the file and is reported on the terminal.

A prefab whose *first* entity includes another prefab is a **variant**: a
red crab that is the crab with another color, and follows it in everything
else.

```json
{ "format": "ponko-prefab", "version": 2,
  "entities": [
    { "entity": 1, "prefab": "prefabs/crab.json", "components": { "Sprite": { "color": { "g": 0.3, "b": 0.3 } } } }
  ] }
```

`save_prefab` writes these too: an instance saved to another file becomes a
variant of its prefab, and an instance among the entities it saves stays a
link.

## Levels link to prefabs

A level doesn't copy the prefabs in it. Each instance is one entity with
the prefab's file and what is different here, in the form above:

```json
{ "entity": 12, "prefab": "prefabs/crab.json",
  "components": { "Transform2D": { "position": [320.0, 64.0] }, "Crab": { "speed": 6.0 } },
  "remove": ["Shadow"],
  "parts": { "3": { "components": { "Sprite": { "z": 2.0 } } }, "5": { "gone": true } } }
```

Give the crab a new part or another color, in the editor, a text editor or
a script, and every crab of every level has it the next time the level is
loaded. The changes a level made stay.

- `load_scene` and `spawn_prefab` give the same entities: the root with
  `PrefabInstance` (the file) and `PrefabParts` (the others). `save_scene`
  finds what is different from the prefab and writes that. An instance you
  spawn in code is written the same way.
- To cut an instance loose, remove its `PrefabInstance`: it is saved whole
  from then on.
- An entity of the level can hang off a part of an instance:
  `"Attached": { "to": "12/3" }`.
- **The file changes as little as the level.** Entities keep their order
  and ids, a component is a line, numbers are short, values you typed stay
  as you typed them, and an [attached](attachments.md) entity's file has
  its offset but not the place that gives, so moving a cart moves one line.
  Loading a level and saving it writes the same bytes.
- What the engine doesn't know it keeps: `"editor"`, in the file or in an
  entity, is where the editor keeps its notes (folders, colors).
- With [hot reload](drawing.md#hot-reload) on, saving a prefab file updates
  its instances in the running game. A value the game changed on one stays.

## A level that is saved while the game runs

With [hot reload](drawing.md#hot-reload) on, a level file that is saved, in
the editor or as text, changes in the running game: what was moved, added,
taken out or given other values since the file was last read. The level doesn't
start again, and entities stay the same ones. It works for levels opened with
`load_scene`, `spawn_scene`, `enter_level` and `go_to_level`, and with the
level's look (light, sky, background) and other resources where the level is the
whole world.

- **What the game did stays.** A coin that was taken doesn't come back, and the
  player stays where they are. Where the file changed a value that the game has
  changed too, the game's stays, and a line in the log says so: a crate that
  fell isn't moved by moving it in the file. Start the level again for that.
- A file that doesn't load keeps the old level and prints why.
- What a level [remembers](tiles.md#levels-that-remember) is what the game did,
  not what the file changed.
- While a [lockstep](lockstep.md) session runs, nothing is changed: it would
  change for one player only.
- After `load_world`, a level that was opened with `load_scene` is part of the
  save, and its file isn't followed until it is loaded again.

## Levels and saves

Both are JSON of a world, for different things:

| | A level | A save |
|---|---|---|
| Written by | `ctx.save_scene`, the editor, you | `ctx.save_world`, `world.save()` |
| Read by | `ctx.load_scene` | `ctx.load_world`, `world.load()`, `ctx.load_scene` |
| A prefab instance is | a link and its changes | all its entities, as they were |
| When the prefab changes | the level has the change | the save doesn't |

A save is a full snapshot on purpose: a player's half-broken cart must
come back half-broken, whatever the next update does to `cart.json`.

Rooms the player goes back to, from level files, Tiled, LDtk or glTF, are easiest
with `enter_level`: each [remembers what happened in it](tiles.md#levels-that-remember),
also in saves. `go_to_level` is `load_scene` with that memory, for a game that
shows one level at a time.

## When a level begins

A game gets to a level in many ways: a new game, a door, "Continue", "Try
again", the editor's Play. What the level needs each time belongs in `on_level`:
where enemies can walk, a camera behind the player, music, its name on the
screen.

```rust
# use ponko::prelude::*;
# use ponko::nav::NavBakeSettings;
# fn f(game: Game) -> Game {
game.on_level(find_ways).on_level(welcome)
# }

fn find_ways(ctx: &mut Ctx, _: &LevelBegan) {
    match d3::NavMesh::bake_level(ctx, NavBakeSettings::default()) {
        Ok(mesh) => ctx.world.insert_resource(mesh),
        Err(e) => ponko::error!("nobody can walk here: {e}"),
    }
}

fn welcome(ctx: &mut Ctx, level: &LevelBegan) {
    if level.why == LevelWhy::Entered {
        ctx.ui.toast(format!("You found {}", level.path));
    }
}
```

It runs as soon as the system that loaded the level is done, so no system ever
sees a level that isn't ready. A level from a setup waits until all setups are
done.

| `why` | The level came with |
|---|---|
| `Loaded` | `load_scene`, or as the project's first |
| `Entered`, `CameBack` | `go_to_level` or `enter_level`: for the first time, or as it was left |
| `FromSave` | `load_world`, each level that was open. What the game had spawned into it is there again |
| `Joined` | the world a player gets who joins a [lockstep game](lockstep.md) that goes on. Make only what a save doesn't hold, and the same as the others |
| `Reloaded` | its file, saved while the game runs: [only what changed in it](#a-level-that-is-saved-while-the-game-runs) is new |

`level.root` is the root of a level that was entered. The same is the event
`LevelBegan`, for a system that only wants to know. With `spawn_scene`,
`spawn_level` or a prefab nothing begins: they put a piece into the level.

C: `ponko_game_on_level`. C++: `game::on_level`.

## A level beside the one that is running

`load_scene` replaces the world. `spawn_scene` adds a level file to it: the
next part of a long level, a dungeon beside the town, a room that is thrown
away afterwards.

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, hero: Entity) -> Result<(), Error> {
let cave = ctx.spawn_scene("levels/cave.json", vec2(2000.0, 0.0))?;
let crab = ctx.world.get::<SceneRoot>(cave).and_then(|level| level.entity(0)); // by its id in the file

ctx.despawn_level(cave); // all of it goes again
# Ok(()) }
```

Every entity is a new one, so the same file can be there twice, and what names
another entity of the file names its new one. All of them have
`BelongsToLevel(cave)`; one it is taken off stays when the level goes. The
level's resources and its look (light, sky, camera) don't come along: the
running world keeps its own. Load it ahead with
[`AssetGroup::scene`](loading.md#levels-with-everything-in-them), and use
`enter_level` for one that remembers what happened in it.

C++: `ponko::spawn_scene(ctx, path, at)` (`spawn_scene3d` with a
`transform3d`) and `ponko::despawn_level`. C: `ponko_ctx_spawn_scene`,
`ponko_ctx_spawn_scene3d` and `ponko_ctx_despawn_level`; finding an entity by
its id in the file is only in Rust so far.

## What a load replaces and what it keeps

A scene is a snapshot of the world, not a whole save of the game: it holds
entities with reflected components and reflected resources. Everything
else belongs to the game and lives outside the world, so a load treats it
by a fixed rule (the full table is on `Ctx::load_scene` in the API docs):

| State | After `load_scene` |
|---|---|
| Entities | The scene's, with the scene's ids. An old `Entity` may now name a different entity of the new scene. |
| Reflected resources | The scene's values; reflected ones it doesn't name, and every other resource (scores, tuning, a baked navigation mesh), stay. |
| Commands and events | Commands queued earlier in the running system are dropped; events stay readable (their entity ids are the old world's). |
| 2D and 3D physics | Old bodies leave at once; the scene's are built at the next physics step, from rest. Gravity and settings stay. |
| Nav agents, nav obstacles, buoyancy, contact modifiers | The scene's. An agent walks on along the path the save holds, if the navigation mesh is the one it was planned on, and plans afresh otherwise; one with `avoidance` joins the crowd again where it stands. |
| Water | The scene's, with its look, waves and current; it's drawn from the next frame on. The underwater effect and mirror camera of the old scene's water leave with it. |
| 3D UI panels, skeletons and other [components a save leaves out](#engine-components-a-save-leaves-out) | Gone with their entities. The keyboard focus of a 3D panel is forgotten. |
| `Attached`, `SkinOf`, `AttachToJoint`, 3D joints, `PrefabParts`, `Children` | Reflected: the scene's, naming the scene's entities. Skins and joint attachments show once their entity has a skeleton again. |
| Assets and prefabs | Stay cached; a load never unloads anything. |
| Positional sounds | A sound playing from a replaced entity stops; music and other sounds play on. |
| Light, sky, fog, weather, picture, camera | As the level's [look](looks.md) says; the look of the level before goes. What no look says is kept. |
| Screen UI, input, time, random seed | Kept. Temporal effects (TAA) forget their history, and the inspector its selection. |
| Lockstep networking | Not synchronized: in a session, load in setup or a simulation system; other loads are refused (see below). |
| [Replication](replication.md#loading-a-level) | A client's copies of the server's things are put back at once, as new entities; on the server the new world decides what replicates. The load itself isn't sent. |

A failed load (a missing scene, a component that isn't reflected) changes
none of this; only images and meshes that did load before the failure stay
cached.

### Engine components a save leaves out

Most components of the engine are saved. These aren't, so a game adds them
again after a load, for example from a component of its own that says what the
entity is. The first save that leaves one out names most of them in the log.

| Component | Why it isn't saved |
|---|---|
| `UiPanel3D` | It owns widgets that code makes. |
| 3D `Skeleton`, `Animator`, `MorphWeights`, `Ragdoll`, `StreamedLod`, `Lightmapped`, `Unbaked` | They belong to a model's data or a bake, by handles that hold for one run. |
| `GltfRoot`, `GltfNode`, `GltfAnimation`, `SpawnPoint` | They come with a glTF scene: spawn it again. |
| `TileMap`, `LevelRoot`, `LevelLayer`, `LevelObject` | They come with a level file: spawn it again. A saved prefab object [gets its `LevelObject` back](tiles.md#saves-of-a-level-that-doesnt-remember) then. |
| `TerrainTile`, and the entities of streamed ground, a water's surface and played effects | The terrain, the water and the effect make them ([derived entities](ecs.md#derived-entities)). |
| A `SpriteAnimator` whose clips, and a `SpriteMaterial` that code made | They refer to a sheet or a shader by a handle that holds for one run. A sprite material from [a file](materials.md#sprites) is saved. |
| `Line3D`, `Trail3D`, `ModelEmissive`, `ModelFade` | Looks that code sets, often every frame: saved, they would count in the lockstep checksum. |
| `Replicated`, `Replica`, `NetPose` | A network session's. |

### Loading scenes in lockstep

In a [lockstep session](lockstep.md) every peer runs the same
simulation, so a load must happen on every peer at the same tick. Two
places guarantee that: setup, which every peer runs before the first tick,
and simulation systems, which every peer runs at the same ticks from the
same inputs. Load there with `load_scene`:

```rust
// In a simulation system: every peer reaches this tick with the same world.
if ctx.time.sim_tick() == 600 {
    ctx.load_scene("levels/two.json")?;
}
```

Everywhere else a load would change one peer only, so while a session
connects or runs it is refused with an error and changes nothing: loads
from frame, late and draw systems, and the control endpoint's `scene.load` and `world.load`.
Offline, and after a session is lost, every load works as usual. The peers
still compare their worlds, so a load that only some peers make (one
behind an `if` on local state) shows up as a desync. C++
(`ctx.load_scene(path)`) and C (`ponko_ctx_load_scene`) follow the same rules.

## The files

A scene has the [save format](determinism.md) of `world.save()`, with
[links](#levels-link-to-prefabs) for its prefabs. Its entities are in the
order the editor shows them, children of one parent too, and `load_scene`
gives a parent its `Children` in that order. A key the engine doesn't know,
of the file or of an entity, stays when the scene is saved again: the editor
keeps its folders under `"editor"`, and they are nothing in the game.

```json
{{#include ../../assets/levels/beach.json}}
```

A prefab of one entity lists its components (format version 1):

```json
{{#include ../../assets/prefabs/palm.json}}
```

Fields left out take their defaults (here the palm's position and scale).
A prefab with children is version 2: an `"entities"` list, root first,
each with an `"entity"` id that the others' components use to name it
(the cart above).
