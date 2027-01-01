# Scene levels: 100,000 copies of a model of parts, with and without levels

What levels of detail save when a model made of several parts is drawn
100,000 times, mostly a few pixels tall: as one instance batch of copies
that stand still, and as one path batch of copies that drive
(`Graphics::create_path_batch_levels`), each with the levels
`Graphics::load_mesh_levels` reads from the file, against the full model
at every distance.

## How to run it

```sh
cargo test --release --lib --features gpu-tests scene_levels_benchmark -- --ignored --nocapture
```

The benchmark (`src/render/scene_levels_bench.rs`) opens no window: it
draws the game's own frame (`render_frame`) into an offscreen 1920x1080
texture, without shadows or sky, and waits for the GPU after every frame.
`scene_levels_benchmark_cart` prints the model's levels.

## The model and the scene

A 2 m cart of nine parts and forty rivets, a glTF file built in code:

- a body and four wheels, each with two cheaper authored versions named
  `_LOD1` and `_LOD2` (errors measured by the engine, no screen heights
  given);
- forty rivets 3 cm across, which the engine leaves out once their size
  is under a level's error.

| level | triangles | error | from (60° lens) |
|---|---|---|---|
| 0 | 9,728 | 0 | 0 m |
| 1 (the `_LOD1` parts, rivets) | 2,760 | 2.1 cm | 20 m |
| 2 (the `_LOD2` parts, no rivets) | 144 | 10.4 cm | 97 m |
| 3 (the body alone) | 48 | 60 cm (a wheel) | 561 m |

The copies stand on a 317 x 317 grid 6 m apart (1.9 km a side), or drive
at 8 m/s round a closed loop of 24 m a side, sixteen to a loop. The camera
is 25 m up, looking across the grid. 60 warm-up frames, then 300 measured.
**Triangles drawn** counts the copies whose bounding sphere is in view by
the level their distance picks (the renderer doesn't count instance-batch
triangles itself).

## Results

Apple M4 Max (Metal), macOS 27.2.1, rustc 1.100.1, release, on a shared
machine (load average 44).

| copies | batch | levels | culling | triangles drawn | frame ms (p50 / p95 / p99) |
|---|---|---|---|---|---|
| 100,000 | standing | off | `PreferGpu` | 740,271,616 | 98.20 / 116.15 / 118.57 |
| 100,000 | standing | off | `PreferCpu` | 740,271,616 | 111.53 / 116.75 / 118.53 |
| 100,000 | standing | on (4) | `PreferGpu` | 4,794,528 | 3.96 / 4.56 / 4.66 |
| 100,000 | standing | on (4) | `PreferCpu` | 4,794,528 | 2.90 / 3.43 / 3.72 |
| 100,000 | driving | off | `PreferGpu` | 746,283,520 | 101.37 / 109.70 / 114.15 |
| 100,000 | driving | off | `PreferCpu` | 746,283,520 | 127.46 / 151.04 / 176.50 |
| 100,000 | driving | on (4) | `PreferGpu` | 4,822,152 | 5.47 / 5.91 / 6.41 |
| 100,000 | driving | on (4) | `PreferCpu` | 4,822,152 | 20.73 / 33.97 / 49.05 |

- Levels cut the triangles drawn 154 times and the frame 25 to 34 times.
- Standing copies with levels are cheapest culled cell by cell on the CPU
  (2.9 ms against 4.0 ms), as `BatchCulling::Auto` chooses for a batch of
  several levels (`LOD_SPLIT.md`).
- Driving copies with levels are cheapest on the GPU-driven path, where a
  compute pass places them and the culling pass picks their levels: the
  frame uploads no instance data. On the CPU path the engine places every
  copy and uploads it each frame (20.7 ms). `Auto` sends a path batch to
  the GPU-driven path.
