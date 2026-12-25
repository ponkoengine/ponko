# Terrain and big worlds

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/terrain_files.rs`, `tests/terrains.rs`, `tests/scatter.rs`,
> `tests/large_terrain.rs`, `tests/origin.rs`, `tests/streaming.rs`,
> `tests/planet.rs` and the terrain and planet render tests. Platforms: Linux,
> macOS and Windows, headless (the workspace tests in the list of checks).
> Graphics: offscreen render tests, required on Windows (DirectX 12 on the
> WARP software adapter) and run on Linux and macOS only where a GPU is found.

Hills to walk on, forests on them, and worlds too large to hold in memory or
to count in metres from one point.

| To | Read |
|---|---|
| paint a landscape in the editor and use it | [Ground from terrain files](#ground-from-terrain-files), [The editor](new-editor.md) |
| make ground in code | [Terrain](#terrain) |
| plant forests, rocks and grass | [Forests, rocks and grass](#forests-rocks-and-grass), [Grass and flowers](grass.md) |
| a map of many kilometres that is edited while playing | [Large terrain](#large-terrain) |
| go further than some kilometres from zero | [Large worlds](#large-worlds), [Camera-relative rendering](#camera-relative-rendering) |
| load the world around the player | [Streaming big worlds](#streaming-big-worlds) |
| land on a planet | [Planets](#planets) |

## Terrain

Ground that goes on for kilometers is made of tiles: squares of
heightfield terrain, each from a grid of heights.
`ctx.gfx.create_terrain_tile(&heights, size, material)` makes one from n × n
heights, row after row along +Z, and you spawn it with a `d3::Transform`
at its corner instead of a `Model`. Neighbouring tiles share their edge
heights, so a tile of 65 × 65 heights 2 m apart is 128 m wide and the
next one starts 128 m further on. A NaN height cuts a hole, for a cave
mouth or a tunnel.

Each tile is drawn more coarsely as the camera moves away: every height
up to `lod_distance` (by default the tile's size), then every 2nd height
to twice that, every 4th to four times that, and every 8th beyond. The
lighting doesn't jump between levels, because the normals always come
from every height. A short skirt hangs down around each tile's edge, so
there are no cracks where tiles of different detail meet.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:terrain}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:terrain}}
```

</div>
</div>

The ground's look comes from `ctx.gfx.create_terrain_material`: up to 8
layers (grass, dirt, rock, ...) as one texture array, and a weight map
saying how much of each shows where. The weight map is a texture array of
`TextureKind::Data` too, laid over the ground from `weights_corner`
across `weights_size` world units: its first image's red, green, blue and
alpha are layers 0 to 3, and a second image holds layers 4 to 7. One
weight map can cover many tiles. The layers' textures are lined up with
the world, not with each tile, so they run on across tile edges, each
repeating every `layer_size` units. `normals` adds a normal map for each
layer.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:terrain_material}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:terrain_material}}
```

</div>
</div>

On steep ground the layers are also laid on from the sides (triplanar
mapping), so cliffs don't stretch them. Flat ground skips the side
lookups, so the terrain costs no more than before.

`MeshData::heightfield(&heights, size, step)` gives the same triangles as
plain mesh data, for one detail level of your own.

To find the ground under a point on the CPU, to stand a tree, a
character or a camera on it, make a `Heightfield` from the same heights.
`height_at(x, z)`, counted from the tile's corner, follows the triangles
the tile is drawn with, so what it finds is exactly what you see. It
gives nothing off the tile or over a hole. `normal_at` gives the way the
ground faces there. `TerrainTileData::heightfield()` keeps one for a
streamed tile.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:ground_height}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ground_height}}
```

</div>
</div>

