# Instance paths: instances that move along paths, against setting every transform

What it costs when every instance of a 10,000- or 100,000-instance batch
moves every frame: as a path batch (`Graphics::create_path_batch`; a
compute pass places the instances on the GPU-driven path, the engine
places them on the CPU path), or with the game placing them itself, with
the same arithmetic, and handing every transform over with
`Graphics::set_instance_transforms`.

## How to run it

```sh
cargo test --release --lib --features gpu-tests instance_paths_benchmark -- --ignored --nocapture
```

The benchmark (`src/render/instance_paths_bench.rs`) opens no window: it
draws into an offscreen 1280x720 texture with the real 3D renderer (4x
MSAA, sun shadows with four cascades, 80 m) and waits for the GPU after
every frame.

## The scene

- A grid of 32 x 32 blocks, 20 m apart, with a closed path round each
  (1,024 paths). Every instance drives round one block in a lane 1.5 m
  off its path, at 6 to 16 m/s, half of them the other way round: every
  instance moves every frame. Boxes of 0.8 x 0.6 x 1.8 m, seen from 120 m
  up and 260 m back.
- 60 warm-up frames, then 600 measured frames at 1/60 s each, per row.
- **batch bytes** is the instance batch data written to the GPU a frame;
  **all bytes** everything written (uniforms included; a path batch's
  clock is 64 of them). Both are exact, counted by the renderer's upload
  counters.
- **hand-over ms** is the game thread's time from the frame's first call
  until the renderer has taken the motion: for a path batch the clock and
  the engine's flush (on the CPU path, placing every instance and moving
  them); for `set_instance_transforms` placing every instance in the
  game, the call, and the renderer taking the moves. **frame ms** is that
  plus preparing, recording and submitting the frame, until the GPU
  finished it.
- **own allocations** are the allocations the engine's and the renderer's
  own code made in the hand-over and in preparing the batches (wgpu's own,
  for a write or a pass, aren't counted), the most in any measured frame.

## Results

Apple M4 Max (Metal), macOS, rustc 1.100.1, release, `--features 3d`. The
machine was shared with other builds, so the times are the two runs'
medians (run 1 / run 2); bytes and allocations were the same in both.

| instances | route | moved by | batch bytes a frame | all bytes a frame | hand-over ms, p50 | frame ms, p50 | own allocations a frame |
|---|---|---|---|---|---|---|---|
| 10,000 | GPU-driven | path batch | 0 | 288 | 0.03 / 0.11 | 1.30 / 4.12 | 0 |
| 10,000 | GPU-driven | `set_instance_transforms` | 952 KiB | 952 KiB | 1.97 / 2.00 | 4.56 / 5.33 | 32 |
| 10,000 | CPU | path batch | 781 KiB | 781 KiB | 1.66 / 1.69 | 4.25 / 5.26 | 1 |
| 10,000 | CPU | `set_instance_transforms` | 781 KiB | 781 KiB | 0.83 / 1.79 | 3.71 / 4.76 | 1 |
| 100,000 | GPU-driven | path batch | 0 | 288 | 0.12 / 0.11 | 3.90 / 4.34 | 0 |
| 100,000 | GPU-driven | `set_instance_transforms` | 9.2 MiB | 9.2 MiB | 23.5 / 9.2 | 49.0 / 16.1 | 32 |
| 100,000 | CPU | path batch | 7.6 MiB | 7.6 MiB | 16.6 / 11.8 | 40.6 / 17.3 | 1 |
| 100,000 | CPU | `set_instance_transforms` | 7.6 MiB | 7.6 MiB | 17.7 / 12.9 | 40.4 / 24.2 | 1 |

p95 and p99 frame times, run 2: GPU path batch 7.5 / 12.6 ms (10,000)
and 7.3 / 11.3 ms (100,000); GPU `set_instance_transforms` 19.6 / 41.0 ms
and 38.3 / 58.3 ms.

## Reading it

- On the GPU-driven path a path batch uploads no instance data at all: a
  frame writes its clock, and the compute pass places 100,000 instances
  and fits their cells' boxes before culling. The game thread's cost
  doesn't grow with the instances (about 0.1 ms, the frame's other work),
  and a frame of 100,000 moving instances costs about what a frame of
  10,000 does.
- Setting every transform uploads 96 bytes an instance (the GPU-driven
  records) or 80 (the CPU path's vertices) and works out every instance's
  sphere and cell on the CPU: at 100,000 instances, 9 to 24 ms of the
  game thread.
- On the CPU path (and WebGL2) a path batch does what the game would: the
  same placement, the same moves. It costs about the same, and the game
  doesn't write it.
- The allocations of `set_instance_transforms` on the GPU-driven path, and
  the one a frame of the CPU path's moves, are the existing move
  machinery's, not the path batches' (the path batch on the CPU path
  moves its instances through the same machinery).
