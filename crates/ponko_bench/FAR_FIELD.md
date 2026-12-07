# Far representations of dense instanced content (#745)

What draws towns and forests seen from 2 to 20 km best, per millisecond
and per megabyte: per-copy simplified levels, impostor cards, or merged
far cells (HLOD). The same scene is drawn six ways and compared with
drawing every copy in full.

## The scene

`crates/ponko_bench/src/far_field.rs`: 48 towns of 600 houses (a house is
about 10 × 8 × 12 m, ~230 triangles: walls, a roof, a chimney, sixteen
window boxes) and 64 forests of 1,000 trees (~9 m, ~290 triangles), 92,800
copies in two instance batches, spread evenly by area from 300 m to 20 km
inside the view's wedge. The camera is 300 m up looking at the ground
2.5 km ahead (a hill or a low flight: 2 to 20 km cover the rows from the
middle of the view up to the horizon), 1280 × 720, 60° view, and sways a
little so the batches are culled again every frame. The sun lights it;
shadows are on.

The far representation starts at the switch distance (2 km unless
`PONKO_FAR_SWITCH` says otherwise):

| name | what draws past the switch |
|---|---|
| `full` | every copy in full, to the horizon (the reference picture) |
| `near-only` | nothing: the floor of what any far representation costs |
| `simplified` | each copy's mesh simplified by `MeshData::clustered` on a grid one pixel wide at the switch, as the last level of the same batch |
| `cards` | two crossed cards in the mesh's mean colour: an impostor's geometry without its texture |
| `impostor` | two crossed cards showing a 128 px view of the model baked once with `Graphics::render_icon`, cut out where the model isn't, unlit: an impostor's silhouette and texture cost |
| `merged` | each 1 km cell's copies merged by `FarCellBuilder` into one mesh, one pixel's grid at the switch up to 4× the switch and a 4-pixel grid beyond, each cell a one-copy batch |

## How to run it

```sh
cargo run --release -p ponko_bench --features render -- render/far
PONKO_FAR_CULLING=cpu PONKO_FAR_GRID=2 PONKO_FAR_SHOTS=/tmp/far \
  cargo run --release -p ponko_bench --features render -- render/far
```

`PONKO_FAR_FRAMES` (measured frames, default 240), `PONKO_FAR_WARMUP`
(default 60), `PONKO_FAR_CULLING` (`auto`, `gpu` or `cpu`: the copies'
batches' path), `PONKO_FAR_SWITCH` (m, default 2000), `PONKO_FAR_GRID`
(the simplifying grid in pixels, default 1) and `PONKO_FAR_SHOTS` (a
folder: one screenshot per representation, and their differences from
`full` over the rows that show the switch to 20 km).

## Results

Apple M4 Max (Metal), macOS, release build, `main` at e27b68af plus this
change, 60 warm-up and 300 measured frames, medians. The machine ran other
builds at the same time (load average 40–60): GPU times on the GPU-driven
path moved by about ±1 ms between runs, the CPU-path ones by about
±0.3 ms. The ranking below held over six runs.

Copies on the CPU batch path (`PONKO_FAR_CULLING=cpu`, the path WebGL2
always takes):

| far | GPU ms | frame ms | far data made | build | mean diff / pixels off > 24 |
|---|---|---|---|---|---|
| full | 6.11 | 9.00 | — | — | — |
| near-only | 1.03 | 2.80 | — | — | 3.40 / 7.0 % |
| simplified, 1 px | 3.89 | 6.54 | 62 triangles | < 1 ms | **0.84 / 0.8 %** |
| simplified, 2 px | 2.79 | 5.48 | 30 triangles | < 1 ms | 2.41 / 3.7 % |
| cards | 2.34 | 5.05 | 16 triangles | < 1 ms | 4.26 / 6.2 % |
| impostor | 3.97 | 6.88 | 8 triangles, 2 × 64 KiB | one icon frame | 3.56 / 5.5 % |
| merged, 1 px | 2.14 | 4.65 | 3.4 M triangles, 218 MiB | 3.1 s | 2.06 / 3.6 % |
| **merged, 2 px** | **1.53** | **2.48** | 1.2 M triangles, 80 MiB | 1.6 s | 2.56 / 4.7 % |

Copies on the GPU-driven path (`PONKO_FAR_CULLING=gpu`):

| far | GPU ms, 1 px grid | GPU ms, 2 px grid |
|---|---|---|
| full | 4.51 | 4.68 |
| near-only | 2.05 | 3.34 |
| simplified | 3.86 | 4.15 |
| cards | 3.43 | 5.21 |
| impostor | 3.79 | 4.54 |
| merged | 3.60 | 3.33 |

The difference columns are the mean absolute difference from `full`
(0–255 per channel) and the share of pixels off by more than 24, over the
rows showing 2 to 20 km. "Far data made" counts what `MeshData` holds
(positions, normals, colours, indices); the GPU copy is of the same order.
"Build" is the far meshes' build on one thread, measured while the
machine was loaded.

## What it says

- **Per-copy representations don't remove the per-copy cost.** Past a few
  kilometres a copy is a pixel or less: 85,000 of them cost about 2–3 ms
  whatever each one is, 62 clustered triangles, 16 card triangles or 8
  textured ones. Of these, clustered levels give by far the best picture
  for that cost, and cost almost no memory: adopted, as
  `MeshData::clustered`.
- **Impostors lose here.** The cut-out cards cost as much GPU time as the
  full meshes on this tile-based GPU (alpha-tested fragments, no early
  depth), sparkle without mipmaps (the baked view's target has none), and
  carry the bake's lighting. They would pay for copies tens of pixels tall,
  which a 10 m house is not beyond 2 km. Not adopted. The `impostor` run
  also found #871 (a GPU-driven batch sampling a render target drawn the
  same frame panics); it creates its batches three frames after the bake.
- **Merged cells are the cheapest far picture**: 0.5–1.1 ms over drawing
  nothing on the CPU path, one draw per cell however many copies it holds,
  and a clearly better picture than cards or impostors. Their cost is
  memory and build time, which the grid controls (two pixels: 80 MiB for
  this whole 20 km wedge, 1.6 s). In a streamed world only loaded cells
  hold them, and they build on a worker thread or offline. Adopted, as
  `FarCellBuilder`.
- On the GPU-driven path the copies' own culling pass dominates (it tests
  all 92,800 copies whatever draws), so every far representation lands
  within about 1.5 ms of the others there; what the far representation
  saves shows on the CPU path, and in a streamed world where only the near
  cells' copies are loaded at all.

**Budget:** the `merged, 2 px` setup, tens of thousands of copies to
20 km (92,800 here), draws in under 4 ms of GPU time at 1280 × 720 on an
Apple M4 Max (1.5–2.2 ms measured on the CPU path, 3.3–3.6 ms with the
copies GPU-driven).

The render test `src/render/far_cells_render_test.rs` checks the picture:
a town of 144 houses seen from 3.4 km drawn as one merged cell differs
from its copies by less than a quarter of what leaving it out does, on
both batch paths and on the forced WebGL2 and baseline tiers, and draws
the same after an origin shift.
