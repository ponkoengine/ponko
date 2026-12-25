# Thousands of things

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/three.rs`,
> `tests/instance_cells.rs`, `tests/instance_paths.rs` and the instance render
> tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in
> the list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

Trees, rocks, houses and cars by the ten thousand, without an entity for
each. Up to a few thousand models need nothing special: entities that share a
mesh are drawn together. For animated characters see [Crowds](crowds.md).

| To | Read |
|---|---|
| draw many copies that stand still | [GPU-driven instances](#gpu-driven-instances) |
| draw the far ones more simply, or in other colours | [Distance levels and colours](#distance-levels-and-colours) |
| move a few of them | [Moving some instances](#moving-some-instances) |
| let cars drive along roads | [Instances that follow paths](#instances-that-follow-paths) |
| load and unload them with the world | [Streaming instance cells](#streaming-instance-cells) |
| know the limits and the memory they take | [Limits](#limits-and-what-happens-past-them), [Memory](#memory) |

## GPU-driven instances

For large static populations, create a persistent instance batch instead of one
entity per object. The mesh supplies its materials. Transforms upload when the
batch is created or updated; steady frames upload only view and occlusion data.
World-space cells reject groups before individual instances are tested. Large
batches, and batches of heavy meshes, are culled per instance in a compute pass
and drawn with indirect indexed draws in the normal material, depth and shadow
passes; other batches, and all batches on devices without compute culling, are
culled on the CPU and drawn directly (see [Which path a batch takes](#which-path-a-batch-takes)).
Both draw the same picture. Static instances use camera motion for TAA; they
do not need an object motion pass (a [path batch](#instances-that-follow-paths)
draws its own while it moves). Their skinned sibling, for animated
characters, is the crowd ([Crowds](crowds.md)).

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
{{#include ../../tests/three.rs:gpu_instances}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:gpu_instances}}
```

</div>

Use one batch per kind of object (a mesh and its levels), and add a streamed
world's instances to it cell by cell ([Streaming instance cells](#streaming-instance-cells)),
or use one batch per streamed region and `ctx.gfx.free(batch)` when unloading it.
`update_instance_batch` replaces the batch's own transforms (not its cells') and rebuilds cells. Handles are
not recycled. Options set cell width, maximum draw distance, tint and shadow
casting. Matrices must be finite and affine. Empty batches are valid. A batch holds at most 16,777,216 instances and must fit the device storage-buffer limit. Instance
ordering within a batch is unspecified. Materials should be opaque or cutout;
transparent instances are not depth sorted. Meshes must outlive their batches.

### Distance levels and colours

