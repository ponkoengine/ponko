# From Blender to the game

> **Maturity: [tested](maturity.md).** Game: Shard Grove's glTF level and
> characters, headless only. Tests: `tests/gltf_scenes.rs`,
> `tests/gltf_animations.rs`, `tests/gltf_extensions.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not involved.
> Missing: Shard Grove's package played on each OS.

Build a level in Blender, give its objects a few custom properties, save,
and spawn it in the game: every object becomes an entity in its place, with
its look, its light, its collider and your own components, read from the
properties. Save again while the game runs and the level updates in place.

1. **Put the add-on into Blender**, once:
   ```sh
   ponko blender install
   ```
   It finds Blender (3.6 or newer; `--blender <path>` names one) and says
   where the add-on went. Run it again to update.
2. **Save the `.blend` in the game's folder**, anywhere below the folder
   with `assets/` and the `Cargo.toml` (or `CMakeLists.txt`). The first time
   the add-on asks which file below `assets/` to export to.
3. **Run the game** and spawn that file. From then on Ctrl+S in Blender is
   all it takes.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/gltf_scenes.rs:courtyard}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:courtyard}}
```

</div>
</div>

The file is [`assets/levels/courtyard.gltf`](../../assets/levels/courtyard.gltf),
written by hand: one cube mesh placed as the ground, a crate, a pillar and
a door that slides, a spawn point and a lantern. A glTF file spawns as a
[prefab](scenes.md) does, with `ctx.spawn_prefab(path, at)` (`at` a `Vec3`
or a `d3::Transform`), and makes

- a **root** entity with a `GltfRoot` (C: the root you get back) whose
  `Transform` places the whole file: spawn it twice in two places, or move
  the root and everything follows;
- an entity for **every node** of the file's scene, attached to its
  parent ([the hierarchy](hierarchy.md)), with its `Transform`, a
  `GltfNode` (its name, its path such as `"Gate/Door"`, and all its custom
  properties, yours included) and a `Model` of its own mesh with the file's
  materials;
