# Workspace test coverage

<!-- Maturity: not a feature. How test coverage is measured. -->

Coverage records which Rust source lines the tests execute. It includes the
headless and offscreen GPU tests in the default workspace suite and the
doctests. Run it on a machine where the offscreen tests can acquire a GPU
adapter, and check the test log for adapter skips before recording a baseline.

```sh
rustup component add llvm-tools-preview --toolchain nightly
cargo install --locked cargo-llvm-cov --version 0.9.2
cargo +nightly llvm-cov --workspace --doctests --json --output-path target/coverage.json
python3 scripts/coverage-report.py target/coverage.json
```

The Rust compiler guide explains the instrumentation. The cargo-llvm-cov
documentation describes nightly doctest support. [Rust compiler guide](https://doc.rust-lang.org/rustc/instrument-coverage.html) · [cargo-llvm-cov documentation](https://github.com/taiki-e/cargo-llvm-cov)

The table groups mapped Rust lines by crate and top-level source module.
It excludes integration tests, examples and separate `*_test.rs` files.
Inline tests can contribute lines when LLVM maps them in the source file.
The total divides executed lines by mapped lines across the workspace.
Source compiled out on the host or by the selected features is absent from
the denominator. Record the revision, toolchain, OS and GPU adapter with
each baseline. Keep the raw export in `target/`.

## Public functions

Build rustdoc JSON with the default features for the workspace's Rust
libraries, then pass those files alongside the coverage export.

```sh
for crate in ponko ponko_aseprite ponko_ecs ponko_ffi ponko_image_diff ponko_lobby ponko_mcp ponko_unity; do
    cargo +nightly rustdoc --lib -p "$crate" -- -Z unstable-options --output-format json || exit
done
python3 scripts/coverage-report.py target/coverage.json --rustdoc target/doc/ponko*.json
```

The inventory includes public free functions, public inherent methods and
public trait defaults with bodies. It uses rustdoc's public paths and LLVM's
function counts. Any executed generic instantiation counts as evidence for
that source function. An **unexecuted** body has a mapped entry with zero
executions. An **unmapped** body has no matching entry. That can happen when
a generic function has no compiled instantiation or the source is emitted
by a macro. Inspect the source and any platform-specific uses before using
either result in an API stability decision.


The inventory at `5df91c09` contains 107 unexecuted bodies and 14 unmapped
bodies (without the doctests' executions, see the baseline below). [Public API inventory](https://github.com/ponkoengine/ponko/blob/main/scripts/coverage-unexecuted-api.md)

## Baseline

Measured for 0.2.1 on `main` at `5df91c09` on 2026-12-09, on macOS 27.2.1
with an Apple M4 Max running Metal (adapter "Apple M4 Max (Metal)"), Rust
`1.102.0-nightly (522d96a57 2026-12-05)`, cargo-llvm-cov `0.9.2`, and
`RUST_TEST_THREADS=4`, with the command above (plus `--no-fail-fast`). The
instrumented workspace run passed 12,284 tests, including headless tests,
offscreen GPU tests and doctests, with 0 failed and no render test skipped
for want of an adapter. The 75 tests ignored by the default workspace suite
remain outside the run.

**This figure leaves out what only the doctests execute.** cargo-llvm-cov's
own export over all 5,673 binaries (5,022 of them doctests) was still
running after 33 minutes on a loaded machine and was stopped; the export
was redone over the 651 test, example and program binaries with the same
profile data and filters (`llvm-cov export` with the merged profile). The
modules that only re-export items (`ponko::d2`, `ponko::d3`,
`ponko::draw_space`, `ponko::math`, `ponko::particles`, `ponko::prelude`,
`ponko::terrain`, the `ponko_ecs` root) are absent from the table for that
reason, and lines a doctest alone runs count as mapped but unexecuted in
the modules that remain. Treat it as a lower bound next to the previous
baselines, which included the doctests: 90.2% (246,559 of 273,433 lines)
on the 0.2.0-rc.1 candidate (`de9ff614`, 2026-11-27) and 90.0% (230,846 of
256,615 lines) at `01718c9b`.

| Module | Lines executed | Lines mapped | Coverage |
|---|---:|---:|---:|
| `ponko` | 21 | 30 | 70.0% |
| `ponko::access` | 459 | 471 | 97.5% |
| `ponko::actions` | 303 | 326 | 92.9% |
| `ponko::ai` | 1,557 | 1,647 | 94.5% |
| `ponko::alloc_count` | 149 | 149 | 100.0% |
| `ponko::anim` | 184 | 196 | 93.9% |
| `ponko::aseprite` | 412 | 463 | 89.0% |
| `ponko::asset_cache` | 56 | 56 | 100.0% |
| `ponko::assets` | 3,216 | 3,435 | 93.6% |
| `ponko::attach` | 146 | 147 | 99.3% |
| `ponko::audio` | 4,577 | 4,927 | 92.9% |
| `ponko::camera` | 1,112 | 1,167 | 95.3% |
| `ponko::camera2d` | 111 | 111 | 100.0% |
| `ponko::color` | 145 | 145 | 100.0% |
| `ponko::console` | 383 | 445 | 86.1% |
| `ponko::control` | 4,251 | 4,484 | 94.8% |
| `ponko::crash` | 1,499 | 1,706 | 87.9% |
| `ponko::ctx` | 848 | 983 | 86.3% |
| `ponko::debug` | 1,060 | 1,108 | 95.7% |
| `ponko::diagnostics` | 276 | 285 | 96.8% |
| `ponko::ecs` | 54 | 54 | 100.0% |
| `ponko::edit2d` | 312 | 315 | 99.0% |
| `ponko::edit3d` | 589 | 601 | 98.0% |
| `ponko::editor` | 1,216 | 1,321 | 92.1% |
| `ponko::editor_document` | 360 | 397 | 90.7% |
| `ponko::error` | 89 | 93 | 95.7% |
| `ponko::events` | 557 | 568 | 98.1% |
| `ponko::flow` | 206 | 207 | 99.5% |
| `ponko::frame_pool` | 24 | 24 | 100.0% |
| `ponko::game` | 2,574 | 3,583 | 71.8% |
| `ponko::gamepad` | 55 | 153 | 35.9% |
| `ponko::gamepad_sdl` | 1,329 | 1,390 | 95.6% |
| `ponko::gamepad_web` | 544 | 547 | 99.5% |
| `ponko::gfx` | 784 | 864 | 90.7% |
| `ponko::handle` | 489 | 499 | 98.0% |
| `ponko::hierarchy` | 1,124 | 1,175 | 95.7% |
| `ponko::hot_reload` | 132 | 135 | 97.8% |
| `ponko::input` | 4,365 | 4,621 | 94.5% |
| `ponko::inspector` | 1,188 | 1,434 | 82.8% |
| `ponko::inspector_debug` | 205 | 211 | 97.2% |
| `ponko::inspector_keys` | 203 | 230 | 88.3% |
| `ponko::inspector_scene` | 945 | 1,185 | 79.7% |
| `ponko::inventory` | 327 | 357 | 91.6% |
| `ponko::jobs` | 178 | 182 | 97.8% |
| `ponko::light2d` | 511 | 525 | 97.3% |
| `ponko::locale` | 574 | 614 | 93.5% |
| `ponko::logs` | 182 | 200 | 91.0% |
| `ponko::mip_limit` | 60 | 60 | 100.0% |
| `ponko::mods` | 992 | 1,074 | 92.4% |
| `ponko::nav3d` | 2,042 | 2,100 | 97.2% |
| `ponko::net` | 11,516 | 12,077 | 95.4% |
| `ponko::origin` | 176 | 182 | 96.7% |
| `ponko::particles2d` | 635 | 653 | 97.2% |
| `ponko::perf` | 151 | 229 | 65.9% |
| `ponko::perf_report` | 969 | 1,066 | 90.9% |
| `ponko::physics` | 910 | 931 | 97.7% |
| `ponko::physics3d` | 3,336 | 3,535 | 94.4% |
| `ponko::physics3d_moved` | 6 | 12 | 50.0% |
| `ponko::physics_links` | 145 | 156 | 92.9% |
| `ponko::profiler` | 748 | 859 | 87.1% |
| `ponko::query` | 14 | 14 | 100.0% |
| `ponko::random` | 118 | 118 | 100.0% |
| `ponko::reflect` | 3,603 | 3,940 | 91.4% |
| `ponko::render` | 43,843 | 48,816 | 89.8% |
| `ponko::residency` | 250 | 261 | 95.8% |
| `ponko::scenario` | 1,086 | 1,150 | 94.4% |
| `ponko::scene` | 651 | 681 | 95.6% |
| `ponko::schedule` | 635 | 643 | 98.8% |
| `ponko::schema` | 150 | 150 | 100.0% |
| `ponko::scope` | 206 | 218 | 94.5% |
| `ponko::server` | 325 | 338 | 96.2% |
| `ponko::sheet` | 113 | 113 | 100.0% |
| `ponko::skeleton2d` | 5,672 | 6,385 | 88.8% |
| `ponko::spatial` | 327 | 328 | 99.7% |
| `ponko::sprite_material` | 202 | 221 | 91.4% |
| `ponko::state` | 256 | 267 | 95.9% |
| `ponko::storage` | 571 | 629 | 90.8% |
| `ponko::streaming` | 968 | 1,036 | 93.4% |
| `ponko::suggest` | 36 | 37 | 97.3% |
| `ponko::system_view` | 252 | 258 | 97.7% |
| `ponko::systems` | 32 | 32 | 100.0% |
| `ponko::text` | 1,317 | 1,368 | 96.3% |
| `ponko::texture` | 62 | 62 | 100.0% |
| `ponko::three` | 31,947 | 33,984 | 94.0% |
| `ponko::tilemap` | 1,884 | 2,039 | 92.4% |
| `ponko::time` | 291 | 295 | 98.6% |
| `ponko::ui` | 9,474 | 9,863 | 96.1% |
| `ponko::water` | 2,254 | 2,510 | 89.8% |
| `ponko::web_rumble` | 272 | 275 | 98.9% |
| `ponko::window` | 762 | 842 | 90.5% |
| `ponko_aseprite` | 164 | 175 | 93.7% |
| `ponko_aseprite::render` | 361 | 409 | 88.3% |
| `ponko_aseprite::tiles` | 87 | 93 | 93.5% |
| `ponko_bench` | 57 | 1,266 | 4.5% |
| `ponko_bench::actions` | 0 | 53 | 0.0% |
| `ponko_bench::ai` | 0 | 204 | 0.0% |
| `ponko_bench::alloc` | 82 | 188 | 43.6% |
| `ponko_bench::archetypes` | 136 | 217 | 62.7% |
| `ponko_bench::bin` | 966 | 1,680 | 57.5% |
| `ponko_bench::debug_draw` | 0 | 76 | 0.0% |
| `ponko_bench::determinism` | 0 | 70 | 0.0% |
| `ponko_bench::ecs_suite` | 647 | 861 | 75.1% |
| `ponko_bench::extraction` | 0 | 157 | 0.0% |
| `ponko_bench::frame2d` | 0 | 131 | 0.0% |
| `ponko_bench::gltf_scenes` | 0 | 123 | 0.0% |
| `ponko_bench::hooks` | 59 | 109 | 54.1% |
| `ponko_bench::membership` | 284 | 768 | 37.0% |
| `ponko_bench::mods` | 0 | 123 | 0.0% |
| `ponko_bench::nav3d` | 0 | 113 | 0.0% |
| `ponko_bench::net` | 0 | 51 | 0.0% |
| `ponko_bench::own` | 499 | 522 | 95.6% |
| `ponko_bench::par_archetypes` | 0 | 86 | 0.0% |
| `ponko_bench::particles2d` | 0 | 50 | 0.0% |
| `ponko_bench::particles3d` | 0 | 49 | 0.0% |
| `ponko_bench::physics` | 0 | 175 | 0.0% |
| `ponko_bench::physics3d` | 0 | 400 | 0.0% |
| `ponko_bench::query_cache` | 0 | 65 | 0.0% |
| `ponko_bench::query_filters` | 73 | 141 | 51.8% |
| `ponko_bench::query_policy` | 294 | 473 | 62.2% |
| `ponko_bench::render_report` | 1,426 | 1,450 | 98.3% |
| `ponko_bench::report` | 240 | 269 | 89.2% |
| `ponko_bench::required` | 68 | 136 | 50.0% |
| `ponko_bench::rollback` | 0 | 432 | 0.0% |
| `ponko_bench::schedule` | 0 | 187 | 0.0% |
| `ponko_bench::scoreboard` | 60 | 136 | 44.1% |
| `ponko_bench::skeleton2d` | 0 | 165 | 0.0% |
| `ponko_bench::sparse_set` | 616 | 803 | 76.7% |
| `ponko_bench::sprites` | 0 | 76 | 0.0% |
| `ponko_bench::streaming` | 83 | 206 | 40.3% |
| `ponko_bench::text` | 0 | 45 | 0.0% |
| `ponko_bench::tilemap` | 0 | 45 | 0.0% |
| `ponko_bench::ui_draw` | 0 | 92 | 0.0% |
| `ponko_bench::ui_list` | 0 | 45 | 0.0% |
| `ponko_cli` | 125 | 135 | 92.6% |
| `ponko_cli::cook` | 3,253 | 3,771 | 86.3% |
| `ponko_cli::editor` | 274 | 291 | 94.2% |
| `ponko_cli::image_diff` | 38 | 41 | 92.7% |
| `ponko_cli::new` | 329 | 348 | 94.5% |
| `ponko_cli::pack` | 653 | 688 | 94.9% |
| `ponko_cli::package` | 3,526 | 4,759 | 74.1% |
| `ponko_cli::schema` | 64 | 81 | 79.0% |
| `ponko_cli::templates` | 164 | 167 | 98.2% |
| `ponko_cli::textures` | 741 | 822 | 90.1% |
| `ponko_ecs::access` | 54 | 54 | 100.0% |
| `ponko_ecs::borrow` | 143 | 144 | 99.3% |
| `ponko_ecs::bundle` | 11 | 11 | 100.0% |
| `ponko_ecs::change` | 654 | 664 | 98.5% |
| `ponko_ecs::commands` | 171 | 179 | 95.5% |
| `ponko_ecs::entity` | 421 | 429 | 98.1% |
| `ponko_ecs::hooks` | 307 | 310 | 99.0% |
| `ponko_ecs::par` | 43 | 44 | 97.7% |
| `ponko_ecs::query` | 2,350 | 2,393 | 98.2% |
| `ponko_ecs::raw` | 63 | 72 | 87.5% |
| `ponko_ecs::required` | 40 | 41 | 97.6% |
| `ponko_ecs::slots` | 173 | 177 | 97.7% |
| `ponko_ecs::snapshot` | 288 | 305 | 94.4% |
| `ponko_ecs::storage` | 584 | 610 | 95.7% |
| `ponko_ecs::view` | 727 | 749 | 97.1% |
| `ponko_ecs::world` | 1,294 | 1,331 | 97.2% |
| `ponko_ffi` | 749 | 771 | 97.1% |
| `ponko_ffi::access` | 164 | 168 | 97.6% |
| `ponko_ffi::action_lookup` | 151 | 162 | 93.2% |
| `ponko_ffi::actions` | 398 | 402 | 99.0% |
| `ponko_ffi::ai` | 388 | 400 | 97.0% |
| `ponko_ffi::ai_columns` | 228 | 229 | 99.6% |
| `ponko_ffi::ai_world` | 298 | 299 | 99.7% |
| `ponko_ffi::animator` | 587 | 598 | 98.2% |
| `ponko_ffi::aseprite` | 53 | 59 | 89.8% |
| `ponko_ffi::asset_groups` | 268 | 276 | 97.1% |
| `ponko_ffi::asset_sources` | 163 | 169 | 96.4% |
| `ponko_ffi::attach` | 9 | 9 | 100.0% |
| `ponko_ffi::attach3d` | 3 | 3 | 100.0% |
| `ponko_ffi::audio3d` | 245 | 245 | 100.0% |
| `ponko_ffi::audio_curves` | 108 | 110 | 98.2% |
| `ponko_ffi::audio_mixer` | 407 | 418 | 97.4% |
| `ponko_ffi::audio_music` | 441 | 447 | 98.7% |
| `ponko_ffi::buffer_motion` | 16 | 16 | 100.0% |
| `ponko_ffi::builtins` | 54 | 69 | 78.3% |
| `ponko_ffi::camera_rigs` | 828 | 839 | 98.7% |
| `ponko_ffi::changes` | 207 | 207 | 100.0% |
| `ponko_ffi::collision_ex` | 510 | 533 | 95.7% |
| `ponko_ffi::collision_files` | 30 | 33 | 90.9% |
| `ponko_ffi::component_hooks` | 236 | 250 | 94.4% |
| `ponko_ffi::console` | 131 | 153 | 85.6% |
| `ponko_ffi::contacts3d` | 252 | 253 | 99.6% |
| `ponko_ffi::controllers` | 557 | 596 | 93.5% |
| `ponko_ffi::crash` | 109 | 114 | 95.6% |
| `ponko_ffi::crowd` | 223 | 252 | 88.5% |
| `ponko_ffi::crowd_clips` | 95 | 101 | 94.1% |
| `ponko_ffi::ctx` | 925 | 962 | 96.2% |
| `ponko_ffi::debug` | 537 | 543 | 98.9% |
| `ponko_ffi::descriptors` | 474 | 477 | 99.4% |
| `ponko_ffi::descriptors_render` | 810 | 819 | 98.9% |
| `ponko_ffi::diagnostics` | 19 | 20 | 95.0% |
| `ponko_ffi::dimensions` | 110 | 123 | 89.4% |
| `ponko_ffi::far_cells` | 78 | 80 | 97.5% |
| `ponko_ffi::filters` | 115 | 115 | 100.0% |
| `ponko_ffi::flow` | 117 | 117 | 100.0% |
| `ponko_ffi::game` | 448 | 482 | 92.9% |
| `ponko_ffi::gltf_scenes` | 158 | 162 | 97.5% |
| `ponko_ffi::gpu` | 201 | 210 | 95.7% |
| `ponko_ffi::grid` | 111 | 114 | 97.4% |
| `ponko_ffi::handles` | 284 | 312 | 91.0% |
| `ponko_ffi::hdr_output` | 99 | 113 | 87.6% |
| `ponko_ffi::headless_ui` | 65 | 69 | 94.2% |
| `ponko_ffi::hierarchy` | 124 | 127 | 97.6% |
| `ponko_ffi::image_limits` | 120 | 122 | 98.4% |
| `ponko_ffi::ime` | 272 | 279 | 97.5% |
| `ponko_ffi::instance_cells` | 163 | 165 | 98.8% |
| `ponko_ffi::joysticks` | 259 | 298 | 86.9% |
| `ponko_ffi::key_labels` | 63 | 63 | 100.0% |
| `ponko_ffi::keys` | 152 | 154 | 98.7% |
| `ponko_ffi::large_terrain` | 234 | 239 | 97.9% |
| `ponko_ffi::levels` | 484 | 499 | 97.0% |
| `ponko_ffi::light_shafts` | 26 | 26 | 100.0% |
| `ponko_ffi::lightmap_bake` | 360 | 378 | 95.2% |
| `ponko_ffi::lights2d` | 215 | 217 | 99.1% |
| `ponko_ffi::loaders` | 59 | 59 | 100.0% |
| `ponko_ffi::lobby` | 242 | 263 | 92.0% |
| `ponko_ffi::locale` | 254 | 264 | 96.2% |
| `ponko_ffi::lod` | 107 | 107 | 100.0% |
| `ponko_ffi::media` | 350 | 355 | 98.6% |
| `ponko_ffi::messages` | 322 | 328 | 98.2% |
| `ponko_ffi::mod_code` | 71 | 111 | 64.0% |
| `ponko_ffi::mods` | 144 | 148 | 97.3% |
| `ponko_ffi::morph` | 199 | 218 | 91.3% |
| `ponko_ffi::motion` | 13 | 13 | 100.0% |
| `ponko_ffi::nav3d` | 374 | 401 | 93.3% |
| `ponko_ffi::nav_view` | 84 | 90 | 93.3% |
| `ponko_ffi::net` | 137 | 148 | 92.6% |
| `ponko_ffi::origin` | 52 | 52 | 100.0% |
| `ponko_ffi::particles` | 286 | 288 | 99.3% |
| `ponko_ffi::particles2d` | 207 | 215 | 96.3% |
| `ponko_ffi::perf` | 297 | 316 | 94.0% |
| `ponko_ffi::physics` | 393 | 408 | 96.3% |
| `ponko_ffi::physics3d` | 782 | 839 | 93.2% |
| `ponko_ffi::physics3d_stream` | 269 | 272 | 98.9% |
| `ponko_ffi::physics_pause` | 43 | 43 | 100.0% |
| `ponko_ffi::prediction` | 390 | 406 | 96.1% |
| `ponko_ffi::prefab` | 32 | 33 | 97.0% |
| `ponko_ffi::pressed` | 72 | 73 | 98.6% |
| `ponko_ffi::queries2d` | 474 | 477 | 99.4% |
| `ponko_ffi::queries3d` | 214 | 216 | 99.1% |
| `ponko_ffi::query_cache` | 113 | 113 | 100.0% |
| `ponko_ffi::ragdoll` | 113 | 113 | 100.0% |
| `ponko_ffi::readback` | 92 | 103 | 89.3% |
| `ponko_ffi::reflect` | 125 | 166 | 75.3% |
| `ponko_ffi::replicate` | 338 | 415 | 81.4% |
| `ponko_ffi::replication` | 379 | 398 | 95.2% |
| `ponko_ffi::replication_raw` | 300 | 308 | 97.4% |
| `ponko_ffi::required` | 26 | 26 | 100.0% |
| `ponko_ffi::residency` | 298 | 328 | 90.9% |
| `ponko_ffi::resources` | 155 | 157 | 98.7% |
| `ponko_ffi::retarget` | 208 | 220 | 94.5% |
| `ponko_ffi::rollback` | 321 | 334 | 96.1% |
| `ponko_ffi::rtc` | 48 | 52 | 92.3% |
| `ponko_ffi::save_migrations` | 315 | 321 | 98.1% |
| `ponko_ffi::saves` | 56 | 56 | 100.0% |
| `ponko_ffi::scenario` | 312 | 320 | 97.5% |
| `ponko_ffi::scenario_touch` | 52 | 52 | 100.0% |
| `ponko_ffi::scene` | 44 | 44 | 100.0% |
| `ponko_ffi::scene_lighting` | 164 | 165 | 99.4% |
| `ponko_ffi::scene_passes` | 88 | 91 | 96.7% |
| `ponko_ffi::shader_status` | 102 | 106 | 96.2% |
| `ponko_ffi::skeleton2d` | 636 | 658 | 96.7% |
| `ponko_ffi::skin` | 387 | 391 | 99.0% |
| `ponko_ffi::sky_kit` | 190 | 196 | 96.9% |
| `ponko_ffi::slice_loaders` | 156 | 170 | 91.8% |
| `ponko_ffi::sounds_started` | 41 | 41 | 100.0% |
| `ponko_ffi::sprite_material` | 175 | 178 | 98.3% |
| `ponko_ffi::states` | 212 | 215 | 98.6% |
| `ponko_ffi::steam` | 72 | 75 | 96.0% |
| `ponko_ffi::steam_lobby` | 152 | 159 | 95.6% |
| `ponko_ffi::steam_services` | 140 | 153 | 91.5% |
| `ponko_ffi::stencil` | 102 | 117 | 87.2% |
| `ponko_ffi::storage` | 145 | 147 | 98.6% |
| `ponko_ffi::storage_slots` | 31 | 31 | 100.0% |
| `ponko_ffi::stream` | 285 | 288 | 99.0% |
| `ponko_ffi::strips` | 217 | 222 | 97.7% |
| `ponko_ffi::terrain_files` | 20 | 20 | 100.0% |
| `ponko_ffi::text3d` | 124 | 126 | 98.4% |
| `ponko_ffi::text_shaping` | 101 | 104 | 97.1% |
| `ponko_ffi::three` | 2,525 | 2,625 | 96.2% |
| `ponko_ffi::tiles` | 136 | 143 | 95.1% |
| `ponko_ffi::touch` | 388 | 404 | 96.0% |
| `ponko_ffi::touch_layout` | 247 | 252 | 98.0% |
| `ponko_ffi::types` | 86 | 87 | 98.9% |
| `ponko_ffi::ui_access` | 396 | 420 | 94.3% |
| `ponko_ffi::ui_animation` | 284 | 294 | 96.6% |
| `ponko_ffi::ui_focus_hud` | 177 | 195 | 90.8% |
| `ponko_ffi::ui_immediate` | 40 | 40 | 100.0% |
| `ponko_ffi::ui_panel3d` | 97 | 97 | 100.0% |
| `ponko_ffi::ui_retained` | 1,510 | 1,533 | 98.5% |
| `ponko_ffi::ui_widgets` | 889 | 916 | 97.1% |
| `ponko_ffi::vehicle3d` | 111 | 112 | 99.1% |
| `ponko_ffi::video` | 124 | 191 | 64.9% |
| `ponko_ffi::viewports` | 360 | 371 | 97.0% |
| `ponko_ffi::water` | 546 | 560 | 97.5% |
| `ponko_ffi::window` | 737 | 980 | 75.2% |
| `ponko_image_diff` | 237 | 242 | 97.9% |
| `ponko_lobby` | 752 | 802 | 93.8% |
| `ponko_lobby::load` | 153 | 175 | 87.4% |
| `ponko_lobby::proxy` | 66 | 67 | 98.5% |
| `ponko_lobby::stun` | 48 | 51 | 94.1% |
| `ponko_macros` | 97 | 108 | 89.8% |
| `ponko_macros::replicate` | 97 | 123 | 78.9% |
| `ponko_mcp` | 1,744 | 1,894 | 92.1% |
| `ponko_mcp::web_bridge` | 0 | 168 | 0.0% |
| `ponko_unity` | 146 | 154 | 94.8% |
| `ponko_unity::animation` | 876 | 930 | 94.2% |
| `ponko_unity::baked` | 371 | 416 | 89.2% |
| `ponko_unity::binary` | 425 | 453 | 93.8% |
| `ponko_unity::builtin` | 52 | 52 | 100.0% |
| `ponko_unity::fbx` | 677 | 734 | 92.2% |
| `ponko_unity::glb` | 391 | 398 | 98.2% |
| `ponko_unity::hierarchy` | 478 | 507 | 94.3% |
| `ponko_unity::humanoid` | 320 | 345 | 92.8% |
| `ponko_unity::import` | 1,069 | 1,225 | 87.3% |
| `ponko_unity::material` | 120 | 140 | 85.7% |
| `ponko_unity::mesh` | 315 | 373 | 84.5% |
| `ponko_unity::project` | 57 | 73 | 78.1% |
| `ponko_unity::terrain` | 57 | 59 | 96.6% |
| `ponko_unity::texture` | 79 | 100 | 79.0% |
| `ponko_unity::value` | 111 | 124 | 89.5% |
| **Total** | **236,856** | **262,825** | **90.1%** |

## Modules below 40%

The review uses 40% mapped-line coverage to flag engine modules with more
than three fifths of their mapped lines unexecuted. The `ponko_bench`
modules remain visible in the baseline for context. Their workloads are
run as release benchmarks with their own commands and timing results.

| Module | Baseline | Decision |
|---|---:|---|
| `ponko::gamepad` | 35.9% | The tests exercise event translation. Verify the native input source with two real controllers, hot plugging, and rumble on Linux or Windows. [Manual controller checks](https://github.com/ponkoengine/ponko/issues/484) |
| `ponko_mcp::web_bridge` | 0.0% | A measurement gap, not a missing test: `tests/web_bridge.rs` drives the bridge through the `ponko-mcp` binary with a fake browser, and stops the process with a kill, so the child never writes its coverage profile. |