`create_instance_batch_levels` shares transforms and colours across multiple
`InstanceLevel` meshes. Each level draws exactly while
`min_distance <= distance < max_distance`, using distance to the instance
**origin**, rather than its mesh bounds. Infinity is allowed as an upper bound.
Adjacent bands partition instances; overlapping bands draw both meshes, allowing
custom materials to dither a crossfade. Gaps draw nothing. Bounds-based batch
and cell rejection is conservative, including off-centre meshes and proxies.

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
{{#include ../../tests/three.rs:instance_levels}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:instance_levels}}
```

</div>

Each level's `camera` flag enables main and target camera views; `shadows`
enables sun, point and spot shadow views. This permits separate shadow proxies,
including different shadow distance bands. The batch's `cast_shadows` option and
`set_mesh_shadows` must also allow shadows. Target cameras select using their own
position, local shadow views use the light position, and sun cascades use the
main camera. A sun cascade kept from an earlier frame (see
`Lighting::shadow_refresh`) is drawn again when the camera moves enough that an
instance may cross a shadow band edge (tested per cell of the batch), so its
shadows follow the band at once; a camera moving where no cell is near an edge
keeps it. Batch updates draw again only the shadow maps the batch reaches, and
mesh shadow flag changes every map, at once. Only the main view uses occlusion culling.

Colours are sRGB, converted exactly like `Model::with_color`. An empty slice uses
`options.tint`; otherwise supply one colour per transform (a mismatch panics).
Custom material shaders can read the resulting `Vertex.color` / `Surface.color`.
`update_instance_batch_colors` replaces transforms and colours together; empty
colours, including `update_instance_batch`, restore the uniform tint. Level
meshes and bands remain fixed until the batch is freed and recreated.

The existing `create_instance_batch` retains its inclusive, bounding-sphere
`options.max_distance` test. It uses a separate legacy distance mode because
sphere distance cannot reproduce half-open origin bands. The levels API ignores
`options.max_distance`; each level supplies its own band.

### Lit and unlit copies

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Lamps that are on in some copies and off in others, windows lit in some
houses: one mesh and one material serve them all. Each instance has an
emissive strength that multiplies its material's `emissive` color and
`emissive_map`: 0 is dark, 1 (every instance's until set) glows as the
material says, and more is brighter. `set_instance_emissive(batch, first,
values)` sets the instances from index `first` on, in the order their
transforms were given; a model that is an entity of its own takes a
`ModelEmissive` component instead (plain, skinned and level-of-detail
models).

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
# use ponko::d3::Transform;
# use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData, Model, ModelEmissive};
{{#include ../../tests/three.rs:instance_emissive}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:instance_emissive}}
```

</div>

- **Cost.** The strength rides in a spare slot of the instance record
  (the model matrix's fourth column's `w`, which is 1 for every affine
  transform), so the record doesn't grow, a batch that never sets it
  uploads and draws exactly what it did before, and lit and dark copies
  draw in the same draws as before. Setting strengths uploads only the
  instances whose strength changed, each as one record where it is
  (96 bytes on the GPU-driven path, 80 on the CPU path), not the batch:
  turning one lamp on uploads one record.
- **Cells and streaming.** An instance cell has its own:
  `set_instance_cell_emissive(cell, first, values)`, and a streamed cell
  brings them with `InstanceCellData::with_emissive`. Replacing a batch's
  or a cell's transforms sets its strengths back to 1. Every distance
  level of an instance draws with its strength.
- **Light.** The emission is the material's, so it blooms and lights the
  world through [global illumination](3d-bake.md#global-illumination) as the
  material's does; it casts no shadow and changes nothing in the shadow
  maps. A [lightmap bake](3d-bake.md#baked-lighting) of the world takes each copy's
  emission at its strength too.
- **Shaders.** A material shader's `surface` gets `emissive` already
  multiplied by the copy's strength, and reads the strength itself with
  `ponko_instance_emissive()`, to multiply emission of its own
  (a shader that makes the tint glow, say).
- **From C and C++.** `ponko_ctx_set_instance_emissive`,
  `ponko_ctx_set_instance_cell_emissive` (and their getters) and the
  `PonkoModelEmissive` component; in C++ `ctx::set_instance_emissive` and
  `ponko::model_emissive`.

### Custom values for material shaders

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Team colours on several parts of one mesh, a palette index, how wet or
damaged each copy is, an animation phase: each instance of a batch can
carry one `Vec4` of the game's own, which its material shader reads with
`ponko_instance_custom()` in `vertex` and in `surface`. One mesh and one
material then draw every variant in the batch's draws.
`set_instance_custom(batch, first, values)` sets them from index `first`
on, in the order the transforms were given, and `instance_custom(batch,
index)` reads one back.

The main use: a mesh whose vertex colours mark its parts, recoloured per
copy from a small palette. Here the vertex colours' red marks the body and
green the trim, and each copy's custom value picks both colours:

```wgsl
{{#include ../../tests/fixtures/shaders/instance-palette.wgsl:instance_palette}}
```

```rust,no_run
# use ponko::prelude::*;
# use ponko::render::{InstanceBatch, InstanceBatchOptions, MaterialDesc, MeshData};
{{#include ../../tests/three.rs:instance_custom}}
```

- **Zero until set.** An instance nobody gave a value reads zero, and so
  do models that are entities, crowds, and every draw of a shader in a
  batch without values. Values must be finite: pack whole numbers as
  floats (exact up to 16,777,216: a palette index, or a colour as
  `r * 65536 + g * 256 + b`), not as float bits.
- **Cost.** Only batches that use them pay for them, and only shaders
  that read them. A batch takes room for values with its first value that
  isn't zero, and that call uploads the batch again. From then on its
  instances take 16 bytes more each (GPU-driven: 112-byte records instead
  of 96; CPU path and WebGL2: a vertex buffer of 16 bytes an instance
  beside the 80-byte instances), and changing values uploads only the
  instances that changed. A shader that never mentions
  `ponko_instance_custom` compiles and draws exactly as before, whatever
  its batches hold; one that does gets an extra set of pipelines for the
  CPU path, built when first drawn (or when warming pipelines).
- **Lifetime.** Replacing a batch's transforms (`update_instance_batch`)
  sets its values back to zero; moving instances
  ([below](#moving-some-instances)) keeps them, and so does a world origin
  shift.
- **Cells and streaming.** An instance cell has its own
  (`set_instance_cell_custom`, `instance_cell_custom`), and a streamed
  cell brings them with `InstanceCellData::with_custom`.
- **Not yet.** One `Vec4` an instance; models that are entities of their
  own and C and C++ have no way to set one yet.

### Moving some instances

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

`set_instance_transforms(batch, first, transforms)` moves instances from
index `first` on without making the batch again: each keeps its index,
colour, emissive strength, custom value and place in its cell, so nothing
is sorted again and only what moved is uploaded, once a frame however
many calls moved it. Before the frame is drawn, the bounding spheres of
the moved instances and the boxes of their cells are worked out again
(from all of a cell's instances, so a cell shrinks too when its instances
come back together); then their records and, on the GPU-driven path, their
cells' boxes are written where they are. Culling stays exact and the
shadow maps the moved instances reach are drawn again. A cell has its own
(`set_instance_cell_transforms`), and `instance_transform(batch, index)`
reads one back.

What moving 1% of a 100,000-instance batch every frame costs, against
replacing every transform (Apple M4 Max, shared with other builds, so the
times are ranges over four runs; `crates/ponko_bench/INSTANCE_MOVES.md` has
the setup and the full tables):

| path | handed over by | uploaded a frame | game thread ms, p50 | frame ms, p50 |
|---|---|---|---|---|
| GPU-driven | `update_instance_batch` | 9.2 MiB | 7.1–14.0 | 13.0–25.9 |
| GPU-driven | `set_instance_transforms` | 94 KiB | 0.12–0.34 | 2.2–5.7 |
| CPU | `update_instance_batch` | 7.6 MiB | 8.4–13.1 | 16.2–24.3 |
| CPU | `set_instance_transforms` | 78 KiB | 0.11–0.31 | 2.2–6.5 |

Moved instances that lie close together in the batch upload as one range;
scattered ones as a range each (neighbours up to 15 instances apart are
joined), all copied from one staging upload: 1,000 instances scattered over
the same batch upload 332 KiB and hand over in 0.7–1.7 ms. An instance that moves far from the rest of its cell keeps that
cell's box large, and with it the cost of culling and drawing the cell:
for things that roam the world, make the batch again now and then
(`update_instance_batch` groups instances by where they are), or use
models. Instances of a batch have no motion vectors of their own (the
batch draws the camera's motion only), so with temporal antialiasing a
copy that moves fast trails a little, as it does when
`update_instance_batch` moves it; models don't. Many instances that move
all the time along routes are cheaper as a
[path batch](#instances-that-follow-paths), which draws its own motion. On the CPU
path a batch that is see-through sorts the moved instances with the rest
as before.

### Instances that follow paths

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Cars on roads, boats on channels, birds circling: when thousands of
instances move every frame along routes known in advance, the game need
not place them. `create_path_batch(mesh, paths, motion, colors, options)`
makes a batch whose instance `i` follows `paths[motion[i].path]`:

- **Paths** (`InstancePath`): a polyline (`InstancePath::polyline`) or a
  smooth centripetal Catmull-Rom curve through the points
  (`InstancePath::smooth`, `with_samples` straight pieces a span, 8 by
  default), open or `with_closed(true)`. `InstancePath::from(&path)` takes
  a [`Path`](paths.md), as drawn in the editor. Uploaded once;
  `set_instance_paths` replaces them all.
- **Motion** (`PathMotion`): how far along its path the instance is now
  (`offset`, in units of length), `speed` in units a second (negative
  travels backwards), and what it does at the end (`PathEnd::Loop`,
  `PingPong` or `Stop`). Optionally a `lane` (units to the right of the
  path, as the instance travels), a bob (`with_bob(height, cycles a
  second)`, up and down) and `bank` (1 leans into turns as a vehicle at
  that speed would, 0 not at all). The mesh's -Z faces the way it travels
  and +Y is up.
- **The clock.** Each path batch has its own, which runs with the frames
  from 0. `set_instance_path_time_scale` speeds it up or slows it down,
  `set_instance_paths_paused` stops it, `set_instance_path_time` sets it
  (a game with its own simulation clock sets it each frame).
- **Reading back.** `instance_transform(batch, index)` is where the
  instance is drawn this frame; `instance_path_motion(batch, index)` is
  its motion with `offset` where it is now, so a changed motion goes on
  from there.
- **Changing a few.** `set_instance_path_motion(batch, first, motion)`
  uploads those instances' motions only (32 bytes each): a car that
  brakes, turns into another street or is sent back to the start.

```rust
# use ponko::prelude::*;
use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
# Game::new("t", 1, 1).run_headless_with(0, |ctx| {
# let paint = ctx.gfx.create_material(MaterialDesc::default());
# let car = ctx.gfx.create_mesh(&MeshData::cube(1.0), paint);
// A block of streets, round and round; cars either way in the right-hand lane.
let block = InstancePath::polyline(vec![
    vec3(0.0, 0.0, 0.0), vec3(40.0, 0.0, 0.0), vec3(40.0, 0.0, 40.0), vec3(0.0, 0.0, 40.0),
])
.with_closed(true);
let cars: Vec<PathMotion> = (0..200)
    .map(|i| {
        let speed = if i % 2 == 0 { 12.0 } else { -9.0 };
        PathMotion::new(0, i as f32 * 0.8, speed).with_lane(2.0)
    })
    .collect();
let traffic = ctx.gfx.create_path_batch(car, &[block], &cars, &[], InstanceBatchOptions::default());

// Later: car 17 pulls over and stops where it is.
let now = ctx.gfx.instance_path_motion(traffic, 17).unwrap();
ctx.gfx.set_instance_path_motion(traffic, 17, &[now.with_speed(0.0).with_end(PathEnd::Stop)]);
// The player fast-forwards, then pauses.
ctx.gfx.set_instance_path_time_scale(traffic, 4.0);
ctx.gfx.set_instance_paths_paused(traffic, true);
# });
```

How it is drawn:

- **GPU-driven path.** A path batch is GPU-driven wherever the device has
  compute culling, whatever its size (unless `options.culling` asks for
  the CPU path). Before the batch is culled, a compute pass works out each
  instance's place from the frame's clock, writes its record and bounding
  sphere, keeps last frame's place beside it, and fits each cell's box
  tightly round its instances, so culling stays exact as they move. A
  frame uploads the batch's clock (64 bytes) and nothing else; changed
  motions and paths upload only themselves. A paused batch isn't placed
  again. The place is worked out per instance, once a frame, not per
  vertex: every view (the camera, shadow cascades, light shadows, target
  cameras) then reads the same records.
- **Shadows and motion vectors.** While a batch moves, the shadow views
  its cells reach are drawn again, and it draws its own motion vectors
  (last frame's place to this one's) for temporal antialiasing and the
  upscalers; paused, it draws none and its shadows come from the cache.
- **CPU path and WebGL2.** The same calls work: the engine places every
  instance with the same arithmetic each frame the clock moved, and moves
  them as `set_instance_transforms` does (there they draw no motion
  vectors of their own).
- **Far from the origin.** The clock is kept in double precision and the
  motions are moved to a new epoch every 256 seconds, so instances stay
  exact after hours; a [world origin shift](terrain.md#large-worlds) moves the
  paths with everything else.
- **Cells.** Instances are grouped into cells by path and by where along
  it they start. On the CPU each cell's box holds the paths its instances
  follow; on the GPU-driven path it is fitted each frame.

What every instance of a batch moving every frame costs, as a path batch
and with the game placing every instance and calling
`set_instance_transforms` (Apple M4 Max, shared with other builds, so the
times are two runs' medians; `crates/ponko_bench/INSTANCE_PATHS.md` has the
setup and the full tables):

| instances | path | moved by | uploaded a frame | game thread ms, p50 | frame ms, p50 |
|---|---|---|---|---|---|
| 10,000 | GPU-driven | path batch | its 64-byte clock (288 bytes in all) | 0.03–0.11 | 1.3–4.1 |
| 10,000 | GPU-driven | `set_instance_transforms` | 952 KiB | 2.0 | 4.6–5.3 |
| 100,000 | GPU-driven | path batch | its 64-byte clock (288 bytes in all) | 0.11–0.12 | 3.9–4.3 |
| 100,000 | GPU-driven | `set_instance_transforms` | 9.2 MiB | 9.2–23.5 | 16.1–49.0 |
| 100,000 | CPU | path batch | 7.6 MiB | 11.8–16.6 | 17.3–40.6 |

The engine's and the renderer's own code allocate nothing in a path
batch's frame.

`examples/path_instances.rs` drives 4,000 cars round the blocks of a grid
of streets and 400 birds over them (`cargo run --example path_instances
--features 3d`).

**Distance levels.** `create_path_batch_levels` takes the bands of
`create_instance_batch_levels` instead of one mesh, so far-away instances
draw a cheaper mesh. On the GPU-driven path each instance's level is
picked in the culling pass, from where the compute pass placed it that
frame: the frame still uploads no instance data and the CPU does nothing
per instance. Levels switch at once at their band's edge. The bands come
from a model's levels as for a still batch:

```rust,no_run
# use ponko::prelude::*;
# use ponko::render::{InstanceBatchOptions, InstancePath, PathMotion};
# fn traffic(ctx: &mut Ctx, roads: &[InstancePath], cars: &[PathMotion]) {
let car = ctx.gfx.load_mesh_levels("models/car.glb");
let bands = car
    .lod_group()
    .instance_levels(1.0, ctx.scene3d.camera.fov_y, &ctx.scene3d.lod)
    .expect("a group of plain levels");
let traffic = ctx.gfx.create_path_batch_levels(&bands, roads, cars, &[], InstanceBatchOptions::default());
# let _ = traffic;
# }
```

100,000 two-metre carts of 9,728 triangles driving round a 1.9 km grid
took 101 ms a frame at full detail and 5.5 ms with their levels (4.8
million triangles drawn instead of 746 million; Apple M4 Max, 1920x1080,
`crates/ponko_bench/SCENE_LEVELS.md`).

**Not yet:** a path batch has no instance cells; instances can't be scaled
or turned on their paths; levels don't crossfade; `update_instance_batch`
makes it a batch of standing instances; C and C++ have no way to make one.

### Streaming instance cells

An open world adds and drops its instances one spatial cell at a time. An
`InstanceCell` is such a cell of a batch: `add_instance_cell(batch,
transforms, colors)` uploads its instances now, `replace_instance_cell`
gives it new ones, and `ctx.free(cell)` removes it. Nothing else of the
batch is uploaded again. A cell draws with its batch's levels, options and
tint in every view the batch draws in (the camera, sun cascades, target
cameras, point and spot light shadows), on either path, and from the frame
after it is freed it draws in none. Freeing the batch frees its cells.

With `CellStreamer` and `Job`, a worker thread builds each cell's
instances (`InstanceCellData`) and `stream_instance_cell(batch, job)`
uploads them once the job is done, in the frame's upload step, within the
[upload budget](streaming.md) and in the order assets were asked for:

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
# use ponko::render::{InstanceBatch, InstanceCell, InstanceCellData};
# use ponko::streaming::{CellStreamer, Job};
# use std::collections::HashMap;
# fn trees(cell: (i32, i32)) -> InstanceCellData { InstanceCellData::new(vec![Mat4::from_translation(vec3(cell.0 as f32, 0.0, cell.1 as f32))]) }
{{#include ../../tests/instance_cells.rs:instance_cells}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:instance_cells}}
```

</div>

`instance_cell_state(cell)` says where a streamed cell is (`Loading`,
`Uploading`, `Resident`); it draws nothing until it is resident. Freeing
it before then drops the job's result. From C and C++ there is no `Job`:
build a cell's matrices on a thread of your own and add the cell on the
game's (`ponko_ctx_add_instance_cell`, `ctx::add_instance_cell`).

- **Memory.** On the GPU-driven path a cell's records take a range of a
  buffer shared by every batch; a freed cell's range goes to the next ones,
  so a world streaming at a steady pace stops growing it. On the CPU path
  the cells take ranges of one vertex buffer they all share, the same way:
  a freed cell's range goes to the next cells. Freed cells' handle slots go
  to new cells under new handles.
- **Paths.** Each cell is culled like a batch of its own: a cell out of a
  view costs that view nothing. Cells of an automatic batch take the path
  the whole batch would, counting all its instances when the cell is
  added, so a big forest of small cells goes GPU-driven together.
- **Draws.** On the GPU-driven path, where the device has
  `Features::INDIRECT_FIRST_INSTANCE` (the renderer asks for it where the
  adapter has it), the cells of one batch share one bind group and are
  drawn with one multi-draw-indirect call per material and view, however
  many are visible. Vulkan (with the `multiDrawIndirect` feature) and
  DirectX 12 run such a call as one native command; Metal and OpenGL run
  it as a loop of indirect draws inside wgpu, which still saves the
  engine's per-cell calls and bind group changes. Without the feature
  (some browsers and older GPUs) each cell is drawn on its own, at least one
  draw per material and view. On the CPU path the cells bind the shared
  vertex buffer once, and the visible instances of all cells of one mesh
  in a view are drawn as runs of that buffer: where one cell's range ends
  where another's starts, both are one draw. Cells added one after another
  take neighbouring ranges, and a cell streamed in takes the range a freed
  one left, so a field of cells loaded together tends to draw as a few
  runs; cells are still culled one by one. GPU-driven cells keep their
  records in buffers of their own, each cell's starting on a record (96
  bytes), not on the device's storage binding alignment (256 bytes on
  many devices), so a small cell's records aren't padded.
- **Residency.** A mesh that live cells draw is kept under a
  [mesh residency budget](streaming.md), as if an entity showed it; once
  its cells are freed it may be evicted. A cell added while its mesh is
  evicted waits, and draws once the mesh is asked for again.
- **Cost.** On one machine (an Apple M4 Max, a world of about 120 cells of
  1,024 instances), uploading a cell took 0.07 to 0.09 ms on the game's
  thread, against 2 to 4.6 ms per cell that came or went when one batch of
  them all is made again. A still field of 1,000 visible cells drew with 2
  draw calls a frame on either path (2,000 with each cell on its own), and
  its records took 1,632 bytes a cell of 16 instances (2,304 when padded to
  768). In a streamed world, where cells take freed ranges, the CPU path's
  draws went from 145 to 66 a frame; see
  `crates/ponko_bench/INSTANCE_CELLS.md`.

### Which path a batch takes

The renderer picks one of two paths for a batch when it is created, updated,
or changed with `set_instance_batch_culling`. Automatic batches also reselect
immediately when a material changes its blend mode:

- **GPU-driven**: the device has compute culling (`GpuFeature::ComputeCulling`:
  compute shaders and four storage buffers), and the batch has one level
  and either at least 131,072 instances or its instances times the
  triangles of its mesh reach 16,777,216 (4,096 instances of a
  5,000-triangle mesh do). A
  compute pass culls every such batch for the camera, every shadow view and
  every distance level, instance by instance. Each level is then drawn with
  one indirect draw per material.
- **CPU**: every other batch, and under the automatic choice every batch
  with a see-through (blended) material or with several distance levels,
  whatever its instances and triangles. The compute pass tests every
  instance for every level band, where the CPU skips whole cells: in the
  one scene measured (three levels, 480 triangles at the top, one GPU) it
  was slower at every size, see
  [Many copies that never move](3d-quality.md#many-copies-that-never-move). For level
  meshes much heavier than that, measure; `PreferGpu` sends such a batch to
  the GPU. Both paths preserve the batch's
  stable cell order, including exact depth ties, for everything that
  doesn't blend. CPU cells are tested (frustum, distance bands, occlusion), and neighbouring
  visible instances are drawn together with direct draws from a vertex
  buffer. A see-through batch on the CPU path draws the main camera's
  visible instances far to near: when the camera moved or the visible
  instances changed, it sorts them (by their origins, across its distance
  levels) and uploads them in that order, one draw per stretch of one
  level. It costs about 2 ms a frame for 100,000 visible instances on the
  machine below, and nothing while the camera stands still; GPU-driven
  batches keep the batch's own order. Its instances then join the
  [far-to-near list](3d-models.md#one-far-to-near-list) of see-through models, other
  batches, ribbons, lines and particles. In a cell that a band's edge crosses, distances are tested per
  instance. A view's lists are kept while the view and the batch stay as
  they were.

Both paths draw the same instances, apart from those outside the view or
behind an occluder, which leave no pixels either way: the renderer's tests
compare the two on the same scenes, frame by frame while the camera moves
and after it jumps, with sun and local-light shadows, a late occlusion
grid, a camera drawing into a render target, cutout and see-through
materials and per-instance colours. Overlapping bands draw both meshes on
both paths.

The two thresholds are measured crossovers. A compute pass has a fixed cost
a frame, and a GPU-driven batch needs a bind group and an indirect draw per
level and pass; CPU culling costs by the cell, and draws whole cells. With
light meshes the CPU path is as fast or faster below about a hundred
thousand instances in one batch, so streamed regions of a few thousand
instances each stay on it, however many there are. With heavy meshes the
triangles saved by culling each instance are worth more than the pass.

**They were measured on one machine: an Apple GPU on Metal.** No other GPU,
driver or backend was measured, and yours may cross over elsewhere. The
numbers, and the command that makes them, are in
`crates/ponko_bench/STATIC_BATCHES.md`; run it on your target, and where the
automatic choice is wrong for a batch, say which path it takes:

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
# use ponko::render::{BatchCulling, InstanceBatch, InstanceBatchOptions, Mesh};
# fn rocks(ctx: &mut Ctx, rock: Mesh, transforms: &[Mat4]) -> InstanceBatch {
// `Auto` (the default), `PreferGpu` or `PreferCpu`.
let options = InstanceBatchOptions::default().with_culling(BatchCulling::PreferGpu);
ctx.gfx.create_instance_batch(rock, transforms, options)
# }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:batch_culling}}
```

</div>

The Rust setter takes `BatchCulling`; C and C++ take 0 (automatic), 1 (prefer
GPU), or 2 (prefer CPU). Unknown values and freed batch handles are rejected.
The setter leaves the existing by-value C options layout unchanged.

A preference is not a promise: a device without compute culling, and a
batch past the GPU path's limits below, stay on the CPU path.
`InstanceBatchStats` says where each batch went.

### Limits, and what happens past them

`ctx.gfx.gpu_capabilities()`'s `instance_batches` (`GpuBatchLimits`) says what the
device allows before any batch exists, and `ctx.perf.render_stats().instance_batches`
(`InstanceBatchStats`) counts the batches on each path while the game runs.
On desktop the engine asks the GPU for buffers and storage bindings of up to
1 GiB, which is 8.3 million instances in a GPU-driven batch; most browsers
give 256 MiB and 128 MiB, which is a million.
Nothing here panics or fails GPU validation: a batch past a limit takes
the next path down. Anything not drawn is counted in the stats and warned
about once (in the terminal, or the browser's console on the web), again
only after the batch fitted in between.

| limit | from | past it |
|---|---|---|
| `gpu_driven` is `false` | no compute shaders, or fewer than four storage buffers (WebGL2) | every batch is culled on the CPU: `cpu_no_compute` |
| `max_gpu_instances` | one storage buffer binding (128 bytes an instance; a batch with custom values takes 144, so fits about 11% fewer) | the batch is culled on the CPU: `cpu_over_limit` |
| `max_cpu_instances` | one GPU buffer (80 bytes an instance) | the batch is not drawn: `dropped`. Split it |
| a pool's record buffer is full | storage binding and buffer size | another pool is made for the next batches (`pools`); nothing is lost |
| a pool's views fill a page | storage binding and buffer size | the pool gets another page (`pages`, one more dispatch each); every view of every batch keeps its place, however many levels and shadow views there are |
| `max_cull_cells` | workgroups of one compute dispatch, per page | the batch views past it are not drawn that frame: `views_skipped`. Use bigger cells or fewer batches |
| an occlusion grid past the culling pass's depth buffer | the device's largest texture size (about 164,000 cells at 8192 px), less where one storage binding is smaller than that | GPU-driven batches skip occlusion culling (they draw more, never less); warned once |
| more views in a frame than the culling pass's buffer holds | one storage binding (112 bytes a view after the grid's room, and always room for 64: over a million views at 128 MiB) | GPU-driven batches are not drawn in the views past it: `views_skipped` |

Each view stores the visible list, temporary local ranks, and prefix counters:
about 8 bytes per instance plus 4 bytes per cell and per group of 64 cells.
Views that outgrow one page spill into another; all enabled levels remain drawn.

Reading the counts: `gpu_driven` + `cpu_small` + `cpu_no_compute` +
`cpu_over_limit` + `dropped` is `batches`. `cpu_small` is the normal state
of a scene of small regions. `cull_dispatches` is the pages with a view to
cull this frame (`pages`; 1 in most scenes). Each page records four compute
stages: local ranks, cell prefixes, group prefixes, and stable scatter.
`cull_jobs` counts culled batch/view/level combinations: it grows with shadow
views and levels, not with instances. `cpu_over_limit`, `dropped` and
`views_skipped` should be 0; if not, make the batches smaller. The same
counts are in the render inspector (`counts.instance_batches` in
`perf.get`).

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
fn check_batches(ctx: &mut Ctx) {
    let limits = ctx.gfx.gpu_capabilities().map(|caps| caps.instance_batches);
    let b = ctx.perf.render_stats().instance_batches;
    if b.cpu_over_limit + b.dropped + b.views_skipped > 0 {
        println!("instance batches hit a device limit: {b:?} (limits: {limits:?})");
    }
}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:batch_limits}}
```

</div>

### Memory

GPU-driven batches share pools: a buffer of records, and pages of two
buffers each (visible lists with the page's culling table, and draw
arguments) for the batches' views. All start at 64 KiB and double as
batches and views arrive; freed ranges are reused. A batch's records cost
`96 * instance_count + 32 * cell_count` bytes (112 an instance with
[custom values](#custom-values-for-material-shaders)), once, whatever the number of
views. Each allocated **level/view** costs
`4 * (1 + 2 * instance_count + cell_count + ceil(cell_count / 64))` bytes
for its visible list and stable compaction scratch, and
`20 * mesh_part_count` bytes of draw arguments, plus a bind group.
The main term is **8 bytes per instance per level per view**. Sum only the
levels enabled for that view. They are allocated lazily for surviving
batches and kept at their high-water mark. Batches with no shadow levels
allocate none for shadow views. Each point light can add six views, each
spot light one, each sun cascade one, each target camera one, and global
illumination seven (see [Global illumination](3d-bake.md#global-illumination)). The
frame's table costs 112 bytes a view (in the buffer the occlusion grid
uses) and 48 bytes a job (in its page).
`InstanceBatchStats::pool_bytes` is the pools' total, pages included.
A page whose views are all gone and a pool whose batches are all freed
give their buffers back after eight consecutive empty frames (each keeps a
64 KiB buffer or two for the next batch); `pools` and `pages` count the ones in
use. A pool or page that still holds something keeps the size it grew to.

A batch on the CPU path keeps `80 * instance_count` bytes of GPU vertex
records (and 16 more an instance for custom values) and one CPU list of visible runs per active level/view; a batch
of distance levels 4 more bytes per instance while global illumination
is on (for its probe views; none while it is off). CPU
transforms, colours and bounds remain available for explicit updates.

Neither path uploads transforms in steady frames (moving instances
uploads only theirs, see [Moving some instances](#moving-some-instances)), and preparing a steady
frame allocates nothing on either. Whole-batch rejection avoids culling
and draws outside the frustum or the widest enabled band; cells whose
bounds cannot intersect a level's band are rejected before frustum and
occlusion work. The compute pass is timed as `static instance cull` in
the GPU pass times. Animated, skinned and moving objects should continue
to use models, or crowds; things that travel along routes (traffic, birds,
boats) can be [path batches](#instances-that-follow-paths).
