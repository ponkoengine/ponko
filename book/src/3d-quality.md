# Graphics quality and cost

> **Maturity: [tested](maturity.md).** Game: Shard Grove, played headless by
> `tests/shard_grove.rs`. Tests: `tests/player_settings.rs`,
> `tests/mesh_levels.rs`, `tests/far_cells.rs`, `tests/texture_mip_limit.rs`
> and the quality, level-of-detail and occlusion render tests. Platforms:
> Linux, macOS and Windows, headless (the workspace tests in the list of
> checks). Graphics: offscreen render tests, required on Windows (DirectX 12
> on the WARP software adapter) and run on Linux and macOS only where a GPU is
> found. Missing: Shard Grove's frame-time baseline for the `baseline` and
> `webgl2` tiers (`desktop` is recorded on Windows and macOS) (#454).

How the same game runs on a phone and on a big graphics card, and what makes
a scene cheap to draw. The engine picks a quality by itself; most games only
offer it in their options.

| To | Read |
|---|---|
| know which quality a player gets, or set it | [Graphics quality](#graphics-quality) |
| fit in little video memory | [Video memory on small GPUs](#video-memory-on-small-gpus) |
| ask what the graphics card can do | [What this GPU can do](#what-this-gpu-can-do), [GPU tiers](#gpu-tiers) |
| know what drawing costs | [Cost](#cost), [Performance](performance.md), [Profiling](profiling.md) |
| draw far things with fewer triangles | [Levels of detail](#levels-of-detail), [Levels made from the mesh](#levels-made-from-the-mesh) |
| draw a forest or a town to the horizon | [Many copies that never move](#many-copies-that-never-move), [Far cells](#far-cells-towns-and-forests-kilometres-away) |
| skip what is behind walls | [Occlusion culling](#occlusion-culling) |

## Graphics quality

A 3D game starts with the quality its player's graphics card can draw,
without a setting:

1. **A first guess**, before the first frame:

   | Graphics card | Quality |
   |---|---|
   | none (a software renderer) | minimal |
   | WebGL2, OpenGL, the `Baseline` [tier](#gpu-tiers) | low |
   | integrated in a laptop's processor, a phone or tablet, unknown | medium |
   | Apple M series, a card of its own | high |

2. **One correction.** Once the shaders are built, the engine times 60
   frames that have something in 3D. When the GPU takes more than 14 ms for
   them (where it can't be timed: when frames take more than 22 ms and the
   processor isn't why), it goes one level lower and measures again, at most
   twice. It never goes up, and says what it did:
   `graphics quality: medium (Intel Iris Xe, 17.8 ms on high)`.
3. **Then it stays.** The result is kept with the card's name in
   `graphics-quality.json` in the player's storage (`ctx.storage`), and the
   next start begins there without measuring. A setting your game changes by
   hand (`ctx.scene3d.lighting.shadow_distance = 100.0`) is kept too.

Pictures drawn without a window, tests and benchmarks don't guess or
measure: they are always at high, which is what `SceneSettings::default()`
is, so they look the same on every machine.

Choose yourself instead with
`Game::new(..).graphics_quality(GraphicsQuality::Medium)`, with `"quality"`
in the [project file](project.md), or from an options menu with
`ctx.scene3d.set_quality(preset)`: the engine then leaves the player's choice
alone. `ctx.scene3d.set_auto_quality()` is the menu's "Auto": it guesses and
measures again. The presets are `GraphicsQuality::Minimal`, `Low`, `Medium`,
`High` and `Ultra`; switching needs no restart.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:quality}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:quality}}
```

</div>
</div>

| | minimal | low | medium | high | ultra |
|---|---|---|---|---|---|
| `render_scale` | 0.5 | 0.67 | 1 | 1 | 1 |
| `upscaler` (below a scale of 1) | stretch | stretch | temporal | temporal | temporal |
| `sharpen` (of the stretch) | 0.5 | 0.5 | 0 | 0 | 0 |
| `msaa` (samples per pixel) | 1 | 1 | 1 | 4 | 4 |
| `anti_aliasing` | FXAA | FXAA | FXAA | none | SMAA |
| `anisotropic_filtering` | 2 | 4 | 8 | 8 | 16 |
| `shadow_distance` | 20 | 30 | 50 | 60 | 120 |
| `shadow_cascades` | 1 | 2 | 3 | 4 | 4 |
| `shadow_resolution` | 1024 | 1024 | 2048 | 2048 | 4096 |
| `shadow_refresh` | 4 | 4 | 2 | 2 | 1 |
| `shadow_filter` | `Sharp` | `Sharp` | `Soft` | `Softest` | `ContactHardening` |
| `light_shadow_views` | 0 | 0 | 4 | 12 | 24 |
| `light_shadow_resolution` | 512 | 512 | 512 | 1024 | 2048 |
| `light_shadow_atlas` | 1024 | 1024 | 2048 | 4096 | 8192 |
| ambient occlusion (slices, steps) | off | off | off | 2, 4 | 4, 8 |
| AO half resolution / temporal | off / off | off / off | off / off | on / off | on / on |
| `ssr` (screen-space reflections) | 0 | 0 | 0 | 1 | 1 |
| `ssr_thin_objects` | off | off | off | off | on |
| `cloud_quality` (the sky kit's) | `Flat` | `Low` | `Medium` | `Medium` | `High` |
| `gi` (global illumination) | off | off | off | off | on |

A preset holds nothing of its own. Applying it writes the matching fields
of `ctx.scene3d.post` and `ctx.scene3d.lighting` (so everything else there,
such as the AO radius, the tone map or the sun, stays as the game set it),
and `ctx.scene3d.quality()` says which preset those fields match, or `None`
for custom. A new game that changed nothing is at high. Rust clamps values to their ranges as it draws
(`ctx.scene3d.clamp_quality()` does the same to the fields, for an options
menu or a save); the C API refuses them, and reads them back clamped. In C and C++ a `graphics_quality` struct carries the table's
fields, and `graphics_quality_level` names its preset (`custom` for none).
`ctx.set_auto_graphics_quality()` is `set_auto_quality`.

### Video memory on small GPUs

A world that doesn't fit in the GPU's own memory (VRAM) doesn't fail: the
system moves some of its textures and buffers to system memory, and every
frame that reads them waits on the bus. A game that ran at 60 fps can drop
to a few frames a second. The presets above change the cost of the frame
(shadow maps, render targets), not of the world. Three Rust methods on
`ctx.gfx` let a settings screen deal with it:

- **`video_memory()`** asks the system what the card has:
  `perf::VideoMemory` with the memory the GPU draws on (`total`), the
  `budget` the system lets this game use before it starts moving resources
  away (less than the total: the desktop and other programs hold some), and
  what the game `used` now. `shared` says whether the GPU has memory of its
  own or shares the computer's (Apple silicon, integrated GPUs): then
  `total` is the computer's memory and the budget is what the system lets
  the GPU have of it, so a screen words it "of 24 GB shared", not "24 GB
  card". It comes from DXGI on Windows (whichever backend draws), from
  Metal on macOS and iOS (the device's recommended working set is the
  budget; Metal doesn't report a discrete card's size, so there `total` is
  the working set), and from `VK_EXT_memory_budget` on Vulkan. It is `None`
  on a Vulkan driver without that extension, or where wgpu keeps it off
  (Mesa's RADV for now), on OpenGL, in a browser, and when headless. It
  asks the system on every call: a few times a second at most, not every
  frame. The Vulkan path is not yet verified on a real GPU (the Metal one
  is tested on a Mac): treat what it reports with care until the follow-up
  check is done.
- **`gpu_memory()`** is the engine's own count of what it holds, by class
  (`textures`, `meshes`, `frame_targets`, ...), the one the
  [performance report](profiling.md#gpu-memory) carries. It walks every
  texture and buffer, so ask when the player changes a setting, not every
  frame. `None` when headless. Meshes share a few large buffers sized to
  about 1.25 times what they hold; they shrink when most of a buffer
  is freed, so `meshes` follows the world as it streams.
- **`set_texture_mip_limit(levels)`** makes 3D textures loaded **from now
  on** drop their `levels` largest mip levels before they reach the GPU,
  like the texture quality setting of other engines. Each level halves a
  texture's width and height and quarters its memory. It applies to the
  images of model files and to texture arrays from `load_texture_array`
  (RGBA and block-compressed alike). A texture keeps at least 32 pixels on
  each side, and at most 4 levels are dropped (`texture_mip_limit()` reads
  the value back). Sprites, UI textures (`load_texture`), render targets
  and textures made from pixels in code (`create_texture`,
  `create_texture_array`) are never changed: a shader often reads those
  texel by texel at the size they were made. Textures that are already
  loaded keep their size, so set the limit **before** loading the world,
  and reload what should change.

A settings screen for small GPUs compares an estimate with the budget and
picks the limit before anything loads. With `shared` memory the budget is a
share of the computer's own memory: the same estimate applies, and the
screen can say so ("of 24 GB shared"). The estimate is the game's own: how
much its textures and everything else took on a machine you measured (the
report's `gpu_memory` tells you), since the engine can't know what a world
will cost before it loads.

```rust
# use ponko::prelude::*;
/// The smallest mip limit that makes the world fit the card's budget.
/// `textures` and `rest` are the game's own estimate in bytes: only the
/// textures shrink with the limit (a quarter per level).
fn mip_limit_for(textures: u64, rest: u64, budget: u64) -> u32 {
    (0..=4).find(|&levels| (textures >> (2 * levels)) + rest <= budget).unwrap_or(4)
}

fn before_loading(ctx: &mut Ctx, textures: u64, rest: u64) {
    // `None` where the system says nothing: keep full resolution unless
    // the player chose less.
    if let Some(vram) = ctx.gfx.video_memory() {
        ctx.gfx.set_texture_mip_limit(mip_limit_for(textures, rest, vram.budget));
    }
    // ... load the world's models and texture arrays here ...
}

fn warn_when_over(ctx: &Ctx) -> bool {
    // After loading: is what the engine holds past what the system allows?
    match (ctx.gfx.video_memory(), ctx.gfx.gpu_memory()) {
        (Some(vram), Some(held)) => held.total > vram.budget,
        _ => false,
    }
}
# Game::new("t", 1, 1).run_headless_with(0, |ctx| {
#     before_loading(ctx, 2_000_000_000, 500_000_000); // no GPU here: nothing changes
#     assert_eq!(ctx.gfx.texture_mip_limit(), 0);
#     assert!(!warn_when_over(ctx));
#     assert_eq!(mip_limit_for(2_000_000_000, 500_000_000, 900_000_000), 2);
# });
```

How much it buys, as one measurement and not a promise: on a streamed open
world on a 4 GB GTX 1650 SUPER (Windows 11, Vulkan), the world used 2577 MB,
about 820 MB of it spilled into system memory, and the frame took about
130 ms on the GPU. At a mip limit of 1 it used 1882 MB, nothing spilled, and
the GPU took about 17 ms. A different world, card or driver gives different
numbers: measure yours with the report.

**C and C++.** These four methods are Rust-only for now: C and C++ games
have no call to ask the system for the card's memory or to limit mip
levels. A C or C++ game can read the engine's count (not the system's
budget) in the performance report's JSON (`"gpu_memory"`, see
[GPU memory](profiling.md#gpu-memory)), and can lower texture memory by
shipping smaller textures for small GPUs.

### Optional scene quality autotuning

A game can opt into `ctx.scene3d.set_quality_autotune(Some(policy))` (C++
`ctx.set_quality_autotune(policy)`) for the current scene. Default behavior is unchanged: the policy is absent. The
controller adjusts only render scale and the sun's shadow-map resolution;
it never selects effects, capability tiers, local-light settings or MSAA.
It keeps on adjusting while the game runs, unlike the engine's own choice
above, which measures once; while it is on, that choice doesn't step down.
The policy, its freeze and the pins are scene settings (copied and replaced
with `ctx.scene3d`); the running controller is the context's, and
`ctx.quality_autotune_status()` reports it.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:quality-autotune}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:quality_autotune}}
```

</div>
</div>

**Precedence.** Calling `set_quality` pins both controlled settings, even
before enabling autotune and even if a value equals the default. Existing
non-default settings, explicit pins and settings outside policy bounds are
also protected. Enabling the policy delegates only the remaining defaults
to it. A direct field write differing from the last automatic value pins
that field for the policy's lifetime. Plain public fields cannot report
same-value assignments: use `ctx.scene3d.pin_render_scale` and `ctx.scene3d.pin_shadow_resolution`
for options-menu choices, including selecting an unchanged/default value.
Every other quality field remains entirely game-owned. Disabling keeps the
last choices; scene replacement disables autotune and the new scene must
opt in again. Use a fresh context to discard explicit user pins.

**GPU evidence and stability.** Only unsmoothed timestamp-query frame durations
count. Unsupported/disabled queries, zero/invalid samples, repeated samples,
and samples more than eight rendered frames or 250 ms old make no decisions.
CPU frame time, display wait and FPS are never substitutes. Capture frames,
headless runs, paused execution and active input scenarios freeze the policy;
freeze explicitly before a whole deterministic screenshot sequence, including
warm-up, so earlier live frames cannot influence it.

A reduction requires 30 consecutive fresh samples above 110% of the GPU
budget; restoration requires 180 below 75%. The dead band and missing data
clear the evidence run. Every decision waits another 120 fresh samples before
collecting evidence again. Reductions step scale down by at most 0.05 to its
floor, then halve sun-map resolution to its floor. Restoration doubles sun
maps first, then increases scale by at most 0.05. One setting changes per
decision. Before an upgrade, the measured GPU time multiplied by the squared
size ratio must also fit within 90% of budget. This conservative estimate
avoids repeatedly doubling a shadow map that would immediately exceed budget;
insufficient headroom is exposed as a waiting reason. Policy bounds are
sanitized to engine limits (scale 0.25–2,
sun maps 256–4096); reversed ceilings become the floor. Target GPU time is
clamped to 1–1000 ms. Untunable starting values stay pinned. These are gradual
quality controls, not a guarantee of frame rate for every scene.

Scale changes request the central temporal-history reset before scene
preparation; resized targets also invalidate history through the normal
prepare path. `ctx.quality_autotune_status()` and the additive
`perf.get.render_inspector.quality_autotune` object expose the sanitized policy,
active choices, pins, explicit freeze flag, current reason, decision count and
last 16 decisions (oldest first, with sample sequence, GPU milliseconds,
reason and old/new values). The inspector field is `null` when disabled or
without `3d`; schema remains 1. State updates allocate nothing in steady state;
requesting a status/history snapshot allocates on demand.

**Render scale.** `ctx.scene3d.post.render_scale` (0.25 to 2) draws the 3D scene
at that fraction of the window's size in each direction, then scales it to
the window, under the sprites, text and UI, which stay at the window's own
resolution. Below 1 the picture is rebuilt over frames ([Temporal
upscaling](3d-picture.md#temporal-upscaling)); the rest of this paragraph is about the
plain stretch (`Upscaler::Bilinear`) and scales above 1. Everything in the 3D frame follows the scaled size: the
multisampled color and depth, bloom, ambient occlusion, antialiasing and
screen effects, so the cost of a pixel-bound scene drops about with the
square of the scale. The scaling pass is bilinear when the scene is
smaller than the window; above 1 (supersampling) it averages four taps.
`sharpen` (0 to 1) adds an adaptive contrast filter after the scaling,
which brings back some of the edge contrast a low scale loses (the idea of
AMD's CAS, in the same pass). At a scale of exactly 1 there is no extra
target and no extra pass.

**What switching costs.** Nothing is drawn from stale targets: the next
frame makes what it needs first.

- A new `render_scale`, or turning AO or FXAA on or off, makes the
  frame's targets again (one frame of allocation, no more).
- A new `shadow_resolution` or `shadow_cascades` makes the sun's shadow
  map again; `light_shadow_atlas` the lights' atlas.
  Turning every shadow off frees both.
- Turning SMAA off frees its targets.
- Turning global illumination on makes its probes (they start dark and
  fill in over the next frames); turning it off frees them.
- Changing the AO's `radius`, `intensity`, `slices` or `steps`, the
  `sharpen` amount or the shadow distance allocates nothing.

The old GPU memory is freed once the commands that used it have run.

**Multisampling** (`ctx.scene3d.post.msaa`: 1 for off, 2, 4 or 8 samples)
switches between 2, 4 and 8 while the game runs: the 3D targets and
pipelines are made again at the next frame, keeping meshes, materials and
shaders, and temporal history restarts. Off or on again is only possible
until something in 3D is made, because every pass reads the scene's depth as
another kind of texture without it. After that a preset without
multisampling draws with 2 samples (where the GPU has that) and one with it
smooths its edges with FXAA, until the game starts with it:
`Game::graphics_quality` and the project file set it early enough, and in a
setup it has to come before anything 3D is loaded, in a setup of its own. A
count the GPU can't take falls back to the most below it that it can (8 to 4
on most GPUs without 8; 4 always works, but not in a browser's WebGL2, which
has none and draws with FXAA). That is said once on stderr and shows as the
`multisampling` fallback below.

The other settings a graphics menu offers apply while the game runs:

- `ctx.scene3d.post.anisotropic_filtering`: how sharp 3D textures stay at
  a slant (a road toward the horizon), 1 (off), 2, 4, 8 (the default) or
  16. Every material is bound to a new sampler; nothing is loaded again.
- `ctx.gfx.set_vsync(on)`: presents with vsync or without it, from the next
  frame (`Game::vsync` chooses how the window opens). The window's surface
  is configured again; nothing else is made again.
- `ctx.gfx.set_adaptive_vsync(on)`: with vsync on, a frame that misses a
  refresh is shown at once (it may tear) instead of waiting for the next
  one, so a frame rate a little under the refresh rate doesn't drop to half
  of it. It is the swap chain's relaxed FIFO mode, where the surface offers
  it (`ctx.gfx.present_support().adaptive`: Vulkan on most desktop drivers;
  not Metal or DirectX 12, which present with plain vsync).
- Variable refresh displays (G-Sync Compatible, FreeSync, Adaptive-Sync,
  ProMotion): `Monitor::variable_refresh` gives the range a display reports
  (its EDID on Windows, the screen's refresh intervals on macOS). With vsync
  on in a fullscreen or borderless window, the display then refreshes when
  each frame is ready; hold the frame rate a little under the top of the
  range (`RefreshRange::frame_cap_hz`, 138 at 144 Hz) so frames never wait
  for a refresh. Whether the driver has variable refresh switched on is not
  visible to the game.
- macOS, fullscreen, adaptive vsync on a variable refresh display (3D
  builds): frames are presented paced (`presentDrawable:afterMinimumDuration:`)
  at `ctx.gfx.set_frame_limit(Some(hz))`, each kept on screen at least
  `1 / hz`. Measured on a 120 Hz ProMotion panel, frames shown as they come
  land 12.5 to 29.2 ms apart in no order (or alternate 16.7 and 25 ms) while
  the panel's steps are 4.17 ms; held to 48 Hz, every frame is shown 20.83
  ms after the last. A rate the panel can't step to rounds down to the next
  it can (240 divided by a whole number: 60, 48, 40). A rate higher than
  the frames can make changes nothing. `ctx.gfx.presented_intervals_ms()`
  reads back what the display did.
- A borderless window at a chosen resolution:
  `WindowSettings::borderless_window(monitor, size)` (see
  [Window](window.md)).
- `ctx.gfx.set_frame_generation(on)`: shows a generated frame between
  each two drawn ones (see [Frame generation](#frame-generation) below).

### Frame generation

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

> **Experimental.** It has run on two GPUs, softens foliage and adds delay.
> Try a lower `render_scale` first.

`ctx.gfx.set_frame_generation(true)` shows one generated frame between
each two frames the game draws, so the window gets about twice as many.
Each generated frame is made from the two drawn frames around it, their
depth and motion (the 3D renderer turns its motion vectors on for it, as
TAA does) and the camera, and this frame's UI is laid over it unchanged,
so text and the HUD don't smear:

```rust
# use ponko::prelude::*;
# use ponko::render::GpuFeature;
# fn settings(ctx: &mut Ctx) {
let can = ctx.gfx.gpu_capabilities().is_some_and(|c| c.available(GpuFeature::FrameGeneration));
ctx.gfx.set_frame_generation(can);
let stats = ctx.gfx.frame_generation_stats();
let shown_per_drawn = stats.shown as f32 / stats.drawn.max(1) as f32;
# let _ = shown_per_drawn;
# }
```

How a frame is shown with it on:

1. The 3D picture and the UI are drawn into images of their own instead of
   the window's.
2. The generator makes the picture halfway between the last frame's 3D
   picture and this one's and lays the UI over it; it is presented.
3. This frame's picture and UI are composed into the window's next image,
   which is presented after it.

Both are presented with vsync (frame generation turns it on while it
runs). On macOS the engine takes both images from the window's
`CAMetalLayer` itself and presents them with Metal's
`presentDrawable:afterMinimumDuration:`: the generated one as soon as it is
drawn, the drawn one at the start of the next frame (so the game's own work
overlaps the wait for a free image) and at least half a drawn frame less
half a refresh after the generated one, so below half the display's rate
the two are spread over the frame instead of landing on consecutive
refreshes. Each image's real presentation time is read back
(`FrameGenerationStats::shown_intervals_ms`). What it costs and gives:

- **GPU time**: the generator runs at the window's resolution
  (`FrameGenerationStats::generation_gpu_ms`). Measured with MetalFX's
  interpolator on an Apple M4 Pro at 3024x1964: 7.5 to 9 ms per generated
  frame. That is about as much as the 3D frame itself costs at that size
  with a render scale of 0.59, so there it roughly halves the drawn rate:
  in a heavy 3D scene, 70 to 88 drawn frames a second without it became
  about 36 to 40 drawn and 73 to 80 shown with it. It pays off where the
  generator is cheap next to the frame (smaller windows, heavier frames).
- **Latency**: each drawn frame reaches the screen about half a drawn
  frame plus one refresh later than without frame generation, plus the
  generator's GPU time. Input is still read once per drawn frame.
- **Artifacts**: where things move far between two drawn frames (fast
  turns, things crossing close to the camera), the generated frame can show
  smearing or doubled edges. The lower the drawn rate, the farther things
  move between frames: it suits games drawing 50 to 60 frames a second or
  more.
- **Resets**: the first frame, a camera cut (`Graphics::reset_temporal_history`)
  and a resize have nothing to generate from: that frame is shown alone.

`ctx.gfx.frame_generation_stats()` counts frames drawn and shown since it
was turned on, and `ctx.gfx.save_generated_frame(path)` saves the next
generated frame as a PNG, to look at what generation makes.

There are two back ends (`GpuFeature::FrameGeneration` in
`ctx.gfx.gpu_capabilities()` says whether either runs):

- **MetalFX's frame interpolator**, on macOS 26 or later on GPUs it
  supports.
- **AMD's FSR frame generation** everywhere else with compute shaders
  (Vulkan, Direct3D 12, and Metal where MetalFX's doesn't run;
  `PONKO_FRAME_GENERATION=fsr` picks it on macOS too; not in a browser,
  which shows one image per animation frame): the optical flow and
  frame interpolation of AMD's FSR SDK 2.4.0 (FSR 3.1.6), their shaders
  ported to WGSL (MIT; the notice is in the engine's `NOTICE`). It
  estimates the motion of each 8x8 block of the picture from the two drawn
  frames (block matching over a luma pyramid, with scene change detection),
  scatters both that and the game's own motion to where each pixel is half
  way, works out what each frame hid (from the depths), blends the two
  frames along both motions by how well they match, and fills what neither
  frame shows from a pyramid of the result. The UI is laid over it at the
  end. The SDK's own swap chain, which paces the two images from a thread
  of its own, is not used: wgpu owns the swap chain, and the engine
  presents both images through it.

On an NVIDIA GTX 1650 SUPER a heavy scene went from 58 drawn frames a second to
42 drawn and 85 shown, and each drawn frame reached the screen about 18 ms
later ([measured](#frame-generation-pacing-and-cost)). The images and buffers
take about 160 MB of video memory at 1920x1080. On Direct3D 12 the first use
waits about a minute while its shaders are compiled.

Generated frames are softer than drawn ones (each is resampled from the
two drawn frames along the motion), most visibly in fine foliage; text and
the HUD stay sharp, since the UI is laid over the generated picture.
While a screenshot is taken, with HDR output or with 3D window views, every
frame shown is a drawn one. It works at every `render_scale`.

### What this GPU can do

Some effects need more than every GPU has: compute shaders (missing on
WebGL2), storage buffers, extra texture slots or timestamp queries. Where
the device lacks one, the renderer uses a fallback instead of failing, and
`ctx.gfx.gpu_capabilities()` says which: the adapter, the device limits these
choices depend on, and for each `GpuFeature` whether it is `available`, the
`fallback` used and the `reason`. It is decided once, when the window
opens, and is `None` in headless runs. The report serializes to JSON for
tools.

```rust
use ponko::prelude::*;

fn startup(ctx: &mut Ctx) {
    if let Some(caps) = ctx.gfx.gpu_capabilities() {
        if !caps.available(ponko::render::GpuFeature::TemporalAntialiasing) {
            // FXAA will be drawn instead; maybe pick SMAA yourself.
        }
    }
}
```

From C, `ponko_ctx_gpu_capabilities` writes the same report as JSON
(`PONKO_NOT_FOUND` before a GPU opens), and `ponko_ctx_gpu_tier` and
`ponko_ctx_gpu_feature` answer for the tier and one feature; in C++,
`ctx.gpu_capabilities()`, `ctx.gpu_tier()` and `ctx.gpu_has(feature)`.

The native feature enum (`PonkoGpuFeature` in C, `ponko::gpu_feature` in C++)
names the same features. Use the names, not the numbers: the JSON report
identifies features by name too.

| feature | needs | without it |
|---|---|---|
| `timestamps` | `TIMESTAMP_QUERY` | no GPU pass times; `RenderStats::gpu_ms` is `None` |
| `compute` | compute shaders and storage textures | the effects below that need them are skipped |
| `storage_buffers` | storage buffers in shaders | `GpuBuffer`s do nothing; `items` shaders use the built-in one |
| `compute_culling` | compute, 4 storage buffers | instance batches are culled on the CPU, cell by cell, and drawn with direct draws (the same picture); crowds take their CPU path ([Crowds](crowds.md)) |
| `gpu_skinning` | compute, 6 storage buffers | skinned and morphed meshes are posed on the CPU |
| `occlusion_culling` | compute | off |
| `temporal_antialiasing` (and the temporal upscaler) | compute | FXAA; a `render_scale` below 1 is stretched |
| `ambient_occlusion`, `contact_shadows`, `screen_space_reflections` | compute | off |
| `global_illumination` | compute, 18 sampled textures | off |
| `decals` | 17 sampled textures | projected decals are not drawn |
| `multisampling` | the `post.msaa` count for the 3D targets; in a browser's WebGL2 none (wgpu can't make multisampled textures there) | 4x, or none in a browser's WebGL2 (turn on FXAA or SMAA) |

### GPU tiers

`GpuTier` sorts GPUs into three classes by what every device of the class
draws, from the weakest the engine runs on. `caps.tier` is the tier a
device's limits reach. A tier is a floor: a device may have more than its
tier's minimum, and the per-feature entries above stay the exact answer.

| | `webgl2` | `baseline` | `desktop` |
|---|---|---|---|
| typical devices | WebGL2 in a browser, GLES 3.0 | WebGPU in a browser, GLES 3.1, D3D11-class, mobile | Vulkan, Metal and D3D12 desktop and laptop GPUs |
| floor (`GpuTier::minimum_limits`) | wgpu's `downlevel_webgl2_defaults`: no compute | wgpu's `downlevel_defaults`: compute, 4 storage buffers, 2048² textures | WebGPU's defaults with 18 sampled textures and 8 storage buffers |
| compute, storage buffers, GPU and occlusion culling | no | yes | yes |
| TAA, temporal upscaling, ambient occlusion, contact shadows, screen-space reflections | no | yes | yes |
| GPU skinning | no | if the device has 6 storage buffers | yes |
| decals, global illumination | no | if the device has 17 / 18 sampled textures | yes |
| GPU timestamps | depends on the device | depends on the device | depends on the device |
| frame generation (AMD's back end) | no | if the device has 5 storage buffers | yes |
| `set_recommended_quality` | low | low | high (medium on an integrated GPU) |

Unavailable at each tier's floor, with what is drawn instead (the same
words the report's `fallback` uses):

- **`webgl2`**: every feature but multisampling. TAA draws FXAA; ambient
  occlusion, contact shadows, screen-space reflections, occlusion
  culling and global illumination are off; static instance batches are
  culled on the CPU, cell by cell (the same picture); skinned and morphed meshes are posed on the CPU;
  `GpuBuffer`s and compute passes do nothing; material shaders that
  read `items` and GPU-buffer instance setup report a storage-capability
  error with a fix to use batches or entities; decals are not drawn; there are
  no GPU pass times. Shadow maps and the light shadow atlas are at most
  2048² (the renderer caps them at the device's texture size).
- **`baseline`**: GPU skinning (posed on the CPU), decals (not drawn),
  global illumination (sky and ambient light only), frame generation
  (every frame shown is a drawn one) and timestamps.
- **`desktop`**: timestamps, which no tier guarantees.

Nothing in the table is a GPU error on a weaker device: every preset,
Ultra included, draws on every tier, with the fallbacks above. To make the
settings say what is drawn (for an options menu),
`ctx.scene3d.set_recommended_quality(caps)` applies the [first
guess](#graphics-quality) for the GPU in `caps` (the open one, `ctx.gfx.gpu_capabilities()`, or a tier's
floor, `GpuTier::report()`), and `ctx.scene3d.fit_quality_to(caps)` takes
out of the current settings what that GPU lacks (TAA becomes FXAA; AO,
reflections and GI go off; shadow maps shrink to the largest texture).
Ultra is never picked for you: its 512 MB of shadow maps is the player's
choice.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:gpu_tiers}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:gpu_tiers}}
```

</div>
</div>

`GpuTier::report()` (C: `ponko_gpu_tier_report`, as JSON) builds the
report of a tier's floor without a GPU, so tools can list what a tier
lacks. `GpuTier::unavailable_features()` gives the list, and
`ponko_gpu_tier_feature` (C) and `ponko::gpu_tier_has` (C++) query individual
features against that floor.

**Trying a weaker tier.** Set `PONKO_GPU_TIER=webgl2` or
`PONKO_GPU_TIER=baseline` before starting a game, and it opens the GPU
with that tier's limits and without timestamp queries: the game draws with
that tier's fallbacks on a desktop GPU, and the report's `forced_tier`
says so. One limit stays as the engine asks: the largest 2D texture, so
the window's surface fits (a 1280x720 window on a 2x display is drawn at
2560x1440, past the 2048 floor of both tiers). So on a forced tier, shadow
maps are not capped at 2048² as on a real device at the floor; the
offscreen tests check that cap. It forces the limits, not the backend: a forced `webgl2` still
runs on Vulkan, Metal or D3D12, so it catches missing features, not WebGL2
driver quirks (the web smoke test covers those, and the renderer's tests
translate its shaders to WebGL2's GLSL, as the browser does). The offscreen render
tests take the same variable (see `crates/ponko_render/src/render/render_test_support.rs`),
and the list of checks (`scripts/checks.yml`) runs them once per forced tier; a test that needs a feature the
tier lacks is skipped with a logged reason.

## Cost

Models with the same mesh are drawn together in one instanced draw call.
A depth prepass finds the nearest surface of every pixel first, so each
pixel is lit only once, however many models overlap it.
Models outside the camera's view are skipped, except when they cast a
shadow into it. Edges are smoothed with 4x multisampling;
`ctx.scene3d.post.msaa = 2` takes 2 samples instead, about a third less GPU time
for the 3D passes on a large screen. (In a browser that has only WebGL2,
the 3D frame has no multisampling: set `ctx.scene3d.post.anti_aliasing` to FXAA or
SMAA.)

On GPUs that draw in tiles (Apple's), solid surfaces skip the prepass: those
GPUs already drop hidden solid fragments before lighting them, and only
cut-out ones (leaves, grass) gain from being laid down first.

On an M4 Max MacBook Pro, 100,000 spinning cubes with shadows run at
402 FPS, fullscreen with vsync off: 2.5 ms of CPU a frame, in 28 draw
calls. The same scene in Unity 6, made of GameObjects, runs at 54 FPS
([the comparison](performance.md#3d-ponko-vs-unity)). `ctx.gfx.models_drawn()` counts the
models drawn last frame, and `ctx.perf.render_stats()` gives the frame's draw
calls and CPU time.

## Levels of detail

A `LodGroup` draws cheaper meshes as an object shrinks on screen, and none
once it's small enough not to matter. It goes on an entity with a
`d3::Transform` in place of a `Model`. Its levels go from the most detailed
down, each with the fraction of the screen's height the object must cover
for it to show (as in Unity, so the choice doesn't change with the window
size), and the object's `size`, the height that counts. `LodLevel::at_distance`
and `LodGroup::distance_at` convert between distances and those fractions
for games that think in metres.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:lod}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:lod}}
```

</div>
</div>

- **Crossfades.** A level with a `fade_width` hands over to the next one
  across the top of its range instead of all at once. For that stretch both
  levels draw through matching dither patterns, so every pixel shows one
  or the other and no hole opens between them. `ctx.scene3d.lod.crossfade = false`
  turns every fade into a plain switch, which costs less. The dithering
  pipelines are built in the background once a group is in the world
  ([Building pipelines before play](3d-shaders.md#building-pipelines-before-play)).
- **Quality.** `ctx.scene3d.lod.bias` scales every group's screen height: 2 keeps
  detail twice as far away, 0.5 drops it at half the distance. It is the
  setting a graphics quality menu changes.
- **Shadows.** The shadow maps use the level the main camera picked, crossfade
  included. `with_shadow(LodShadow::Casters(...))` gives a level other meshes
  to cast with (a simple stand-in, or the detailed meshes while a billboard
  shows); an empty list casts no shadow.
- **Holding a level.** A `LodHysteresis(0.1)` on the group's entity keeps
  the level shown until the group is 10% past that level's range, so a
  camera resting at a threshold doesn't flip between two levels every
  frame. It matters most for levels that switch at once; crossfades pass
  through. Each camera keeps its own choice. In scene files it's
  `"LodHysteresis": 0.1`.
- **Fading over time.** A `LodFadeTime(0.5)` on the group's entity fades
  every change of level over half a second instead of over a band of
  screen heights: the levels switch at their thresholds (their
  `fade_width`s aren't used) and the switch is what fades, wherever the
  camera then stops. A camera that turns back halfway runs the fade back
  from where it is. Each camera fades on its own frame clock; with
  `crossfade` off or a time of 0, levels switch at once, and a
  `LodHysteresis` still holds them near their thresholds. In scene files
  it's `"LodFadeTime": 0.5` (what the [Unity importer](unity.md) writes for
  an animated cross-fade).
- **Animated models.** A `Skeleton` on the group's entity poses its skinned
  renderers, at every level and through crossfades, so a character can have
  cheaper meshes bound to the same skeleton. Every level's joint matrices
  are worked out each frame (a few per mesh), but only the levels a view
  draws are skinned on the GPU. The group must hold the skeleton itself:
  `SkinOf` doesn't reach a group's renderers.
- **Occlusion culling.** Each renderer of the level shown is culled like a
  model. With the camera moving, the test allows for how far it moved since
  the depth it tests against, so what comes into view is drawn the same
  frame.
- **Other cameras.** Cameras drawing into render targets pick their own
  levels.
- **Decals.** A `ReceivesDecals` on the group's entity applies to every
  level, as it does to a `Model`.
- **Scene files.** A group is saved as `"LodGroup": { "size": 8, "levels":
  [{ "screen_height": 0.3, "renderers": [{ "mesh": "tree.glb" }] }] }`. Its
  meshes are loaded with the scene, and a group with a mesh made in code
  isn't saved.

Picking runs in parallel across all groups each frame, and the meshes it
picks are drawn instanced with everything else, so thousands of groups
cost about what their visible meshes do. Past that, the picking itself
shows: on the machine measured, 0.5 to 2 ms of CPU a frame for 10,000 to
100,000 groups, 17 ms or more for a million.

### Many copies that never move

A forest of the same tree doesn't need an entity per tree.
`LodGroup::instance_levels` turns the group into the distance levels of a
static instance batch (see [Distance levels and
colours](3d-crowds.md#distance-levels-and-colours)), and the batch
picks each copy's level where it is culled, so the CPU picks nothing per
copy:

<div class="lang-pair">
<div>

```rust,no_run
# use ponko::prelude::*;
# fn forest(ctx: &mut Ctx, tree: &ponko::render::LodGroup, transforms: &[Mat4]) {
// The copies' largest scale (1 here), the camera's field of view and
// `ctx.scene3d.lod`'s bias fix the switch distances.
let levels = tree
    .instance_levels(1.0, ctx.scene3d.camera.fov_y, &ctx.scene3d.lod)
    .expect("no center offset, renderer offsets or tints");
let forest = ctx.gfx.create_instance_batch_levels(&levels, transforms, &[], Default::default());
# let _ = forest;
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:lod_forest}}
```

</div>
</div>

The levels switch at the same distances as the group's do, and cast
shadows as each level's `shadow` says. What a batch doesn't do, so such
groups stay entities: crossfades (levels switch at once), `LodHysteresis`,
`LodFadeTime`, skinned levels, a level per render-target camera, copies
that move, and following a later change of field of view or bias (make
the batch again).
Copies of other scales go in batches of their own. `instance_levels` gives
`None` for a group a batch can't draw: a `center` away from the origin, or
renderers with an offset or a color.

The batch can pick levels in the GPU's culling pass
(`BatchCulling::PreferGpu`) or cell by cell on the CPU. Measured on one
machine (`crates/ponko_bench/LOD_SPLIT.md`), the CPU's cells were the
cheaper of the two for level batches of 10,000 to a million copies: the
GPU pass saved at most 0.3 ms of CPU and cost 0.15 to 3.9 ms more GPU time
(0.15 to 0.47 ms at 10,000 to 100,000 copies, 3.9 ms at a million).
So `BatchCulling::Auto` keeps a batch of several levels on the CPU at any
size; `PreferGpu` still sends it to the GPU. Other GPUs, or much heavier
meshes, may make the GPU pass worth it: measure before choosing it. A
device without compute culling always picks on the CPU, with the same
bands.

From C, `ponko_lod_instance_levels` takes the group's size, center and
levels (as for `ponko_ctx_set_lod_group`), the scale, the field of view and
the `PonkoLodSettings`, and returns `PONKO_NOT_FOUND` for a group a batch
can't draw; C++ `ponko::lod_instance_levels` returns `std::nullopt` then.
`ponko_ctx_set_lod_hysteresis` and `ponko_ctx_lod_hysteresis` (C++
`set_lod_hysteresis`, `lod_hysteresis`) set and read a group's
`LodHysteresis`; 0 is none. `ponko_ctx_set_lod_fade_time` and
`ponko_ctx_lod_fade_time` (C++ `set_lod_fade_time`, `lod_fade_time`) do
the same for its `LodFadeTime`, in seconds.

### Levels made from the mesh

A model doesn't need levels drawn by hand. With `"lods": 3` in its
[`cook.json`](packaging.md#cooking-assets-ponko-cook) settings, `ponko cook` writes three
simplified copies of each primitive's triangles into the model, each with
roughly half the triangles of the one before and its error, how far its
surface may stray from the full mesh. `ctx.gfx.load_mesh_levels` loads them
as `MeshLevels`, and `lod_group` picks the switch heights from those errors
and the mesh's size: a level takes over once the error of the one after it
would cover less than one line of a 1080-line screen. A 10 m house whose
next level strays 5 cm switches when the house fills about a fifth of
the screen, 47 m away with a 60° lens. An uncooked file loads as a
single level.

```rust,no_run
# use ponko::prelude::*;
# fn town(ctx: &mut Ctx, houses: &[Mat4]) {
let house = ctx.gfx.load_mesh_levels("models/house.glb");
// One house on an entity: switches as any LodGroup does.
ctx.world.spawn((ponko::d3::Transform::default(), house.lod_group()));
// Or a thousand that never move, in one batch.
let levels = house
    .lod_group()
    .instance_levels(1.0, ctx.scene3d.camera.fov_y, &ctx.scene3d.lod)
    .expect("a group of plain levels");
let street = ctx.gfx.create_instance_batch_levels(&levels, houses, &[], Default::default());
# let _ = street;
# }
```

With the `mesh-simplify` feature (native builds, not the web),
`MeshData::simplified` does the same at run time, for meshes made in code:

```rust,no_run
# use ponko::prelude::*;
# use ponko::render::{LodGroup, Material, MeshData, MeshLevel, MeshLevels, SimplifyOptions};
# fn rock(ctx: &mut Ctx, full: &MeshData, stone: Material) -> Result<LodGroup, Error> {
let mut levels = vec![MeshLevel::new(ctx.gfx.create_mesh(full, stone), 0.0)];
for ratio in [0.25, 0.06] {
    // Keep that share of the triangles, moving the surface at most 10%
    // of the mesh's size to get there.
    let cheaper = full.simplified(&SimplifyOptions::default().with_ratio(ratio).with_max_error(0.1))?;
    levels.push(MeshLevel::new(ctx.gfx.create_mesh(&cheaper.data, stone), cheaper.error));
}
Ok(MeshLevels::new(full.extent(), levels).lod_group())
# }
```

Both keep the corners' normals, texture coordinates, colors and skin
weights, and keep texture seams and the edges between materials closed
(`simplified_parts` takes the materials' ranges of a mesh made in code).
`SimplifyOptions::with_lock_border(true)` also keeps open borders where they
are, for tiles that must meet their neighbours. The error is meshoptimizer's
estimate and counts the normals' and texture coordinates' change too; on
a test ball the farthest corner strayed up to 1.6 times it, which the
1080-line rule leaves room for. Simplifying 100,000 triangles took 15 ms
to keep half and 40 to 70 ms to keep a tenth or less (release build, one
fast laptop core), so do it while loading. In `examples/mesh_levels.rs`
(4,900 rocks of 19,320 triangles in one batch, 2560×1440 on an Apple M4
Max) a frame took 1.55 ms with levels and 14.8 ms without.

#### Models of several parts

`load_mesh_levels` reads a whole file as one model, however many meshes,
nodes and materials it has, and its levels are levels of the whole model:

- **Each part simplified.** `"lods"` in `cook.json` simplifies every
  primitive; level *k* of the model draws each part's level *k* (or its
  cheapest), and its error is the largest of theirs.
- **Small parts left out.** A level leaves out the parts (a node's
  primitive) no larger than its error: leaving out a 3 cm rivet moves the
  surface no more than 3 cm. After the last level come levels that leave
  out ever larger parts, each doubling the size left out, while each
  saves a tenth of the triangles, up to parts smaller than half the model's size. The
  largest part always stays. A cart of a body, four wheels and forty
  rivets ends as its body alone once a wheel would cover less than a line.
- **Authored levels.** Levels the file holds are used instead of made
  ones, and `ponko cook` makes none for such a file. Three ways are read:
  a node with `MSFT_lod` (its `ids` are its cheaper versions, and
  `MSFT_screencoverage` in its extras the screen heights they switch at),
  a node with `ponko:lod` (its children with meshes are the levels, by
  name, as in [scenes](blender.md)), and siblings named `<name>_LOD0`,
  `<name>_LOD1`, ... Only the first level is part of the mesh `load_mesh`
  gives. A level without a screen height gets its error measured: how far
  its corners are from the first level's surface and the first level's
  from its own. The last level never stops drawing; give the `LodGroup`'s
  last level a `screen_height` to cull it. Files with skins or animation
  clips don't read `MSFT_lod`.

100,000 copies of that cart standing on a grid took 98 ms a frame at full
detail and 2.9 ms with its four levels (Apple M4 Max, 1920x1080,
`crates/ponko_bench/SCENE_LEVELS.md`).

What's not made yet: `GltfRoot::spawn` nodes don't pick up cooked levels
(load the file with `load_mesh_levels`), a file changed on disk while the
game runs keeps its old levels, lines and points get none, and there is
no merged level (every part baked into one mesh of one material).

#### Where levels work

| What draws many copies | Levels | Switching |
|---|---|---|
| `LodGroup` entities | yes | at a screen height, with crossfades, `LodHysteresis` or `LodFadeTime` |
| Instance batches (`create_instance_batch_levels`) and their instance cells | yes, distance bands | at once at a band's edge |
| Path batches (`create_path_batch_levels`) | yes, distance bands | at once at a band's edge |
| Crowds (`CrowdLevel`) | yes, distance bands | with a dithered crossfade (`CrowdLevel::fade`) |
| Far cells | merged proxies of their own | per cell |

The bands of a batch are worked out once from the screen heights, the
field of view and `ctx.scene3d.lod.bias`, and are measured from the
camera in the renderer's camera-relative space, so they hold far from the
world's origin.

### Far cells: towns and forests kilometres away

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Past a few kilometres a house or a tree is a pixel or less, and drawing
each copy costs about as much whatever its mesh is: 85,000 copies past
2 km cost 2 to 3 ms of GPU time in full, simplified or as cards alike
(`crates/ponko_bench/FAR_FIELD.md`). What removes that cost is drawing a
whole cell of copies as one mesh. `FarCellBuilder` merges a cell's copies
into one mesh and simplifies it, and the cell is drawn as a one-copy
instance batch whose level starts where the copies' own levels end:

<div class="lang-pair">
<div>

```rust,no_run
# use ponko::prelude::*;
# use ponko::render::{FarCellBuilder, InstanceBatchOptions, InstanceLevel, MeshData};
# fn town(ctx: &mut Ctx, house: &MeshData, houses: &[Mat4], centre: Vec3) {
// The copies draw up to 2 km (their batch's last level ends there).
let copies_end = 2_000.0;
let mut cell = FarCellBuilder::new(centre);
cell.add(house, Color::rgb(0.85, 0.8, 0.7), houses, &[]);
// A grid two pixels wide at the distance the cell starts drawing.
let grid = 2.0 * FarCellBuilder::pixel_size(copies_end, ctx.scene3d.camera.fov_y, 720.0);
let merged = cell.build(grid);
if !merged.indices.is_empty() {
    let white = ctx.gfx.default_material();
    let mesh = ctx.gfx.create_mesh(&merged, white);
    let far = InstanceLevel {
        mesh,
        min_distance: cell.switch_distance(copies_end),
        max_distance: f32::INFINITY,
        camera: true,
        shadows: false,
    };
    let options = InstanceBatchOptions::default().with_cast_shadows(false);
    ctx.gfx.create_instance_batch_levels(&[far], &[Mat4::from_translation(cell.center())], &[], options);
}
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:far_cell}}
```

</div>
</div>

`add` takes each kind of copy with its material's colour and the copies'
tints; the merged mesh keeps them as corner colours (averaged in linear
light), so one white material draws every kind. Texture coordinates are
not kept: give a textured material its average colour. `build` clusters
every corner within one grid cube into one, keeps faces that face
different ways apart so walls and roofs stay lit as such, and drops what
collapses; it is empty when nothing is left. A grid as wide as a pixel at
the start distance keeps what a pixel can show; two pixels halves the
triangles again. Several levels, each on a coarser grid from a farther
distance, are several `InstanceLevel`s of the same batch.

`switch_distance` starts the cell where none of its copies can have
stopped yet: the copies' end less the cell's radius. Within a band as wide
as the cell both draw, the merged mesh lying on the copies it stands for,
so nothing goes missing at the switch.

What it costs and what it doesn't do:

- **Memory and build time**, chosen by the grid: in the bench's 20 km
  wedge of 92,800 copies (174 cells of 1 km), a one-pixel grid made 218 MiB
  of mesh data and a two-pixel grid 80 MiB; building took 1.6 to 3 s on
  one thread. `FarCellBuilder` touches no engine state, so build cells on a
  worker thread, or offline and save the meshes with the cell. In a
  streamed world only loaded cells hold one.
- **No shadows.** The cell casts none; at kilometres the sun's cascades
  usually end well before.
- **No movement.** A copy that moves or is removed means building its cell
  again.
- **Origin shifts are free**: the cell is an instance batch, so
  `origin::shift` moves it with every other batch without building it
  again, and its positions are relative to its origin, so precision
  doesn't depend on where the cell is.
- **Every GPU tier**, WebGL2 included: it is a plain mesh with corner
  colours in an ordinary batch. On WebGL2 the batches take the CPU path,
  which is the path where merged cells measured cheapest.

For copies seen nearer, where each copy is still several pixels, the same
simplifier makes a far level of one mesh: `MeshData::clustered(grid)` for
the last `InstanceLevel` of a batch or a `LodLevel`, or for a `ShadowMesh`.
In the bench it gave the best far picture of the per-copy representations
at the least memory. Impostors (cards showing a view baked from the model)
were measured too and not adopted: on the GPU measured (Apple M4 Max) the
cut-out cards cost as much as the full meshes and show the bake's lighting; see `FAR_FIELD.md`.

From C, `ponko_far_cell_new`, `ponko_far_cell_add`, `ponko_far_cell_build`,
`ponko_far_cell_switch_distance` and `ponko_far_cell_free` do the same
(C++ `ponko::far_cell`), `ponko_far_pixel_size` picks the grid, and
`ponko_mesh_data_clustered` (C++ `mesh_data::clustered`) simplifies one
mesh.

## Occlusion culling

In a town or a forest, most of what's in view is behind something: a
house, a hill, a trunk. With occlusion culling on, those models aren't
drawn.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:occlusion}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:occlusion}}
```

</div>
</div>

- **How.** After the depth pass, a compute pass shrinks the depth to a grid
  of tiles (about 160 across) holding each tile's farthest depth. The CPU
  reads it back without waiting for the GPU, so the grid it culls with is
  one to three frames old. A model is skipped when its bounding box, seen
  from where the camera was then, lies behind that depth everywhere it
  covers. The test is a handful of lookups per model, done on all cores
  with the rest of the culling.
- **Late by a frame.** Something that comes out from behind a wall can show
  up a frame or two late. Turning the camera doesn't cause this (the
  grid is tested from the view it was drawn from). Moving it can, so the
  box is grown by how far the camera moved since that frame. A cut to a new
  place is safe: nothing far from the old view is culled.
- **Shadows.** Hidden models still cast shadows into the view.
- **What counts as an occluder.** Everything solid that the camera
  drew, including cut-out leaves (only their opaque texels). Transparent
  surfaces and particles hide nothing.
- **Cost and limits.** Making the grid reads each depth sample once, and
  testing a model costs far less than drawing it. `ctx.perf.render_stats().occluded`
  counts the models skipped last frame. Needs compute shaders: on WebGL2
  nothing is culled. Cameras that draw into render targets don't cull.

## Details

Measurements, and what was tried and turned down. No game needs them.

### Frame generation: pacing and cost

Elsewhere than macOS the engine takes the window's images late as well:
the generated image is put into the swap chain's next image and presented
at the end of the frame, and the drawn one waits for the middle of the
next frame's 3D work (half its command buffers are submitted, then the
drawn image is presented, then the rest), so the GPU's own order spaces
the two about half a drawn frame apart, whatever the present mode.
`PONKO_FRAME_GENERATION_PACING=immediate` presents both back to back at
the end of the frame instead (for comparing). On Direct3D 12
`FrameGenerationStats::shown_intervals_ms` comes from the swap chain's
statistics (the refreshes the images were really shown on); on Vulkan wgpu
gives no presentation times, so there it holds when the images were
handed to the swap chain.

Measured with AMD's back end on an NVIDIA GTX 1650 SUPER (4 GB, a 144 Hz
display with variable refresh, windowed at 1920x1080), in a heavy 3D scene
of a private game walking and driving, on Vulkan:

| | drawn per second, off | on: drawn / shown | generator GPU time | shown intervals p5 / p50 / p95 |
|---|---|---|---|---|
| walking, native | 58 | 42 / 85 | 5.6 ms | 7.4 / 11.5 / 15.0 ms |
| walking, native, `immediate` | 58 | 37 / 73 | 6.1 ms | 0.7 / 6.9 / 27.2 ms |
| walking, `render_scale` 0.67 | 71 | 50 / 100 | 4.3 ms | 2.7 / 10.0 / 18.2 ms |
| walking, `render_scale` 0.59 | 70 | 55 / 110 | 4.2 ms | 2.6 / 8.4 / 16.0 ms |
| driving, native | 61 | 46 / 92 | 4.9 ms | 5.3 / 10.7 / 16.7 ms |
| driving, `render_scale` 0.59 | 77 | 55 / 110 | 4.0 ms | 2.0 / 8.4 / 16.3 ms |

(The frames drawn smaller were scaled up with AMD's FSR upscaler, which the
engine no longer has.) So on that GPU it doubles the frames shown but costs a quarter to a third
of the frames drawn: the generator's 4 to 6 ms come out of each drawn
frame. Input is read once per drawn frame, and each drawn frame reaches the
screen later: about 6 ms more for the slower drawn frame and half a drawn
frame (about 12 ms) for the wait, some 18 ms in all at native size by the
engine's own frame times. The late presentation keeps the two images
apart (the `immediate` row shows what back-to-back presents do: pairs of
images 1 ms apart); it doesn't make them exactly even when the frames
themselves vary. In a light scene (the `3d` example at 1280x720, 3.0 to
3.5 ms per generated frame) both back ends ran at 72 drawn and 144 shown
frames a second, and on Direct3D 12 the swap chain's statistics showed
every image on its own refresh (6.94 ms apart, p5 to p95). The images and
buffers take about 160 MB of video memory at 1920x1080. Compiling its 17
compute pipelines takes about a minute on Direct3D 12 the first time it
runs (wgpu compiles with FXC there), during which that frame waits.