- its **light**: a Blender point or spot light becomes a `PointLight` or
  `SpotLight` on the node's entity; a sun sets the scene's sun
  ([Light and shadows](3d-light.md#light-and-shadows));
- its **clips**: a `GltfAnimation` on every node that an animation moves,
  and a skeleton on every skinned mesh, `MorphWeights` on every mesh whose
  shape keys are animated ([Things that move](#things-that-move));
- and what its `ponko:` **custom properties** ask for (below).

Find nodes with `GltfRoot::entity("Gate/Door")` (a path, or just a name),
by their `GltfNode`, or by the components the properties put on them.
`ctx.despawn_prefab(root)` removes the scene and its entities.

Every spawn of one file shares the file's meshes and materials: a file of
three meshes spawned a hundred times holds three meshes (1,488 bytes by
the engine's own count, `ctx.asset_inventory()`), where each spawn used
to make its own (300 meshes, 148,800 bytes). They are freed with the last
scene of the file, and when a world load replaces the scenes; a mesh
`load_mesh` holds from the same file keeps the materials.

`GltfRoot::spawn(ctx, path, at, options)` spawns with
options (below). What a file has that a scene doesn't use is said in one
line when the file is first spawned:

```text
ponko: levels/yard.glb: not used: 2 cameras (read them with load_cameras)
```

Cameras are read with `ctx.gfx.load_cameras(path)`
([glTF extensions, lights and cameras](3d-models.md#gltf-extensions-lights-and-cameras)).

## The add-on

`ponko blender install` puts a small add-on into Blender. The **Ponko** tab
of the 3D viewport's sidebar (N) has all of it:

- **Export**: the file below `assets/` the scene goes to, whether saving
  exports it, and an **Export** button. Under it is what the last export did:
  when, how long it took, and every problem it found in the properties, with
  a button that selects the object. Both settings are kept in the `.blend`,
  for each of its scenes; the scene you are in is the one exported.
- **Properties**: the `ponko:` properties of the selected object. **Add Ponko
  property** offers every key the game reads, with its description,
  searchable: the convention's keys first, then your reflected components.
  A new property starts with a value that fits, a component's as JSON text
  (`{"hp": 0}`). What doesn't fit is said under it, in the engine's words
  (`"ponko:colider": no property is called "colider"; did you mean
  "ponko:collider"?`). The same panel is in **Object Properties**.

Saving comes first: when an export fails, the `.blend` is saved, the panel
says what went wrong, and the file in `assets/` stays as it was. The game
never sees half a file, and a file that comes out the same isn't touched.
Autosaves and **Save Copy** don't export. If exporting takes longer than
three seconds, turn off **Export when saving** and use the button.

The export has the settings the engine wants: one `.glb` with custom
properties, lights, cameras, animations (each clip starts at its first key),
modifiers applied, +Y up and four bone influences. Hidden objects are exported too, so collision shapes with
`ponko:hidden` can be out of your way. Blender can't export an object's
modifiers together with its shape keys: an object with both arrives with its
shape keys, and the panel says that its modifiers were left out (an Armature
modifier works with both).

**Several files from one `.blend`.** Select a collection and press **a file of
its own**: it gets the custom property `ponko:file` (`props/barrel.glb`), and
it and the collections in it are exported to that file, while the rest goes
to the scene's. With Blender 5 the collection's **Instance Offset**
(**Collection Properties → Instancing**) is the origin of its file, so
barrel, crate and chest can stand side by side. An instance of the
collection in the level is part of the level.

**The properties come from the game.** A debug run of the game writes them,
with every component it reflects, to `target/ponko-schema.json` once its
setup ran, and the add-on reads that file again when it changes: a new
component is in the list after the next run. (`Game::hot_reload(false)` turns
this off with the rest of hot reload.)

The add-on is in
[`crates/ponko_cli/blender`](../../crates/ponko_cli/blender).
`ponko blender install --zip ponko.zip` writes it as a file to install by
hand, and a script can export without a window:

```sh
blender --background yard.blend --python-expr "import bpy; bpy.ops.ponko.export()"
```

## The properties

Keys the engine reads start with `ponko:`. Other keys are yours: they stay
in `GltfNode::extras` for your systems (and `ponko_gltf_node_extras` in C)
and nothing checks them. A script or a hand-written file can also put the
same keys, without the prefix, in one object under the key `ponko`
(`{"ponko": {"collider": "box"}}`).

| Key | Value | Makes |
|---|---|---|
| `ponko:<Component>` | the component's JSON: an object, or text holding JSON | that [reflected](reflection.md) component, as a scene file would write it (`ponko:Health` = `{"hp": 5}`) |
| `ponko:collider` | `box`, `sphere`, `capsule`, `cylinder`, `hull`, `trimesh`, `children` | a `Collider` fitted to the node's mesh (with the `physics3d` feature): the box around it, the ball around that box, an upright capsule or cylinder filling it, its convex hull, or its triangles. The node's scale is in the shape. `children` makes one collider of the shapes under the node ([a table](#a-table-one-collider-of-several-shapes)) |
| `ponko:body` | `fixed` (default), `dynamic`, `kinematic` | the collider's `RigidBody`. Moving bodies aren't attached to their parent: the physics moves them |
| `ponko:sensor` | true / false | a sensor collider: reports overlaps, blocks nothing |
| `ponko:collision_layer` | the name of a layer | what the collider is ([collision layers](physics.md#collision-layers)); the add-on offers the game's names |
| `ponko:surface` | a word: `wood`, `metal` | [What it is made of](physics3d.md#what-things-are-made-of), for shots and steps, in place of its materials' names |
| `ponko:layers` | a layer 0–31, or a list of them | `RenderLayers` for its model ([several cameras](viewports.md)) |
| `ponko:hidden` | true / false | no `Model`: a collision or navigation stand-in |
| `ponko:spawn` | a name, or true for the object's name | a `SpawnPoint` there instead of a model |
| `ponko:prefab` | a prefab file | that [prefab](scenes.md) spawned in the node's place instead of its mesh |
| `ponko:lod` | screen heights, most detailed first: `[0.3, 0.08, 0.02]` | a `LodGroup` whose levels are the object's children with meshes, by name (`Tree_LOD0`, `Tree_LOD1`, ...) ([Levels of detail](3d-quality.md#levels-of-detail)); its collider comes from the first level; `load_mesh_levels` reads the same group as levels of the whole model |
| `ponko:navmesh` | true / false | whether its mesh is walkable ground for [navigation meshes](navigation3d.md). Not given: meshes of fixed bodies and of nodes without a body are, moving bodies, sensors, spawn points, prefabs and what a clip moves aren't |
| `ponko:shadows` | true / false | whether its point or spot light casts shadows |
| `ponko:play` | a clip's name, or true for the first | that clip playing over and over on it and what is below it ([Things that move](#things-that-move)) |
| `ponko:play_once` | a clip's name, or true for the first | the same, once: it stays at the clip's end |

Blender's property types fit these: text for names and files, numbers for
layers, a Boolean for switches, a Float array (**Edit Property → Type:
Float Array**) for `ponko:lod`. Text that holds JSON is read as JSON
(`[1, 3]`, `{"hp": 5}`), so a String property can hold anything,
including a whole component.

A `ponko:` key that isn't one of these must name a
[reflected](reflection.md) component: one that derives serde's traits.

## Things that move

What you animate in Blender plays in the level. Each action becomes a clip
of its name, and a clip plays on an object when a property or code says so.

**A windmill turns.** Key the blades' rotation, name the action `turn`, and
add `ponko:play` to the blades (the add-on fills in the name). That is all:
they turn from the moment the level is spawned.

For a turn without a hitch, the last key is the first one again (0° on
frame 1, 360° on frame 97), and the keys' interpolation is linear.

**A door opens.** Put the door's origin on its hinge, key it from shut to
open, name the action `open` and give the door `ponko:collider`. Code plays
the clip by name:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/gltf_animations.rs:courtyard_door}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:courtyard_door}}
```

</div>
</div>

`play_once_backwards` shuts it from where it is, so a door that changes its
mind halfway turns round. While it moves it is a kinematic body: it pushes
what stands in its way and carries what stands on it, as a lift does.

**A guard breathes.** Place the character with its armature in the level,
name the action `idle`, and add `ponko:play` to the armature. The mesh is
posed by its bones. What is parented to a bone in Blender, a lantern in his
hand, moves with it. Characters that walk about and mix clips are better
loaded with `load_mesh` and driven by an [`Animator`](3d-animation.md#animation-clips);
a prefab (`ponko:prefab`) puts them in the level.

`GltfAnimation` has `play`, `play_once`, `play_once_backwards`, `stop`,
`speed`, `time`, `set_time`, `duration`, `playing`, `finished` and `clips()`,
the names there are. A clip belongs to the objects it moves:

- Played on one object it moves that object and what is below it. Played on
  their parent, or on the scene's root, it moves everything it has keys for.
  Actions or NLA tracks of one name on several objects are one clip.
- When two clips run above an object, the one closest to it wins.
- A running clip sets what it has keys for (place, rotation, scale, shape
  keys); what your systems write there is overwritten. The rest is yours: a
  shape key that no clip moves can be set in `MorphWeights`.
- Clips of objects run in the simulation, before its systems, also on a
  server without a window, and wait while the 3D physics is paused. Skinned
  meshes are posed, and shape keys set, each frame.
- `Disabled` holds an object's clip where it is.
- The physics keeps moving a `ponko:body` of `dynamic`, and a prefab stays
  where it is put: a clip on one of them is named as not used. A collider
  keeps its size when a clip scales its object.
- With hot reload, a clip that plays goes on at the same time in the new
  file. If its name is gone, it stops with a line that says so.
- A saved game keeps which clip plays and how far it is, so an open door is
  open again.

A name no clip has is an error at the spawn when a property asks for it, and
a line with the closest names when code does.

## A table: one collider of several shapes

A hull closes every hollow: a table with `hull` is a block nothing rolls
under, and triangles only work for what never moves. Give the table simple
shapes instead, as objects under it:

| Object | Custom properties |
|---|---|
| Table | `ponko:body` = `dynamic`, `ponko:collider` = `children` |
| ├ Top_col | `ponko:collider` = `box` |
| ├ Leg1_col ... Leg4_col | `ponko:collider` = `box` |

![A table and, beside it, the five boxes it collides with: one for the top and one for each leg](images/table-collider.svg)

The five boxes are one collider of the table: it stands on its legs, a ball
rolls through under it, and pushed over it falls as one thing. The shapes
only collide. They aren't drawn and get no entity, so their looks don't
matter; the table is drawn from its own mesh, or from objects under it
without a shape.

- **Which objects count:** all under the table, at any depth, with a
  `ponko:collider`. One with a `ponko:body` of its own (a drawer that slides
  out) is a body of its own, with everything under it.
- **Names instead of properties**, as other engines have them: `UCX_Leg` is
  a hull, `UBX_Leg` a box, `USP_Leg` a sphere and `UCP_Leg` a capsule;
  `Leg-convcolonly` is a hull and `Leg-colonly` triangles (a hull under a
  `dynamic` body). They count only under a node with `children`.
- **Turned, scaled and mirrored** shapes fit where you see them in Blender.
- **Weight** comes from all shapes together. `ponko:sensor` and the layers go
  on the table; a shape takes only `ponko:collider`.
- **`trimesh`** as one of the shapes works for a body that isn't `dynamic`;
  all of them become triangles then.

## Mistakes are errors with suggestions

A misspelt key, a component that isn't reflected, or a value of the wrong
kind stops the spawn with an error that names the file, the node and the
closest names the engine knows, and spawns nothing:

```text
ponko: levels/courtyard.glb: node "Crate": "ponko:colider": no property is called "colider"; did you mean "ponko:collider"?
ponko: levels/courtyard.glb: node "Crate": "ponko:collider" is "cube"; it takes one of box, sphere, capsule, cylinder, hull, trimesh, children
ponko: levels/courtyard.glb: node "Crate": "ponko:Helth": no reflected component is called "Helth"; did you mean "ponko:Health"?
```

The kind is `ErrorKind::Decode` for the convention, `ErrorKind::Json` for a
component value that doesn't fit its type, and `ErrorKind::NotFound` for a
missing file or prefab; the error's `path` is the glTF file.

## By hand, without the add-on

Blender's own exporter does it too, a few clicks each time:

1. Select an object, open **Object Properties** (the orange square), and
   under **Custom Properties** press **New**. Edit the new property (the
   gear): its **name** (`ponko:collider`), its **type** (String, Integer,
   Float, Boolean) and its **value** (`box`).
   Put properties on the **object**, not on its mesh data: the exporter
   writes an object's custom properties into its node, and the engine
   reads nodes. (Mesh and material properties go to the glTF mesh and
   material, which the engine doesn't read for this.)
2. Name the objects you want to find from code. Blender keeps object
   names unique in a file, so a node's path (`Gate/Door`: its parents'
   names and its own) names the same object export after export.
3. **File → Export → glTF 2.0** with:
   - **Include → Data → Custom Properties** on. Without it the exporter
     writes no `extras` and the file is plain geometry.
   - **Include → Data → Punctual Lights** on, for the lights
     (`KHR_lights_punctual`).
   - **Transform → +Y Up** on (the default): the engine's +Y is up, as
     glTF's is.
   - **Mesh → Apply Modifiers** on, so what you see is what is exported.
   - **Data → Skinning → Bone Influences** at 4 (the default) for
     characters: the engine moves a corner with at most four joints. A file
     exported with more (or with **Include All Bone Influences**) loads
     with each corner's four strongest, scaled to add up to 1.
   - **Data → Compression** (Draco) off, or on with the engine's
     `gltf-draco` cargo feature, which reads such files.
   - Format **glTF Binary (`.glb`)** or **glTF Separate**; both load. Save
     it under the game's `assets/`.

How the exporter writes properties, as the glTF 2.0 specification
allows them in `extras` ("application-specific data", which should be a
JSON object of key/value pairs): each custom property of an object is one
key of its node's `extras`, a String as a JSON string, an Integer or Float
as a number, a Boolean as `true` or `false` (older Blender versions store
booleans as 0 and 1, which the engine accepts), an array property as a
JSON array, and a property group made from Python as a JSON object. A few
internal names (`cycles` and the like) are left out. Here is one node of
an exported file:

```json
{
  "name": "Crate",
  "mesh": 0,
  "translation": [2, 0.5, 0],
  "extras": { "ponko:collider": "box", "ponko:body": "dynamic", "ponko:Health": "{\"hp\": 5}" }
}
```

## A schema for the editor

`ponko schema` writes what your game reads to a file: the `ponko:` keys, and
every component it reflects with its fields, their help and ranges:

```sh
ponko schema --out ponko-schema.json            # in the game's folder
ponko schema --example yard --out yard-schema.json
```

It builds the game and runs it once without a window: the game's setup
runs, then it writes the file and quits. Any game started with `Game::run` (C
and C++ ones too) does this when the environment variable `PONKO_COMPONENTS`
names a file; that is all `ponko schema` sets.
[What tools know of a field](reflection.md#what-tools-know-of-a-field) shows
the file.

The Blender add-on needs none of this: a debug run leaves it the file. For
another editor, a script or a build server,
`ponko::d3::gltf_properties_schema(&world)` returns one JSON Schema of a node's
`extras`, for any validator. The add-on's own checks need no Blender either
(`schema.py`; its tests run with
`python3 -m unittest discover -s crates/ponko_cli/blender`).

## Export again while the game runs

With [hot reload](drawing.md#hot-reload) on (`Game::hot_reload(true)`, on by
default in debug builds), exporting over the file (saving in Blender, with
the add-on) updates every scene
spawned from it, a moment after the file changes:

- a node whose **path stays** (same name, same parents) keeps its entity,
  and whatever the game added to it. Its transform, mesh, materials,
  light and what its properties make come from the new file; components a
  removed property had put on it are taken off. A `dynamic` or `kinematic`
  body stays where the game has it, at its speed, unless its place in the
  file changed;
- new nodes are spawned, nodes gone from the file are despawned;
- a file that doesn't load, or breaks the convention, keeps the old scene
  and prints why.

Painting over a picture the file uses (a `.png` next to a `.gltf`) updates
the scenes too, without another export. Models the game loads by name from
the same file, characters and their clips follow as well
([Models while the game runs](3d-models.md#models-while-the-game-runs)).

`ctx.assets.reloaded_files()` lists the file that frame. Renaming an
object, or moving it under another parent, is a new node to the engine:
the old entity goes and a new one comes.

## Saves

Everything a file spawns is rebuilt from the file, so it carries
`NotSaved` and stays out of world saves, except prefab instances, which are
the game's state (an opened chest, a moved barrel). The save also holds a
record of each scene: its file, where it was spawned, the entity of
each prefab node's instance, and the clips its nodes play. To load, load the save, then spawn the file
again as usual:

```rust
{{#include ../../tests/gltf_scenes.rs:saved_level}}
```

The scene adopts the saved instances: `GltfRoot::entity("BarrelA")` is the
saved entity again, where the game left it and with what it changed, and
an instance the game had despawned (a barrel blown up) isn't spawned
again. Prefab nodes added to the file since the save are spawned. When
the save holds several scenes of one file, a spawn takes the one saved
nearest to where it is spawned.

`GltfOptions::without_saved_objects()` (C: `without_saved_objects = true`),
which earlier versions needed after a load, is no longer needed and still
works: the scene adopts the saved instances and spawns no prefab node the
save has no instance for. A save written before saves held the record
(its instances aren't linked to their nodes) still loads: scenes spawned
after it leave their prefab nodes to the save, as `without_saved_objects`
did, and print a note; the next save keeps it that way.

## Repeated meshes and many spawns

Nodes that use one mesh share it. In Blender, linked duplicates (Alt+D)
share their mesh data and export as one glTF mesh: a fence of forty posts
made that way holds one post mesh on the GPU, drawn where each node stands,
each with its own transform, properties and components. A plain duplicate
(Shift+D) copies the mesh data, so each copy exports, and is uploaded, as
a mesh of its own. Nodes of one mesh with different morph weights get a
mesh each.

Every spawn of one file shares its meshes, materials and collision shapes.
The hull or triangle mesh fitted for a `ponko:collider` is made once for
the file, unscaled, and used again by its other nodes of the same mesh at
every scale and by every later spawn: a collider is as large as its entity,
so a node scaled up, flattened or mirrored
(a negative scale) is solid exactly where it is drawn. Spheres,
capsules and cylinders are fitted to the scaled mesh, once per scale, as they can't be
stretched. All of it goes
when the last scene that uses it is despawned or replaced by a world load.
Exporting the file again while the game runs makes one new set for all its
scenes and frees the old set once no scene holds it.

A file is read once while it is unchanged. The first spawn parses it; the
nodes it read (their transforms, properties and lights, and each glTF
mesh's corners and triangles, once) stay with the file's shared meshes, so
a later spawn only reads the file's bytes and its buffers to see that they
are the same, and parses nothing. A file or buffer that changed on disk
since, a mesh the game freed, or the last scene of the file going makes
the next spawn read it again; an export the game reloads is parsed once
for all its scenes. The corners and triangles kept are a CPU copy of the
file's geometry, without normals, UVs or images, for as long as a scene of
the file lives.

The engine's benchmark (`cargo run --release -p ponko_bench -- gltf/`)
spawns a file of twelve nodes of one rock mesh (1,024 corners), eight of
them with colliders. One spawn holds one mesh (66.5 KiB) instead of twelve
(798 KiB). A hundred spawns hold two collision meshes instead of 600 and
keep 1.5 MiB of heap instead of 115 MiB. They take about 2.3 ms: the first
spawn 0.5 ms, each later one about 18 µs, where it was 80 µs when every
spawn parsed the file (8.4 ms for the hundred); keeping what was read costs
45 KiB. With the rocks at four scales (plain, doubled, flattened and
mirrored), a hundred spawns hold two collision meshes where fitting one per
scale made five.

## Navigation meshes

`GltfScene::load(ctx, path)` reads the file and checks its properties
without spawning anything or decoding images: its `nodes` with their
transforms, properties and meshes, and its `spawn_points()`. With the
`navmesh` feature, `nav_sources()` collects the walkable meshes
(`ponko:navmesh`) to bake a [navigation mesh](navigation3d.md) from:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) -> Result<(), Box<dyn std::error::Error>> {
let scene = ponko::d3::GltfScene::load(ctx, "levels/courtyard.gltf")?;
let nav = ponko::d3::NavMesh::bake(&scene.nav_sources(), ponko::nav::NavBakeSettings::default())?;
# let _ = nav;
# Ok(())
# }
```

## C and C++

`ponko_ctx_spawn_gltf`, `ponko_ctx_despawn_gltf`, `ponko_gltf_node_entity`,
`ponko_gltf_node_extras` (a node's properties as JSON text),
`ponko_gltf_play`, `ponko_gltf_clip` (what a node plays) and
`ponko_spawn_point_name`; in C++ `ponko::spawn_gltf`,
`ponko::despawn_gltf`, `ponko::gltf_node`, `ponko::gltf_node_extras`,
`ponko::gltf_play`, `ponko::gltf_stop`, `ponko::gltf_clip` and
`ponko::spawn_point_name`. Setting a clip's time and listing the names
(`set_time`, `clips`) are Rust-only. Components named in properties are reflected
ones, so a C or C++ component needs `reflect_fields` first
([C and C++ components](reflection.md#c-and-c-components)).

Reading a file without spawning it (`GltfScene::load`) is
`ponko_ctx_load_gltf_scene` (C++ `ponko::gltf_scene_json`), which writes the
scene as JSON text: its nodes with their paths, parents, transforms,
custom properties, mesh sizes and lights, and its spawn points. The schema
(`gltf_properties_schema`) is `ponko_gltf_properties_schema` (C++
`ponko::gltf_properties_schema`). Navigation meshes from a file
(`nav_sources`) are Rust-only.

```cpp
{{#include ../../examples/cpp/guide.cpp:courtyard_read}}
```

## What it doesn't do (yet)

- Spawns of one file share its meshes and collision shapes, but each
  spawn makes its own entities: for thousands of copies of one object,
  [GPU-driven instances](3d-crowds.md#gpu-driven-instances) draw them cheaper.
- A Transform keeps one scale per axis, and no slant. An object turned
  inside a parent scaled more along one axis than another looks as it does in
  Blender (the slant is put into a mesh of its own), but its axes, and what a
  clip that turns it shows, are approximate. Applying the parent's scale in
  Blender (Ctrl+A) avoids that.
- Animated materials and objects a clip shows and hides
  aren't played in a scene (the line about what isn't used names them); a
  model loaded with `load_mesh` plays them
  ([Animated visibility and materials](3d-animation.md#animated-visibility-and-materials)).
