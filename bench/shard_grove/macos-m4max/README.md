# Shard Grove GPU baseline: macOS, Apple M4 Max

The 3D reference game (`examples/shard_grove`, issue #454) at a fixed view,
measured with `PONKO_BENCH` on 2026-12-09.

| | |
|---|---|
| Machine | MacBook Pro, Apple M4 Max (14 CPU cores: 10 performance, 4 efficiency), 36 GB, macOS 27.2.1 (26B131), on mains power |
| GPU | Apple M4 Max, 32 GPU cores (integrated, unified memory), Metal 4. The engine's adapter report (`scripts/checklists/perf_get.py`): `Apple M4 Max`, backend `metal`, `integrated_gpu`, tier `desktop` (not forced); Metal gives no driver version |
| Revision | `main` at `5df91c09`, Rust 1.100.1 |
| Build | `ponko package --example shard_grove --features navmesh,physics3d --format folder` (release); the packaged program was run from an unrelated folder |
| Window | 1280 x 720 points on a Retina display, so the 3D image is 2560 x 1440 pixels (four times the pixels of the Windows baseline); the game's defaults, which the engine reports as the `high` level: SMAA, ambient occlusion (GTAO at half resolution), screen-space reflections, 4 shadow cascades at 2048, no GI, render scale 1.0 |
| View | The title screen: the camera circling the whole grove, the menu drawn over it |
| Run | `PONKO_BENCH=600`: 240 warm-up frames, then 600 measured, vsync off, drawn offscreen |
| Load | **Not a quiet machine.** The 1-minute load average was 54.7 to 61.3 for every run (`scripts/cpu_load.py`, in `runs.jsonl`): other builds were running, and another program (a windowed soak run of a game) was drawing on the same GPU the whole time |

Because another program shared the GPU, the eight runs split into two
groups. In four (runs 2, 5, 6, 8) the frame took 5.2 to 5.5 ms on average
and the GPU 5.2 to 5.4 ms; in the other four (1, 3, 4, 7) both grew to as much
as twice that (frame 7.3 to 10.9 ms on average, GPU 7.4 to 10.8 ms), with the extra time spread
over every pass: that is the GPU being time-sliced with the other program,
not the game. The baseline is the fast group; all eight runs are kept.

Medians, with the spread `(max - min) / median`:

| | Fast group (runs 2, 5, 6, 8) | Shared-GPU group (1, 3, 4, 7) | All 8 |
|---|---|---|---|
| fps | 185.8 (5.2%) | 96.5 (46.7%) | 160.1 (63.3%) |
| frame avg, ms | 5.38 (5.1%) | 10.36 | 6.38 |
| frame p50, ms | 5.37 (5.1%) | 11.05 | 5.83 |
| frame p95, ms | 5.81 (4.9%) | 12.82 | 8.91 |
| frame p99, ms | 6.44 (3.9%) | 14.30 | 9.57 |
| frame max, ms | 7.78 (37.4%) | 16.42 | 12.41 |
| GPU, ms | 5.37 (5.3%) | 10.25 | 6.41 |
| CPU systems, ms | 0.09 | 0.10 | 0.09 |
| CPU render, ms | 1.37 | 1.51 | 1.42 |
| draw calls | 56 to 61 | 57 to 61 | |

The slowest GPU passes in the fast group (median ms): opaque 1.50, GTAO
bilateral 1.27, screen reflections 0.99, GTAO horizons 0.47, bloom 0.28,
sprites 0.28, post 0.15, depth prepass 0.12. The frame is GPU-bound. The
occlusion depth pass writes no timestamps on Metal (an empty pass), so it is
left out of the pass list; the frame's GPU time includes it.

**The forced `baseline` tier** (`PONKO_GPU_TIER=baseline`, three runs,
`baseline-forced-<n>.json`): 821 fps median, p50 / p95 / p99 1.21 / 1.74 /
2.20 ms, but run 1 was slowed by the other program (295 fps) and runs 2 and 3
agree (821 fps each). It shows what the fallback costs on this GPU, not the
baseline of a machine of that tier, and the tier has no GPU timestamps, so it
has no GPU time.

`metal-<n>.json` and `baseline-forced-<n>.json` are the `PONKO_BENCH_OUT`
reports of each run; `runs.jsonl` has each run's tier, exit code and the load
before and after. A clean rerun on a quiet machine should land near the fast
group; if it doesn't, replace these numbers.

To measure again, from the package folder:

```sh
PONKO_BENCH=600 PONKO_BENCH_OUT=metal-1.json ./shard_grove
```