To walk and drive on the tiles, give each tile's entity a
`TerrainCollider` from the same heights: it matches the drawn ground, turned
and scaled with the tile, holes and all (see
[3D physics](physics3d.md#bodies-colliders-and-terrain)).

### Terrain height in a shader

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

A material shader can ask how high the ground is under any point: a
puddle sheet that lies in the dips, snow that settles on the flat parts,
grass whose roots find the ground, a decal-like layer that hugs the
hills. The engine gives it the height as a texture, the *terrain height
map*, and the shader reads it by world position:

- `ponko_terrain_height(xz: vec2<f32>) -> f32` is the ground's height at world
  (x, z), in `vertex` and `surface` alike;
- `ponko_terrain_normal(xz) -> vec3<f32>` is the way the ground faces there
  (straight up outside the map);
- `ponko_terrain_height_covers(xz) -> bool` tells whether the map reaches
  that point.

A game that doesn't ask pays nothing: there is no texture, no upload,
and the helpers read 0. To ask, make the map once and write the ground
into it. `TerrainHeightMapDesc::new(corner, size, texels)` is a grid of
`texels` heights over `size` world units from `corner` (its first texel
at `corner`, its last at `corner + size`). Match the tiles' spacing
where you can: with the same grid points the shader reads exactly the
heights the tiles are drawn from, and between them it blends the four
around the point, which differs from the tile's triangles by less than
the twist of one cell. `write_terrain_heights(&ground, corner)` writes a
tile's `Heightfield` (the same one `height_at` reads),
`write_terrain_heights_in` only a rectangle of it, the way to follow an
edit, and `clear_terrain_heights` makes a rectangle read the height
outside again, for a tile that streamed out. Each call uploads exactly
the texels it covers (a rectangle is a block of the map, nothing more),
and returns how many that was. A tile that moves or is edited is
written again; there is no automatic link between the two, so the game
says what changed.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:terrain_height}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:terrain_height}}
```

</div>
</div>

**What it holds.** One `R32Float` texel per height, read with
`textureLoad` and blended by the shader, so it needs neither a sampler
nor the `FLOAT32_FILTERABLE` feature, and every backend has it. A texel
stores its height minus `outside` (the height beyond the map, default 0):
a fresh texture is zeroed, so what nobody wrote reads as `outside`
without an upload to fill it, and a hole (NaN) in a tile reads the same.
That keeps the height to better than a millimetre within 8 km of
`outside`. The map costs `texels[0] × texels[1] × 4` bytes and shows in
the GPU memory report as "terrain height map". A map of 513 × 513 is
about 1 MiB.

**Outside the map** (and on a game without one) `ponko_terrain_height` reads
`outside`, `ponko_terrain_normal` points up, and `ponko_terrain_height_covers` is
false. The map's edge is a step from the last texel to `outside`, so give
the map a margin if a layer reaches past the tiles.

**Where it works.** Everywhere, desktop and browser alike. The map is
one more texture the mesh pipelines sample in the vertex and the
fragment stage, after the ones the engine already reads. Desktop
adapters that allow 20 sampled textures per stage (Metal, and Vulkan and
DirectX 12 on desktop GPUs) have a slot for it in the frame group, except
a device with exactly 22, the number the extra images of a `// ponko:
material inputs + textures` shader need. Where there is no slot to
spare, which includes WebGL2 and a browser's WebGPU (16 each), a material
shader that calls the helpers reads the map in place of its first
texture array: `custom_array0` is then not available to that shader (the
engine itself never reads it). A material shader that reads
`custom_array0` itself keeps it and reads no map, as do screen effects
on such a device (every height the one outside, no point covered). So
on the web, keep a ground-reading material's own arrays in
`custom_array1` and `custom_array2`. A map wider than
`max_texture_dimension_2d` is an `ErrorKind::Limit` error (in C,
`PONKO_INVALID_ARGUMENT`; in C++ it throws).

**Other shaders.** A [screen effect](3d-picture.md#screen-effects) has the same
helpers, reading the same map where the device has its frame slot. A compute pass and a sky shader have no
binding for it: the helpers compile there and read nothing (every height
the one outside, no point covered).

**Shadows and motion.** The shadow passes read the same map, so
geometry a `vertex` hook lifts onto the ground casts its shadow where it
is drawn. The motion-vector pass runs the hook twice against the same
map, so an edit to the map is not drawn as motion.

`Graphics::update_texture_region` writes parts of an `Rgba8` game
texture, so it doesn't fit float heights; the height map has its own
region writes (`write_terrain_heights_in`, `clear_terrain_heights`),
which upload only the block they cover in the same way.

The cookbook's
[ground layer](cookbook/three-d.md#lay-a-layer-on-the-ground) is a
sheet of puddles that uses all of this.

### Ground from terrain files

Ground can also come from a terrain file, which the [editor](new-editor.md#terrain)
shapes and paints: an entity with a `Transform3D` and a `TerrainFile` shows it.
The transform's position is the ground's corner; it is never turned or scaled.

```rust
# use ponko::prelude::*;
# use ponko::terrain::TerrainFile;
# fn f(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
let hill = TerrainFile::spawn(ctx, "terrain/hill.json", vec3(-64.0, 0.0, -64.0))?;
ctx.world.insert(hill, ponko::d3::TerrainCollider::default());
# Ok(())
# }
```

It doesn't matter how the entity arrives: `TerrainFile::spawn`, a scene, a
prefab and a duplicate have their ground at once; one spawned some other way
(`world.spawn_json`, a system, a mod) gets it at the start of the next frame.
A file that isn't there is an error that names it, and nothing is left half
made. A `TerrainCollider` on the entity takes the file's heights, and both go
along when the entity moves.

The ground may have any size, up to 4,097 × 4,097 heights and more: it is drawn
in tiles that get coarser with the distance, and only those near the camera are
in the memory of the graphics card in full. Two grounds of the same size and
detail that lie side by side share the heights on their common edge, and are lit
and drawn without a seam.

**Change it while the game runs** with `ctx.edit_terrain`: a crater, a trench, a
path that is walked into the grass. Only what changed is made again, and the
collider follows. `ctx.terrain_height(x, z)` says how high the ground is,
to put something on it.

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, hill: Entity, shell: Vec3) {
// A crater 3 m wide where the shell hit; the ground's corner is at (-64, -64).
ctx.edit_terrain(hill, |map| {
    let step = map.spacing();
    let middle = vec2(shell.x + 64.0, shell.z + 64.0) / step;
    for (x, z) in map.all().points() {
        let away = vec2(x as f32, z as f32).distance(middle) * step / 3.0;
        if away < 1.0 {
            map.set_height(x, z, map.height(x, z) - 1.5 * (1.0 - away * away));
        }
    }
});
# }
```

The file on the disk stays as it was, and a save holds only its name: keep a
`map.patch(..)` of what your game changed, and `map.swap(..)` it back in after a
load.

`ctx.reload_terrain("terrain/hill.json")` reads a file again that a tool wrote anew
while the game runs.

From C and C++ a prefab spawned with `ponko_ctx_spawn_prefab3d` and the ground of
`ponko_ctx_terrain_tile_spawn_from_file` work the same; changing the ground is
for Rust so far.

A terrain file is JSON, with its pictures beside it:

```json
{
  "format": "ponko-terrain", "version": 1,
  "size": 64.0,
  "heights": "hill-heights.png", "low": -8.0, "high": 24.0,
  "holes": "hill-holes.png",
  "layers": [
    { "texture": "grass.png", "size": 4.0 },
    { "texture": "rock.png", "normal": "rock-normal.png", "size": 6.0, "rule": { "min_slope": 40.0 } }
  ],
  "weights": ["hill-weights.png"],
  "painted": "hill-painted.png",
  "roughness": 0.9
}
```

- `heights` is a square greyscale PNG of n × n heights (16 bits a pixel; 8 work
  too), rows along +Z, black at `low` and white at `high`.
