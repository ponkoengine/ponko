# Check results: Linux

<!-- Maturity: not a feature. A record of runs of the list of checks on Linux.
     -->

What ran of the list of checks (`scripts/checks.yml`) on Linux, when, on what,
and what came out. Each run adds a section at the top; older runs stay below.
A check that is skipped or needs a person is listed as such, never counted as
passed.

Runs in a container (`scripts/linux-container.sh`, see "Linux in a container"
in [Contributing](../contributing.md#linux-in-a-container)) use Mesa's software
drivers: they say that the engine builds, its tests pass and the games open
windows and play on Linux, not how it behaves on a hardware driver or a
desktop session. Runs on real desktops follow
[the Linux checklist](../../../scripts/checklists/linux-full-run.md) and are
recorded on issue #500.

## 2026-12-07: in a container on an Apple silicon Mac (#500)

The first Linux run since the hosted checks went away, with
`scripts/linux-container.sh`. **Not a desktop:** Mesa's software drivers, a
virtual X server and a headless Wayland compositor (see "What it can't show"
below).

**Machine.** Apple M4 Max host, colima VM (8 CPUs, 20 GB, Linux
6.8.0-117-generic aarch64), container Debian 13 (trixie) arm64. Vulkan:
lavapipe, `llvmpipe (LLVM 19.1.7, 128 bits)`, Mesa 25.0.7, Vulkan 1.4.305.
OpenGL: llvmpipe, OpenGL 4.5 core. Xvfb at 1920x1080, cage (wlroots,
headless backend, pixman), PipeWire 1.4.2 with a null sink. The host
was shared with other builds.

**Toolchains.** Rust 1.100.1 (stable), 1.95 (MSRV); cargo-nextest,
mdBook 0.5.4, cbindgen 0.29.2, wasm-bindgen 0.2.130,
cargo-semver-checks 0.51.0, cargo-public-api 0.52.0, Node with
Playwright's Chromium, Firefox and WebKit, WASI SDK 34.

**Revision.** `main` at `105fa4e7` (with this record's branch), apart from
the reruns noted.

### The list (`run-checks.py`)

| Job | Result |
|---|---|
| leaks, fmt (13 steps), reference-images, feature-deps | pass |
| clippy, 32 legs | 30 pass; `steam` and `C library with every feature` failed on a test's `i8` buffer where Arm Linux's `c_char` is unsigned: fixed in #880 and rerun, pass |
| clippy (every leg compiling the window + 3D tests), msrv, test | failed to compile on `main` before `105fa4e7`: the GPU tests' surface helper was dead code off macOS. Fixed in #866; the numbers in this table are after it |
| msrv (1.95) | pass |
| test: `cargo test --workspace` | run as `cargo nextest run --workspace` (one process per test; the plain run takes over two hours here because the GPU tests take turns) plus `cargo test --workspace --doc` and `cargo build --workspace --examples`. **7150 tests: 7132 passed, 18 failed, 74 skipped**; doctests and examples pass. Failures: 15 on lavapipe (#891), the video-memory test (fixed in #881), a particle hash recorded on macOS (fixed in #894), a C scenario test (fixed on `main` in #883) |
| docs | failed: two redundant `ComputePass` links (`-D warnings`). Fixed in #892; the docs job's three commands pass after it |
| book | pass (maturity, `mdbook build`, the guide's Rust snippets) |
| native | the C header check failed (`PONKO_MAX_JOYSTICKS` order), already fixed on `main` by #870; the release C library, exports, CMake build, `ctest` and the C++ validation bundle pass |
| templates, validation-bundles | pass |
| package-smoke | pass (every step, windowed included, after the image got `python-is-python3`: `xvfb-run` starts `python`) |
| server-container | pass (hadolint, the server image, a client joins, a clean stop), after the image got the Docker CLI |
| semver | pass |
| api-snapshots | the listing is refused on Linux aarch64 by design (it is made on x86-64 Linux or macOS); its naming check passes |
| web (wasm clippy and builds, 20 steps) | pass |
| web-smoke-runner, and the same tests in web-smoke | 208 of 209: the gallery's example list missed `hdr_display` and `joystick`, already fixed on `main` by #879 |
| web-smoke, browser runs | 24 pass (Chromium, Firefox and WebKit; WebGL2 and WebGPU fixtures; multiplayer, replication, video, the editor's saves, the gallery). 3 fail where headless Chromium's WebGPU device is destroyed as it opens and the fallback finds the canvas taken: #907. The C++ game fails to build here: Debian's Node 20 can't compile wasm with GC types (the Mac used Node 26): a gap of the image |
| test-features (27 steps; built partway on this branch at `f1ad9448`) | 25 pass. `Text shaping and system fonts`: its two GPU tests failed on lavapipe, the asset-group one (#891) and the video-memory one (fixed in #881). `Accessibility adapter over AT-SPI`: timed out (10 s) waiting for the window on the bus while the machine was loaded; run again alone, it passed twice |
| miri, soak, known-content | not run (time; soak and known-content are opt-in) |

### The `render::` tests

`cargo test -p ponko --lib --features 3d render_test`, `PONKO_REQUIRE_GPU=1`.

| Backend | Passed | Failed | Skipped for a missing capability |
|---|---|---|---|
| Vulkan (lavapipe), through nextest, 6 at once | 782 of 798 | 16: 11 crowd, 2 animation-pointer, 2 asset-group tests draw nothing (#891); the video-memory test (fixed in #881) | 17: 2x and 8x multisampling, 2x scene colour and depth, the mesh-shader prototype on a software adapter |
| OpenGL (llvmpipe), `cargo test`, 4 at once | 231 | 567 (264 from the GPU tests' fixtures giving textures `view_formats` the device can't have: #884) | 42 ignored by cargo; 66 capability skips (texture slots, GI, light shafts, ray queries, 8x MSAA) |

With four devices at once in one process (`PONKO_GPU_TESTS_AT_ONCE=4`), the Vulkan run died of a segmentation fault after about 130 tests (#891); one process per test did not.

`Graphics::video_memory()` on lavapipe (#794): `VK_EXT_memory_budget` is there; `total` and `budget` are the VM's whole memory (20928016384) and `used` everyone's use of it. Before #881 it said `shared: false` and the growth check failed (0 MiB more for a 256 MiB texture); after, `shared: true` and the check is skipped there with its reason. A software device says nothing about a real card's heaps.

### The reference games, in windows

Release builds. Each game ran 40 s in a window, then a screenshot (all three draw their title screens on both):

| | X11 (Xvfb) | Wayland (cage, headless) |
|---|---|---|
| coin_dash | pass | pass |
| ember_hop | pass | pass |
| shard_grove | pass | pass |
| coin_dash walk-through (`--smoke window`) | pass, 1 round won | pass |
| ember_hop walk-through | pass, both levels, saves and loads | pass |
| `ponko package --example coin_dash` (release, its own smoke run), unpacked elsewhere, walk-through | pass | pass |

Also: the default-features `cargo build` passes; the Coin Dash package built on Debian plays its walk-through headless and in an X11 window on **Fedora 43** with only Mesa's drivers, Xvfb and the window libraries installed (no Rust). Sound went to PipeWire's null sink: nobody listened.

### What it can't show

A hardware driver (NVIDIA; Mesa on an Intel or AMD card), GNOME and KDE sessions, HiDPI scaling, fullscreen modes on a monitor, cursor grab with a real pointer, the clipboard with another program, a gamepad, sound a person hears, and the getting-started package list on fresh installs of Ubuntu, Fedora and Arch. Those stay on [the Linux checklist](../../../scripts/checklists/linux-full-run.md) (#500).
