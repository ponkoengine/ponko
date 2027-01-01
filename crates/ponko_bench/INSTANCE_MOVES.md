# Instance moves: moving a few instances against replacing every transform

What it costs to move 1% of a 100,000-instance batch every frame: by
replacing every transform of the batch (`Graphics::update_instance_batch`,
the only way before `set_instance_transforms`), or by moving just those
instances (`Graphics::set_instance_transforms`), on the GPU-driven and the
CPU path.

## How to run it

```sh
cargo test --release --lib --features gpu-tests instance_moves_benchmark -- --ignored --nocapture
```

The benchmark (`src/render/instance_moves_bench.rs`) opens no window: it
draws into an offscreen 1280x720 texture with the real 3D renderer (4x MSAA,
sun shadows with four cascades, 80 m) and waits for the GPU after every
frame.

## The scene

- One batch of 99,856 cubes (316 x 316, 1 m apart), seen from 40 m up and
  60 m back over its middle; the default cell size, so the batch has a few
  hundred cells of at most 256 instances.
- Every frame 998 instances (1%) bob up and down within their cell, and a
  different 1% each frame (100 slices, in turn).
- 60 warm-up frames, then 600 measured frames, per row.
- **`update_instance_batch`**: the game keeps every transform and hands the
  batch all of them again (the engine sorts and clusters them again; on the
  GPU-driven path the renderer writes them over the old ones where they are,
  on the CPU path it makes the batch again).
  **`set_instance_transforms`, one run**: one call for 998 consecutive
  instances. **1,000 scattered**: 998 calls of one instance each, every
  100th instance of the batch (the worst case for joining writes).
- **KiB uploaded a frame** is the batch data written to the GPU (exact,
  counted by the renderer's upload counters). **hand-over ms** is the game
  thread's time from the first call until the renderer has taken the moves:
  the engine's calls, working out the moved instances' spheres and their
  cells' boxes, and writing the records. **frame ms** is that plus
  preparing, recording and submitting the frame, until the GPU finished it.

## Results (2026-12-10)

Apple M4 Max, Metal (wgpu 30.0.1), macOS; rustc 1.100.1, release profile,
features `3d` plus the defaults. The machine was shared with other builds
(1-minute load average 35 to 57 during the runs), so times move by up to a
factor of two from run to run; the bytes don't move at all, and in every
run the ratios between the rows are as below. Four runs; p50 of each run,
then the range over the runs.

| path | handed over by | KiB uploaded a frame | hand-over ms, p50 | frame ms, p50 |
|---|---|---|---|---|
| GPU | `update_instance_batch` | 9,377 | 7.1–14.0 | 13.0–25.9 |
| GPU | `set_instance_transforms`, one run | 94 | 0.12–0.34 | 2.2–5.7 |
| GPU | `set_instance_transforms`, 1,000 scattered | 332 | 0.72–1.72 | 3.3–8.2 |
| CPU | `update_instance_batch` | 7,801 | 8.4–13.1 | 16.2–24.3 |
| CPU | `set_instance_transforms`, one run | 78 | 0.11–0.31 | 2.2–6.5 |
| CPU | `set_instance_transforms`, 1,000 scattered | 266 | 0.69–1.67 | 3.0–10.1 |

The least disturbed run, with p99s:

| path | handed over by | hand-over ms (p50 / p99) | frame ms (p50 / p95 / p99) |
|---|---|---|---|
| GPU | `update_instance_batch` | 7.06 / 23.8 | 13.00 / 25.38 / 37.27 |
| GPU | `set_instance_transforms`, one run | 0.119 / 0.345 | 2.24 / 3.07 / 3.66 |
| GPU | `set_instance_transforms`, 1,000 scattered | 0.720 / 1.546 | 3.28 / 3.99 / 4.70 |
| CPU | `update_instance_batch` | 12.38 / 84.7 | 20.35 / 83.88 / 106.70 |
| CPU | `set_instance_transforms`, one run | 0.151 / 0.356 | 2.48 / 4.37 / 6.80 |
| CPU | `set_instance_transforms`, 1,000 scattered | 0.722 / 1.554 | 2.99 / 4.45 / 4.90 |

Moving 1% of the batch uploads 1% of the records (94 KiB: 998 records of
96 bytes, a few cell boxes and the block's header; 78 KiB on the CPU path,
80-byte instances) where replacing every transform uploads all of them
(9.2 MiB, 7.6 MiB), and hands over 40 to 80 times faster (the ratio of
the two rows' p50s within each run). The frame, which also draws 100,000
instances and their shadows, is 3.5 to 8 times faster.

Scattered instances upload more (332 KiB: neighbours up to 15 instances
apart are joined, unchanged ones between them included) and cost more to
hand over: each touched cell's box is worked out again from all of its
instances, and each moved range is one copy. Those copies are gathered
into one staging upload and submitted at once. Written one by one
instead, as a `Queue::write_buffer` each (wgpu makes a staging buffer for
every call), the same frames took 2.0–2.2 ms to hand over (frame
5.8–7.7 ms, p50, on the same machine at a load average of 19 to 33):

| path | 1,000 scattered, written one by one | hand-over ms (p50 / p99) | frame ms (p50 / p95 / p99) |
|---|---|---|---|
| GPU | two runs | 2.103 / 3.366, 2.186 / 5.879 | 5.92 / 8.80 / 9.92, 5.78 / 9.69 / 13.31 |
| CPU | two runs | 2.062 / 17.283, 2.018 / 2.478 | 7.74 / 20.32 / 33.59, 5.80 / 8.24 / 8.99 |

Not measured: other GPUs and backends (Vulkan, DirectX 12, WebGPU, WebGL2),
and custom values (a batch with them takes 112-byte records on the
GPU-driven path; changing them uploads the changed instances alone, as
emissive strengths do).