- `holes`, of the same size, is white where there is no ground: nothing is drawn
  there and one falls through, into a cave.
- `layers` are pictures that repeat every `size` world units, up to 8, each with
  a normal map if it has one. The pictures may have different sizes, and take
  the memory of the largest. Without layers the ground is plain.
- What a layer is made of for [shots and steps](physics3d.md#what-things-are-made-of)
  is its `"surface"`, or else the name of its picture: `grass.png` is `grass`.
- `weights` are square RGBA PNGs over the whole ground, first pixel on one edge
  and last on the other: red, green, blue and alpha of the first are layers 0 to
  3, of the second layers 4 to 7.
- A layer's `rule` says where it lies by itself: `min_slope` and `max_slope` in
  degrees, `min_height` and `max_height` in world units. The editor and
  `TerrainMap::follow_rules` lay it out again when the ground changes, except
  where `painted` is white: that was painted by hand.

`TerrainMap` reads and writes these files, for a tool of your own or ground made
by code: `TerrainMap::flat(..)`, then `map.files("terrain/hill.json")` gives each
file with its bytes.

One component more, and [grass](grass.md) that sways and bends grows on a layer.

### Forests, rocks and grass

A scatter file says how dense trees are where, and by which rules each finds its
place. [The editor](new-editor.md#scatter) paints one. An entity with a
`Transform3D` and a `ScatterFile` shows it:

```rust
# use ponko::prelude::*;
# use ponko::terrain::ScatterFile;
# fn f(ctx: &mut Ctx) {
ctx.world.spawn((ponko::d3::Transform::default(), ScatterFile::new("scatter/forest.json")));
# }
```

```json
{
  "format": "ponko-scatter", "version": 1, "seed": 1,
  "items": [{ "piece": "prefabs/pine.json", "weight": 3 }, { "piece": "models/rock.glb" }],
  "per_100_m2": 5, "min_distance": 2, "scale": [0.8, 1.2], "slope": [0, 35],
  "only_on": ["grass"], "beside_paths": 1.5,
  "painted": { "density": "forest-density.png", "from": [-64, -32] }
}
```

A piece is a model or a prefab: a prefab's models are drawn and its colliders are
solid, but nothing else in it comes to life. No piece is an entity. They are
drawn as [instance batches](3d-quality.md#many-copies-that-never-move), so 50,000 trees cost
the world and its saves nothing. The pieces are the same in every game with this
file, on every computer.

They stand on the ground of [terrain files](#ground-from-terrain-files) and
follow it when it changes, and they keep `beside_paths` away from every
[`Path`](paths.md) that runs on the ground and from the edges of
[roads](roads.md). Where `painted` has heights of `models`, they stand on those.

| Rule | |
|---|---|
| `per_100_m2` | how many there are on 10 m x 10 m painted fully (5); more of them leave the others where they are |
| `min_distance` | how far apart they are at least (2) |
| `scale` | the smallest and the largest size (0.8 to 1.2) |
| `turn` | how far they are turned at random, in degrees (360) |
| `lean_with_ground` | 0 stands upright as a tree (0), 1 lies on the slope as a stone |
| `sink` | how deep they are in the ground (0) |
| `slope` | how steep the ground is there, in degrees (0 to 45) |
| `min_height`, `max_height` | only that high up |
| `only_on` | only on ground made of these, the names of [terrain layers](#ground-from-terrain-files) |
| `beside_paths` | how far they stay from paths and roads (1.5); below 0 they don't care |
| `distance` | how far away they are still drawn, for grass and pebbles; everywhere without it |
| `shadows` | whether they throw shadows (yes) |

A file that asks for more than 4,000,000 pieces shows none and says so.

A collider is only there near a character, a moving body or a `ColliderFocus`. A
ray that hits one gives an entity, and `ctx.scatter_piece(entity)` says which
piece that is. `ctx.scatter_near` finds the pieces around a place and
`ctx.scatter_hit` the first one along a ray, such as the pointer's, with and
without a collider; `ctx.scatter_count` says how many there are.
`ctx.remove_scatter` takes one away. The `ScatterFile` component notes that, so
[saves](scenes.md) and levels remember a felled tree:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, axe: Vec3) {
if let Some(tree) = ctx.scatter_near(axe, 2.0).first() {
    ctx.remove_scatter(tree);
    ctx.spawn_prefab("prefabs/falling_tree.json", tree.transform).expect("a falling tree");
}
# }
```

`ctx.edit_scatter(forest, |map| ..)` changes density and rules while the game
runs. That isn't in a save. `ScatterMap` reads and writes the files, for a tool
of your own: `map.files("scatter/forest.json")` gives each with its bytes, and
`ctx.reload_scatter` reads one again. A scatter only takes still models: animals
and people are entities.

## Large terrain

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Tiles plus far terrain, as above, work up to a world of about 16 km. For
a world hundreds of kilometres across, one `LargeTerrain` draws all the
ground by itself. It is a quadtree of tiles: level 0 is one tile over the
whole world, and each level below has twice as many tiles along each side,
every tile with the same number of heights (65 × 65 by default). Near the
camera it draws the finest level, and further away it draws coarser ones.

- `LargeTerrainDesc::new(corner, size, levels)` says what it covers and how
  deep the quadtree goes. `LargeTerrainDesc::levels_for(size, 65, 2.0)` gives
  the levels for heights 2 m apart: 12 for 256 km. The finest level is the
  terrain's full resolution.
- You give it a function that fills a `TerrainRegion` with heights. It
  runs on worker threads, several at once. Take each point from
  `region.point(i, j)`, which is worked out in double precision, so
  neighbouring tiles ask for the same points along their shared edge.
- `terrain.update(ctx)` each frame picks the tiles to draw, so that the
  ground strays at most `max_screen_error` pixels (2 by default) from the
  full-resolution heights. It asks for the tiles it lacks, coarser and
  nearer first, at most `max_loading` at a time, uploads at most
  `max_uploads` a frame, and frees what it no longer needs. A tile's four
  children are drawn only once all four are in, so the ground never has a
  hole, and a fast camera sees coarser ground for a moment instead.
- Skirts hang down from every tile, as deep as the gap to a coarser or finer
  neighbour can be, so levels meet without cracks.
- `terrain.height_at(x, z)` and `normal_at` read the finest loaded tile,
  and `finest_tile_at(x, z)` gives that tile's corner and `Heightfield`.
  [Picking and colliders](#picking-ground-queries-and-colliders) below
  covers rays, profiles and physics. NaN heights are holes, and any
  material works, the terrain material included.
- It follows the engine's [world origin](#large-worlds) by itself:
  `origin::keep_near(ctx, camera, 4000.0)` keeps the camera near zero, where
  `f32` is precise, and no tile is rebuilt. Its corners are worked out in
  double precision. A game with an origin of its own can use
  `terrain.set_offset(ctx, offset)` instead, which moves the tiles'
  entities the same way.
- When more than one system asks it (the camera, a building tool, a map),
  keep it in a resource. To `update` it, take the resource out of the world
  and put it back after.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/large_terrain.rs:large_terrain}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:large_terrain}}
```

</div>
</div>

Which to choose:

| | Tiles + `FarTerrain` | `LargeTerrain` |
|---|---|---|
| World size | up to about 16 km (far terrain holds every height of its grid) | hundreds of km; memory follows the view, not the world |
| Heights | your tiles, your far grid | a function you give, called for each tile |
| Ground colour | the terrain material's weight map | the terrain material, or a colour image per tile from a function (`with_colors`) |
| Detail | 4 levels per tile, by distance | as many levels as you set, by screen error |
| Streaming | yours (`CellStreamer`, `Job`) | built in |
| Editing the ground | direct: you own each tile | change the function, then `refresh_region`: the tiles that read the edit are rebuilt and swapped in |
| Picking | `Heightfield::raycast` per tile | `cast_ray`, `ground_at`, `profile` over the whole terrain |
| Physics per tile | direct: you own each tile | `with_colliders`: heightfield colliders round each `ColliderFocus` |

The `large_terrain` example flies over a procedural world 256 km across. The
terrain took at most 1.1 ms of the game's thread in any frame, at 340 m/s and at
6.8 km/s, and 387 to 666 MB on the GPU; a `max_screen_error` of 4 pixels brings
that to 174 MB ([measured](#a-flight-over-the-large-terrain)).

### Colours per tile, and editing the ground

Ground whose colour comes from data (land cover, a painted map, fields
and roads) rather than from one weight map over the world can give every
tile a colour image of its own: `.with_colors(size, colors)` takes a
second function, run on the workers with the heights, that fills a
`size` × `size` RGBA image for the tile's `TerrainRegion` (pixel `(i, j)`
is the colour at `region.point(i, j)`; the first and last pixels lie on
the tile's edges). Every level gets the same number of pixels, so coarse
tiles far away show the same ground in fewer of them and the far view is
coloured too. Each tile is drawn with the terrain's material and its image
as the material's texture: the built-in material multiplies its colour by
it, and the terrain material and custom shaders get it in `s.albedo`. The
image and its material are made with the tile, count as part of its
upload, and are freed with it: about 22 KB on the GPU per tile at 64
pixels.

A game that digs, flattens or builds into the ground changes what its fill
functions give, then calls `terrain.refresh_region(ctx, min, max)` with
the rectangle (x, z) that changed, in the same coordinates as `height_at`
(where things are drawn, after the world origin). Every loaded tile that
reads a height inside it (a tile also reads one ring of heights beyond its
edges, for its normals) or a colour pixel inside it is built again on the
workers, with the other tiles, at most `max_loading` at a time and
`max_uploads` a frame. Coarse tiles whose heights lie further apart than
the edit is wide can miss it entirely, and keep the ground they had. The old tiles draw
until every tile of that refresh is uploaded, then all of them swap in
within one update, so the edit never shows half done and the ground never
has a hole. From then on `height_at`, `normal_at` and `finest_tile_at`
read the new heights. A tile still loading when the refresh comes is asked
for again; a tile refreshed again while it builds is built once more after.
Tiles outside the rectangle aren't rebuilt (`stats().builds` counts
builds), and tiles not loaded yet get the new data when they load.

```rust
{{#include ../../tests/large_terrain.rs:large_terrain_edit}}
```

Rust only for now: the C API has no colours, refresh, picking, queries
or colliders yet.

Refreshing a small edit rebuilds the finest tiles under it and the coarser
ones with a height or pixel inside it, so its cost is that of loading as
many tiles. A 40 m crater shows 6 to
10 ms after the edit on an Apple M4 Max
([measured](#what-an-edit-and-a-query-cost)). Colour images carry their
mipmaps, made on the workers.

### Picking, ground queries and colliders

A game that builds on the ground asks it questions every frame: what is
under the mouse, how high is the ground here, what does it do along this
road. `LargeTerrain` answers them from the ground as it is drawn: at each
place, the finest tile loaded there (a coarser one until the fine one
loads), with the same triangles the GPU draws, so a marker put where a ray
hits sits on the drawn surface from any distance.

- `terrain.cast_ray(origin, direction, max_distance)` gives a
  `TerrainHit`: the `point` where it's drawn, the same point in double
  precision with the world origin and offset added (`world`, for a save
  file or a server), the `normal`, the `distance` along the ray and the
  `level` that answered. It walks the quadtree front to back, skipping
  tiles by their height range, then the cells the ray crosses: about a
  microsecond a ray.
- `terrain.ground_at(x, z)` gives a `TerrainSample` (point, world point,
  normal, level); `height_at` and `normal_at` are its parts.
  `terrain.profile(from, to, &mut samples)` fills a list with the ground
  along a segment: a point at each end and wherever the segment crosses a
  triangle's edge or a tile's, so the straight line between two points
  lies on the ground. It returns whether the whole segment had ground;
  keep the list from frame to frame and nothing is allocated.
- A tool that needs exact ground where the camera doesn't (a plot far off,
  a road being laid out) calls `terrain.request_region(ctx, min, max)`
  every frame before the update. The finest tiles over the rectangle load
  with the others, without being drawn unless the view needs them, and
  `terrain.is_region_ready(min, max)` says when the answers there come from
  the finest level with no refresh still on the way.
- With 3D physics (the `physics3d` feature),
  `.with_colliders(LargeTerrainColliders::default())` keeps heightfield
  colliders on the finest tiles round every entity with a `ColliderFocus`
  (or `SquareColliderFocus`), the components that
  [stream colliders](physics3d.md#big-worlds-solid-only-near-the-player)
  in a big world; the terrain reads them itself, with or without
  `stream_colliders`. A collider is made as soon
  as a coarser tile covers the place, from its triangles, made again from
  the fine tile when it arrives, and made again in the update a
  `refresh_region` swaps new heights in, so the physics world and the drawn
  ground change together. Colliders beyond every focus's keep radius go
  away. `terrain.collider_at(x, z)` gives the entity holding the ground at
  a point, and `stats().colliders` counts them.

```rust
{{#include ../../tests/large_terrain.rs:large_terrain_pick}}
```

```rust
{{#include ../../tests/large_terrain_physics.rs:large_terrain_colliders}}
```

In the `large_terrain` example, an orange marker follows the ground under
the mouse, a left drag levels the ground to the height where it started,
and Space stops and starts the flight. A ray
took 1 to 4 µs and a profile a kilometre long 7 to 10 µs on an Apple M4 Max
([measured](#what-an-edit-and-a-query-cost)).

## Large worlds

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Positions are `f32`, whose precision falls with the distance from zero:

| Distance from zero | Spacing between positions |
|---|---|
| 4–8 km | 0.5 mm |
| 16–33 km | 2 mm |
| 33–66 km | 4 mm |
| 131–262 km | 1.6 cm |
| 524–1,048 km | 6.25 cm |

Within a few kilometres of zero nothing shows. A larger world keeps the
player near zero by moving zero: call `origin::keep_near(ctx, focus, radius)`
once a tick with the player's (or the camera's) position, and once the
player is farther than `radius` along an axis the origin moves by whole
steps (the largest power of two of metres not above `radius`) toward it.
`origin::shift(ctx, delta)` moves it by hand. Either way every 3D position the
engine holds becomes `position - delta` in that call, so the systems after it
see the new coordinates:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, player: Entity) {
let at = ctx.world.get::<d3::Transform>(player).unwrap().position;
if let Some(shift) = ponko::origin::keep_near(ctx, at, 4000.0) {
    // Everything the engine holds moved by -shift; move what you keep.
    let _ = shift;
}
// The absolute position of a local point, in f64.
let absolute = ctx.gfx.world_origin().to_absolute(at);
# let _ = absolute;
# }
```

What moves with the origin:

- every entity's `d3::Transform` (children follow their parent as before),
  the scene camera, split-screen views and target cameras, and the orbit
  and third-person camera rigs;
- 3D physics: every body and collider, without waking anything or losing
  contacts or velocities; queries see the moved world at once;
- sounds playing at a fixed place;
- world-space particles, trail points, debug lines and labels;
- the probe volume of [baked lighting](3d-bake.md#baked-lighting): set a bake once, and
  its light stays where it was baked (lightmaps belong to their models);
- instance batches and instance cells (streamed cells still being built
  land where they belong), and the terrain height map. On devices with
  compute culling their records are moved where they are on the GPU, so a
  shift uploads none of them again: with 4,096 cells live it costs about
  a millisecond instead of 23 (see `crates/ponko_bench/INSTANCE_CELLS.md`);
- crowds: on the GPU path their characters are moved where they are, so
  none is sent again and their clips play on without a restart;
- what the renderer keeps from earlier frames: temporal antialiasing's,
  motion blur's, ambient occlusion's and the volumetric clouds' history,
  motion vectors, the occlusion culling grid and the far shadow cascades.
  The frame after a shift is drawn as if nothing moved, without a camera
  cut;
- a [`LargeTerrain`](#large-terrain): its tiles are entities, so the shift
  moves them, and its next update reads the new origin, with no tile
  rebuilt;
- a `FarTerrain`: its meshes moved with the shift, and its next update
  reads the new origin and builds later meshes in the moved coordinates.

The rule: **a type whose update takes the `Ctx` follows the origin by
itself**, reading it at its next update, and you call nothing. A type that
never sees the `Ctx` can't, so it has a `set_origin(DVec3)` that always means
the same thing: the absolute position of the engine's origin, the value of
`ctx.gfx.world_origin().position()`. Pass it after every shift. A
`CellStreamer` is the one such type: `cells.set_origin(ctx.gfx.world_origin().position())`
keeps its cells on one absolute grid. Nothing else is called `set_origin`:
`LargeTerrain::set_offset` is an offset of the terrain's own on top of the
engine's origin, and a `FarCellBuilder`'s `center` is where its merged mesh is
placed.

What doesn't follow: positions your game keeps itself. Read `OriginShifted`
events (or `ctx.gfx.world_origin().shifts()`) and move them. A `Water`
body follows at its next `update`: its waves, ripples and detail stay where
they were on the ground (it builds its two shaders again: a one-off hitch,
14 to 28 ms on an M4 Max). The sky kit's clouds, weather and billows alike,
stay where they were in the sky. A `NavMesh` resource keeps the
coordinates it was baked in and turns positions at every query, so its agents
walk on and its obstacles stay put without baking again (its own math stays
as precise as where it was baked). A game that never moves the origin pays
nothing.

C and C++ have `ponko_ctx_shift_origin`, `ponko_ctx_keep_origin_near`,
`ponko_ctx_world_origin` and `ponko_cells_set_origin` (C++ `ctx.shift_origin`,
`ctx.keep_origin_near`, `ctx.world_origin`, `cell_streamer::set_origin`), and
the same rule: `ponko_far_terrain_update` and `ponko_large_terrain_update`
follow the origin by themselves.

## Camera-relative rendering

Shifting the origin keeps the game's numbers small. Camera-relative
rendering keeps the picture steady where they aren't, between shifts or in
a game that never shifts: `ctx.gfx.set_camera_relative(true)` makes the
renderer measure the main view from a render origin near the camera (its x
and z on a 1,024 m grid, height zero) instead of from zero. Meshes,
instances and crowds, lights, decals, probes, the sun's and the lights'
shadows, the volumetric clouds, temporal antialiasing, particles, ribbons
and trails, rain and snow with their roofs, wet and snowy ground, 3D text, `ctx.debug`'s 3D lines and labels, screen-space
reflections and ambient occlusion all work in those coordinates, so a scene
200 km out draws like the same scene at zero, without the shimmer of `f32`
products. It is off by default, and game coordinates are the same either
way.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
ctx.gfx.set_camera_relative(true);
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:camera_relative}}
```

</div>
</div>

In C it is `ponko_ctx_set_camera_relative`. The game's own numbers stay
`f32`: 1,000 km out a position moves in steps of 6 cm, so a player who walks
there needs the shifts above as well.

Every view does: target cameras and window views (split screen) are each
measured from a render origin near their own camera, and global
illumination's probe views from the main view's, with everything drawn in
them. Only item icons (`Graphics::render_icon`), which draw a small world of
their own near zero, keep absolute coordinates. In a material shader's
`vertex` and `surface`, `position` and `world` are measured from
`ponko_render_origin()` (the view's render origin; zero with it off). A
pattern fixed to the world (a texture mapped by position, wind or waves)
adds it back, as the terrain and water shaders do.

A navigation mesh is baked from the middle of its sources (on a 1,024 m
grid), so its queries and its crowd's avoidance work in small numbers
however far out the level is; positions go in and come out in the game's
coordinates as before.

## Streaming big worlds

A world bigger than memory loads around the player and frees what's far
behind. The engine gives three pieces for this, and the game decides what
a "cell" holds: terrain, trees, houses, or all of them. Many copies of a
few meshes (trees, rocks, grass) go into an instance batch one cell at a
time: see [Streaming instance cells](3d-crowds.md#streaming-instance-cells).

**What gets an entity.** Vegetation, gravel, litter and anything else that
is dense and only looked at belongs in an instance batch, not in one entity
per copy: a batch costs a frame its cells, while every entity is spawned,
tracked and removed by itself. Give an entity to what the game asks about or
changes (a door, a chest, a tree that can be felled), and swap a copy for an
entity when that starts. Adding or removing a cell of entities costs the
frame time for the models of that cell, however many others there are
([measured](performance.md#streaming-tiles-of-models)), so the cell size and
`max_new` decide how long the frame gets.

**Write only what changed.** A query that asks for `&mut Transform` marks
the transform of every entity it visits as changed, also when the system
writes the value that was there. The frame then compares each of those
models instead of none. Read with `&T` first and write to the few that
differ, or filter the query down to them
([Change detection](ecs.md#change-detection)).

- `CellStreamer::new(cell_size, load_radius, keep_radius)` keeps a grid
  of square cells on the ground. Each frame, `cells.update(position,
  max_new)` works out which cells came within `load_radius` (at most
  `max_new` of them, nearest first, so the work spreads over frames) and
  which went beyond `keep_radius`. Read them with `to_load()` and
  `to_drop()`. The gap between the two radii stops a cell at the edge from
  loading and dropping over and over as the camera moves back and forth.
- `Job::spawn(|| ...)` runs work on a worker thread, and `job.take()`
  hands its result over once it's done, without waiting. Build the data
  there (heights, `MeshData`, decoded files) and keep GPU work on the
  game's thread. `TerrainTileData::new(&heights, size)` builds every
  detail level of a tile, and `ctx.gfx.upload_terrain_tile(&data, material)`
  is then the quick part. In C++, use `std::async` for the work.
- `ctx.gfx.free(mesh)` and `ctx.gfx.free(tile)` give the GPU
  memory back (`ctx.free(h)` does the same for any handle; see
  [Handles](handles.md)). Despawn the entity that showed it too: until
  then it draws nothing. Drop the handle: the next mesh made takes its
  slot (under a new handle), so streaming doesn't grow the mesh tables. To hide a model for a while (a
  plant beyond its draw distance), show `Mesh::NONE` (C++
  `ponko::mesh_none`) instead: it draws nothing, and the real mesh can be
  shown again.
  Reloading an evicted glTF keeps its existing materials and textures,
  including custom shader edits, so repeated travel does not allocate a
  fresh material set every time geometry comes back.
- A `FarTerrain` draws the rest of the world beyond the loaded tiles, from
  a coarse grid of heights you give it (the world's heights every 32 m,
  say): a few large meshes with the terrain material. When a tile is
  shown, `far.cut(cell)` cuts the far ground away under it, and
  `far.uncut(cell)` fills it in again when the tile goes; `far.update(ctx)`
  rebuilds only the meshes around a changed cell. The far ground never
  overlaps a tile, so nothing fights over depth, and a skirt hangs down
  from every cut edge, beside the tile's own skirt, so there's no crack
  where coarse and fine ground meet. Its grid must line up with the cells:
  the cell size a whole number of its spacing, its corner on its grid.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:streaming}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:streaming}}
```

</div>
</div>

Cut a cell only once its tile is in the world, not when it starts
loading, so there's never a gap. Without far terrain, hide where the world
ends with fog (`ctx.scene3d.sky.fog_density`) a little inside the load radius, so
new tiles appear behind it, not at an edge. The `streaming` example flies
over endless hills this way. Physics needn't reach as far as the drawing:
[collider streaming](physics3d.md#big-worlds-solid-only-near-the-player)
keeps the ground solid only near the player. On an M4 Max,
uploading a 256 m tile of 129 × 129 heights takes 0.5 ms of the game's
frame (0.75 ms at worst). Building it on a worker takes longer, but it
doesn't hold up the frame. Far terrain for 16 km sampled every 32 m (64
meshes) builds in 4 ms the first time; cutting or filling a cell after that
rebuilds a mesh or a few, 0.13 ms on average and 0.25 ms at worst, before
the GPU upload.

## Planets

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

A game played on a flat map of a region of a planet (strategy, transport,
flight) can show the whole planet as a sphere when zoomed far out, spin it,
pick a place on it and zoom back in to the flat map there. The `planet`
module has the pieces; the `planet` example puts them together.

- `Planet` draws the sphere: the six faces of a cube, each a quadtree of
  patches (an equal-angle cube sphere), finer near the camera, chosen by
  screen error as `LargeTerrain` chooses its tiles. You give it a function
  that fills each `PlanetPatch`'s `PatchSamples` (heights above sea level,
  day colours, night lights, water) for its points, each a `LatLon` worked
  out in `f64` so neighbours ask for the same points. It runs on worker
  threads; patches upload a few a frame, and skirts hide the cracks between
  levels. Patches over the horizon don't split.
- Its patches are placed in `f64`: their vertices are relative to their own
  middles, and their entities' transforms are worked out again from `f64`
  when the [world origin](#large-worlds) moves. With
  [camera-relative rendering](#camera-relative-rendering) it stays steady
  from orbit to a few kilometres up, and the reverse-Z depth covers that
  whole range when the planes follow the height (`GlobeCamera` sets them).
- `planet_material` lights it by the scene's sun, with a night side whose
  `night` samples glow (city lights), and water smooth enough for the sun to
  glint on. `planet.set_atmosphere(ctx, Some(PlanetAtmosphere::default()))`
  adds the air: a glow over the limb, red toward the terminator, and a haze
  over the ground, seen from orbit and from within. Give it the colour of
  your sky; `thickness` is how much of it there is.
- `PlanetDesc` converts between places and world positions (`point`,
  `lat_lon`) and picks places with rays; `planet.pick_screen(ctx, mouse)`
  picks under the mouse, on the loaded ground's heights.
- `MapProjection` goes between latitude and longitude and the flat map's
  `(east, north)`: `equirectangular`, `lambert_conformal_conic`, or any two
  functions of your own.
- `GlobeCamera` looks at a place from a distance, turned and tilted: drag
  spins the globe under the mouse, scroll zooms by a share of the distance.
  `Handover` turns its camera into the matching camera over the flat map
  (map east along +X, north along −Z), turned by the map's convergence and
  scaled by its scale at the place, and gives a blend factor from the
  height. The place in the middle of the screen, and the ground around it,
  then stay on the same pixels on both sides; what each side draws and how
  the two mix is the game's (put them on different render layers).

```rust
# use ponko::prelude::*;
use ponko::planet::*;

fn setup(ctx: &mut Ctx) -> (Planet, Handover, GlobeCamera) {
    let home = LatLon::new(46.0, 9.0);
    // An Earth-sized planet standing `home` upright, its top at zero.
    let desc = PlanetDesc::new(6_371_000.0)
        .with_rotation(PlanetDesc::upright_at(home))
        .with_center(ponko::math::DVec3::new(0.0, -6_371_000.0, 0.0));
    let look = planet_material(ctx, PlanetLook::default());
    let planet = Planet::new(desc, look, |patch: &PlanetPatch, out: &mut PatchSamples| {
        let n = patch.count();
        for k in 0..n * n {
            let place = patch.lat_lon(k % n, k / n);
            out.heights[k] = (place.lat.to_radians() * 40.0).sin() as f32 * 800.0;
            out.night[k] = if place.lon.rem_euclid(5.0) < 0.1 { 1.0 } else { 0.0 };
        }
    });
    let map = MapProjection::lambert_conformal_conic(desc.radius, home, 43.0, 49.0);
    let handover = Handover::new(&desc, map).with_fade(120_000.0, 40_000.0);
    (planet, handover, GlobeCamera::new(home, 2.0e7))
}

fn frame(ctx: &mut Ctx, planet: &mut Planet, handover: &Handover, globe: &mut GlobeCamera) {
    globe.mouse_controls(&ctx.input, &ctx.scene3d.camera, planet.desc());
    let mut camera = ctx.scene3d.camera;
    globe.update(&mut camera, planet.desc(), ctx.gfx.world_origin(), ctx.time.frame_dt());
    let views = handover.views(globe);
    if views.blend < 0.5 {
        ctx.scene3d.camera = camera; // the globe
    } else {
        views.flat.apply(&mut ctx.scene3d.camera, ctx.gfx.world_origin()); // the flat map
    }
    planet.update(ctx);
}
# Game::new("t", 64, 64).run_headless_with(0, |ctx| {
#     let (mut planet, handover, mut globe) = setup(ctx);
#     frame(ctx, &mut planet, &handover, &mut globe);
# });
```

The example cross-fades instead of switching: the flat map is drawn into a
render target by a target camera at `views.flat`, and shown on a quad in
front of the globe camera. A `ModelFade` on the quad draws the share of its
pixels the blend says, in a fine dither pattern, so the fade is one small
component change a frame: no material update and no see-through pass.
`ModelFade::incoming(t)` and `ModelFade::outgoing(t)` on two models draw
complementary patterns, every pixel exactly once, for a cross-fade between
any two models (plain, skinned or a `LodGroup`).

During the fade the flat map is seen from `views.flat`, not from the main
camera: `terrain.update_for(ctx, &flat)` chooses a `LargeTerrain`'s tiles for
that camera, so the detail the flat side shows during the fade is the
detail it has when it takes over, and nothing pops at the end.

```rust
# use ponko::prelude::*;
use ponko::planet::{GlobeCamera, Handover};
use ponko::render::ModelFade;
use ponko::terrain::LargeTerrain;

fn fade(ctx: &mut Ctx, handover: &Handover, globe: &GlobeCamera, map: &mut LargeTerrain, quad: Entity) {
    let views = handover.views(globe);
    let mut flat = ctx.scene3d.camera;
    views.flat.apply(&mut flat, ctx.gfx.world_origin());
    map.update_for(ctx, &flat);
    if let Some(fade) = ctx.world.get_mut::<ModelFade>(quad) {
        *fade = ModelFade::incoming(views.blend);
    }
}
```

When the planet's data changes (a crater, a new lake, a region painted
over), change what the fill function gives, then call
`planet.refresh_region(min, max)` with the box of latitudes and longitudes
that changed (it may cross the antimeridian). As with a large terrain's
`refresh_region`, only the loaded patches that read a point in it are built
again, on the workers; the old ones draw until all of them are uploaded,
then they swap in within one update, so the edit never shows half done.

Rust only for now: the C API has no planet yet.

## Details

Measurements, and what was tried and turned down. No game needs them.

### A flight over the large terrain

The `large_terrain` example flies over a procedural world 256 km across,
12 levels deep. `BENCH=1` flies a fixed path for 3000 frames. These are
release builds on an M4 Max at 1280 × 720 with shadows, measured while other
builds kept the machine busy (load average about 30), so the frame-time tails
are noisier than on an idle machine. They were measured before the example
painted its tiles: with its 64-pixel colour images and a crater every 500
frames, the slower flight measured 4.4 / 15 / 21 / 49 ms a frame, terrain
updates of 0.08 / 1.7 / 2.2 ms (an upload with its image and material costs
more), 1,361 tiles and 420 MB on the GPU (load average about 40):

| Flight | Frame p50 / p95 / p99 / max | Terrain update p50 / p99 / max | Uploads a frame | Tiles loaded (drawn) | CPU / GPU memory |
|---|---|---|---|---|---|
| 340 m/s, 17 km | 4.5 / 15 / 26 / 107 ms | 0.13 / 0.44 / 0.59 ms | 0.48 (at most 4) | 1,345 (970) | 22 / 387 MB |
| 6.8 km/s, 339 km corner to corner | 4.7 / 19 / 33 / 51 ms | 0.55 / 1.0 / 1.1 ms | 3.75 (at most 4) | at most 2,314 (823) | at most 41 / 666 MB |

The terrain's own cost on the game's thread is its update, uploads included:
at most 1.1 ms in any frame. The worst frames came from elsewhere: their
terrain update took 0.14 and 0.38 ms. On the slower flight, frames that
uploaded tiles averaged 5.98 ms against 5.50 ms for frames that didn't. On
the fast flight the uploads are capped, so the quadtree falls behind and
draws coarser ground (finest level 9 instead of 11) until it catches up. It
never leaves a hole. Memory follows the screen error: with
`max_screen_error` at 4 pixels, the slower flight holds 605 tiles (424 drawn)
and 174 MB on the GPU.

### What an edit and a query cost

`cargo run --release -p ponko_bench -- terrain/` times a 40 m
crater on the guide's 256 km terrain (12 levels, 65 × 65 heights, heights
from 10 octaves of waves) under a camera 60 m above it, headless on an M4
Max with the machine busy with other builds (load average about 25):

| | Refresh to swap p50 | Tiles built | Fill functions (job time) | Game thread in uploading updates |
|---|---|---|---|---|
| Heights | 6.3 ms | 7 | 12.0 ms | 0.38 ms |
| Heights and 64 × 64 colours | 9.8 ms | 12 | 27.7 ms | 0.62 ms |

Before tiles were picked by what they read, every level rebuilt one tile:
12 tiles and 18.1 ms of fill functions for heights alone. With colours,
the benchmark's crater lies where the 64-pixel images of every level have
a pixel, so all 12 are still built. Colour images carry their mipmaps,
made on the workers, so a tile's upload makes no mipmap passes on the
game's thread. In the `large_terrain` example, which paints its
tiles with 64-pixel images, the craters C digs (`BENCH=1` digs one every
500 frames) swap in 4 to 5 frames after the dig.

`cargo run --release -p ponko_bench
-- terrain/` measures the queries on the guide's 256 km terrain, headless
on an M4 Max (load average about 25):

| | p50 | p99 |
|---|---|---|
| A ray, 40 m up looking down at 75 degrees (finest tiles) | 0.8 µs | 1.0 µs |
| A ray, 300 m up looking down at 30 degrees | 1.1 µs | 2.9 µs |
| A ray, 300 m up, 4 degrees down to the horizon | 1.3 µs | 3.5 µs |
| A 1 km profile (245 points) | 6.9 µs | 10.2 µs |
| One tile's collision mesh (65 × 65) | 11 µs | 11 µs |
| An update while a drag levels a strip, refreshing every update | 0.20 ms | 2.6 ms |
| The same with colliders following the drag | 0.23 ms | 2.6 ms |

The drag rebuilds 6.4 tiles an update on the workers; its slow updates
are those that upload them. In the windowed example (1280 × 720, colour
images on every tile), a drag over the ground 150 m below the camera took
0.38 / 1.1 ms an update (p50 / p99), and the ray under the mouse 5.5 µs.
