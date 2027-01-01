# Water: lakes, rivers and seas

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/water.rs`,
> `water_render_test.rs`, `water_kit_render_test.rs`, `water_look_render_test.rs`. Platforms: Linux, macOS
> and Windows, headless (the workspace tests in the list of checks). Graphics:
> offscreen render tests, required on Windows (DirectX 12 on the WARP software
> adapter) and run on Linux and macOS only where a GPU is found. Missing: a
> reference game that uses it.

`ponko::water` (the `3d` feature) draws water and floats things on it.
Pick a preset (`WaterDesc::lake`, `river` or `sea`), change what you like
and spawn it: the kit builds the mesh, the material and any passes the
water needs, and the game keeps them up to date each frame.

- **Reflections**: the sky, screen-space (marched over the depth buffer
  in the water's own shader), or a planar mirror camera.
- **Refraction** of what is under the surface, with **absorption** by
  depth: shallow water is clear, deep water takes the water's colour.
- **Shore foam** where the water is shallow, and whitecaps on sharp crests.
- **Flow maps** for rivers: the surface detail drifts with the current.
- **Gerstner waves** for the sea, or **waves from a spectrum** (an FFT
  ocean), with a CPU query of the same waves for buoyancy and gameplay.
- An **underwater** screen effect when the camera dips below the surface:
  the water glows brighter toward the surface and the sun, darker below.
- **Contact ripples** where things touch the water.
- **Buoyancy** for 3D physics bodies (the `physics3d` feature).

Run `cargo run --release --example water --features physics3d` to fly
over a lake on a plateau, a river carrying crates down to a beach, and
the sea: 1, 2 and 3 pick the quality, R the lake's reflection, Space
drops a crate. The terrain example (`examples/terrain`) fills its
valleys with a water-kit lake: a planar mirror of the hills, and the
underwater view when the camera dives in (U toggles it).

## Bodies of water

A `WaterDesc` is plain data. Its presets:

| Preset | What it is |
|---|---|
| `WaterDesc::lake(center, size, level)` | still water over an area: light ripples, screen-space reflections, shore foam, contact ripples |
| `WaterDesc::river(center, size, level, flow)` | a current of `flow` m/s; `with_flow_map` for one that bends |
| `WaterDesc::sea(level, wind, height)` | six Gerstner waves around `wind`, about `height` metres trough to crest; its mesh follows the camera to the horizon |

Water shows what is under it, so a sea needs a bottom. Where the terrain ends
under it, a straight line shows in the water: set
[`bottom_shows`](#bodies-of-water) to how deep the ground is there, and the
bottom is out of sight before it ends.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/water/game.rs:bodies}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:water_scene}}
```

</div>
</div>

Spawn one with `Water::spawn(ctx, desc)` (`try_spawn` returns the error
when the GPU can't make its textures).
`Water::new(desc)` is the component alone, for a bundle of your own; what
it's drawn with is made on the next frame.

In the editor, **Add Entity** has a **Sea**, a **Lake** and a **River**.
On an entity with a `Transform`, as everything in a level has one, the water
is where that says: its position is the middle of the area and the level.

`despawn_water(ctx, entity)` frees everything it made. So does the game,
on the next frame, for water that left the world any other way: with
`load_scene`, or a plain despawn.

Water is saved with the world: its settings, glint, waves and current. Its
place, waves and current are in the world hash too, its look isn't. What it's
drawn with is made from those. The surface is a
[derived entity](ecs.md#derived-entities) that the game keeps, so
`Water::material()` and `Water::mesh()` give `None` until the game has drawn
the water once, and a peer that joins a session gets the same sea.

To change the
quality or the reflection of running water, call
`rebuild_water(ctx, entity, quality, reflection)`: it keeps the entity
(see [Changing running water](#changing-running-water)); the example does
that on its keys.

The look comes from a few fields: `absorption` (how much of each colour
the water swallows per metre: red goes first in real water), `scatter`
(the colour of deep water), `foam` and `shore_foam` (how much foam, and
how deep the water is where shore foam ends) and `refraction`.
`bottom_shows` is how deep the bottom can be seen, in metres (0 as deep as
the light gets): it fades into the colour of the water on the way there. The
colour, the foam and the sun's glint can change while the water runs.

A `FlowMap` holds one velocity per texel over the water's area, from a
function (`FlowMap::from_fn`) or from RGBA8 texels as an image holds them
(`FlowMap::from_rgba`: red is the speed along x, green along z, 128 is
still). The shader slides two layers of surface detail downstream, each
restarting every two seconds while the other shows, so the detail never
stretches; floating bodies drift with the current too.

### The sun's glint

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

The sun's glint on the surface (the bright, broken pillar a low sun draws
over wavy water) has two settings, a `WaterGlint`, given when the water is
spawned with `Water::spawn_with_glint(ctx, desc, glint)` (`try_spawn_with_glint`
returns the error) or later with `Water::set_glint(glint)`; `Water::glint()`
reads it back:

| Field | Default | What it does |
|---|---|---|
| `strength` | `1.0` | the glint's strength. 1 is the look the water has always had, 0 removes the glint, a value in between softens it. Not negative |
| `sharpness` | `600.0` | how tight the highlight is, as its exponent (held between 1 and 20000). Lower is wider and dimmer, higher is narrower and brighter: the peak goes with the exponent, so a wider glint spreads about the same light |

`WaterGlint::new(strength, sharpness)` makes one, and `WaterGlint::default()`
is the glint the water drew before the settings existed: `Water::spawn` uses
it, so the picture of existing water doesn't change. Soften the pillar of a
low sun by lowering the strength, and spread it by lowering the sharpness;
both together:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::water::{Water, WaterDesc, WaterGlint};
# Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
let sea = WaterDesc::sea(0.0, vec2(-0.8, 0.5), 1.2);
let water = Water::spawn_with_glint(ctx, sea, WaterGlint::new(0.4, 300.0));
# assert_eq!(ctx.world.get::<Water>(water).unwrap().glint(), WaterGlint::new(0.4, 300.0));
# });
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:water_glint}}
```

</div>
</div>

The glint is drawn only while the sun is above the horizon, and only on
the surface seen from above.

#### A low sun

With one setting for the whole day, a glint that looks right at noon
burns a tall, narrow column into the sea at sunrise and sunset: at a
grazing angle the same tight highlight stretches towards the horizon.
`WaterGlint::with_low_sun(LowSunGlint)` makes the glint follow the sun:
below `elevation_degrees` above the horizon it eases, smoothly, towards
the low sun's `strength` and `sharpness`, reaching them with the sun on
the horizon. Above that elevation the glint is exactly its own, so the
setting changes nothing at midday. It is off by default.

| `LowSunGlint` field | Default | What it does |
|---|---|---|
| `elevation_degrees` | `15.0` | the sun's height in degrees below which the glint starts to change (0: never) |
| `strength` | `0.6` | the glint's strength with the sun on the horizon |
| `sharpness` | `60.0` | its sharpness there: about three times as wide as the default glint, and with the strength a seventeenth as bright at its peak |

![The same sea at sunset with the sun 5 degrees up: the default glint on
the left, a narrow, burning column; the low-sun glint on the right, a
broad, soft shimmer](images/water-low-sun.jpg)

*A sea from `WaterDesc::sea` with the sun 5 degrees up, orange: the default
glint (left) and `WaterGlint::default().with_low_sun(LowSunGlint::default())`
(right).*

```rust
# use ponko::prelude::*;
# use ponko::water::{LowSunGlint, Water, WaterDesc, WaterGlint};
# Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
let dusk = WaterGlint::default().with_low_sun(LowSunGlint::default().with_elevation_degrees(12.0));
let sea = Water::spawn_with_glint(ctx, WaterDesc::sea(0.0, vec2(-0.8, 0.5), 1.2), dusk);
# assert_eq!(ctx.world.get::<Water>(sea).unwrap().glint(), dusk);
# });
```

The shader works the blend out from the frame's sun direction, so a day
and night cycle that moves the sun needs nothing more: no call per frame.

## Changing running water

A game with a day and night cycle, weather or a story beat changes its
water while it runs. Three setters on the `Water` component change the
look; the water's next update (`update_water`, at the end of `Phase::Late`)
writes the new values to its materials, a few bytes to the GPU with
nothing rebuilt, so they can be called every frame:

| Setter | What it changes |
|---|---|
| `set_color(scatter, absorption)` | the water's own colour and how it swallows light, on the surface and in the underwater view |
| `set_foam(foam, shore_foam)` | how much foam, and how deep the water is where shore foam ends |
| `set_glint(glint)` | the sun's [glint](#the-suns-glint), its low-sun setting included |

`Water::desc()` and `Water::glint()` read the new values back at once.
A system that eases the sea from a midday blue to a dusk teal as the sun
goes down:

```rust
# use ponko::prelude::*;
# use ponko::water::{LowSunGlint, Water, WaterDesc, WaterGlint};
fn dusk(ctx: &mut Ctx) {
    // 0 at noon, 1 at sunset, from the sun's height.
    let sun = -ctx.scene3d.lighting.sun_direction.normalize();
    let t = 1.0 - (sun.y / 0.5).clamp(0.0, 1.0);
    let noon = (vec3(0.0, 0.06, 0.12), vec3(0.35, 0.07, 0.04));
    let teal = (vec3(0.01, 0.12, 0.11), vec3(0.45, 0.1, 0.08));
    let scatter = noon.0.lerp(teal.0, t);
    let absorption = noon.1.lerp(teal.1, t);
    let glint = WaterGlint::default().with_low_sun(LowSunGlint::default());
    ctx.world.query::<&mut Water>().for_each(|water| {
        water.set_color(Color::rgb(scatter.x, scatter.y, scatter.z), absorption);
        water.set_glint(glint);
    });
}
# Game::new("sea", 320, 180).system(dusk).run_headless_with(2, |ctx| {
#     Water::spawn(ctx, WaterDesc::sea(0.0, vec2(-0.8, 0.5), 1.2));
# });
```

A setter given the values the water already has does nothing, so such a
system costs nothing on the GPU while the sun stands still.

The quality and the reflection decide the shader and the parts it is
drawn with, so changing them needs a rebuild:
`rebuild_water(ctx, entity, quality, reflection)` does it in place. The
entity, its components, its look, its glint, its current and the ripple
contacts waiting for the next frame stay; the surface's shader is
compiled again, and the mesh, the planar mirror's target and the contact
ripple field are made again only where the new quality or reflection
needs other ones (a new ripple field starts calm). Everything is made
before anything old is freed, so an error leaves the water as it was. It
returns `Ok(false)` for an entity without water.

The cost, measured in a release build on an Apple M4 Max (Metal) with a
1280x720 sea at `Medium` drawn offscreen (`cargo test --release --features
gpu-tests --lib live_look_and_rebuild_cost -- --ignored --nocapture`):

| What | Cost (three runs) | Compared with |
|---|---|---|
| `set_color` and `set_glint`, the calls | 1.4–1.5 µs | |
| the water's update that sends the change | 0.14–0.15 ms | 5 µs without a change |
| the whole frame with a change | 3.2–4.0 ms | 3.2–4.2 ms without one |
| `rebuild_water`, Medium to High and back | 144–162 ms (worst 300 ms) | 201–362 ms to despawn and spawn |
| the frame after a rebuild | 9–15 ms | 6–8 ms for a plain frame; 13–34 ms after a respawn |

Most of the update's cost is the engine's first write to a material after
a frame, which costs about 0.05 ms for any material, a plain built-in one
too (the water writes two: the surface and the underwater view). The
machine was busy with other builds (load average 46 to 50), so the frame
times are noisy; the frames with and without a change are within that
noise of each other.

The setters are cheap enough for every frame. A rebuild compiles the
surface's shader again, and the next frame builds its pipelines: a
noticeable hitch, cheaper than despawning and spawning the water (which
compiles more), so it is for a settings menu or a loading screen, not
for every frame.

## Waves on the CPU

The sea's `Waves` are evaluated by the shader and by the CPU from the
same table, so what floats rides the waves you see. `Water::height_at`
and `Water::sample` (height, normal, velocity and how squeezed the
surface is) take a ground point and a time:

```rust
# use ponko::prelude::*;
# use ponko::water::{Water, WaterDesc};
# Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
let sea = Water::spawn(ctx, WaterDesc::sea(0.0, vec2(1.0, 0.0), 1.2));
let water = ctx.world.get::<Water>(sea).unwrap();
let t = water.drawn_time(&ctx.time);
let under_the_boat = water.sample(vec2(12.0, -3.0), t);
assert!(under_the_boat.height.abs() < 1.2);
# });
```

`Water::drawn_time(&ctx.time)` is the time the surface is drawn at this
frame: pass it to ask about what the player sees. Every kind of wave is
drawn on the simulation's clock, `ctx.time.sim_time()` plus `fixed_alpha()`
of a fixed step, which buoyancy uses too. So boats keep riding the waves on
screen after a pause, a change of speed, a slow frame that dropped steps
or a loaded save, and a paused game's sea stands still, with its small detail,
its foam and the caustics under water. A GPU
test reads the drawn surface back and compares
it with `height_at`: they agree to within 1 cm (5.8 mm worst over the
probes on the test machine).

Far away, waves and ripples shorter than a few pixels fade out of the
normal so the sea doesn't shimmer; the heights the CPU sees don't change.

## Waves from a spectrum

`Waves::spectrum` is the other kind of sea: instead of six Gerstner
waves, thousands of waves of every length, from a wind-driven (Phillips)
spectrum turned back into a surface by an inverse FFT each frame. The
surface is a square of `tile` metres that repeats, worked out on a grid
of 64, 128 or 256 cells; its waves run with the wind and the crests get
sharper with `choppiness`. A seed picks the sea, so a seed always gives
the same waves on every machine, and the sea loops every
`SPECTRUM_PERIOD` (200 s) so the shader's numbers stay small however
long a game runs.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::water::{Water, WaterDesc, WaveSpectrum, Waves};
# Game::new("sea", 320, 180).run_headless_with(0, |ctx| {
let storm = WaveSpectrum::new(vec2(12.0, 4.0), 2.5) // wind in m/s, height in m
    .with_tile(256.0, 128)
    .with_choppiness(1.2)
    .with_seed(7);
let sea = Water::spawn(ctx, WaterDesc::sea(0.0, vec2(12.0, 4.0), 2.5).with_waves(Waves::spectrum(storm)));
let water = ctx.world.get::<Water>(sea).unwrap();
let height = water.height_at(vec2(30.0, -8.0), water.drawn_time(&ctx.time));
assert!(height.abs() < water.desc().waves.max_height());
# });
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:water_spectrum}}
```

</div>
</div>

`height` is the significant wave height (trough to crest of the highest
third, four times the heights' spread). The wind's speed sets how long
the biggest waves are (about `0.9 · speed²` metres): a square much
smaller than that leaves them out.

Where it is worked out:

- **With compute shaders** (every native backend and WebGPU), compute
  passes on the GPU: one turns the spectrum to the drawn time (see the
  clock below), then one
  per FFT stage along x and along z (13 passes at 64 cells, 17 at 256).
- **Without** (WebGL2), the CPU works out the same field and uploads it
  each frame. Its FFT is [rustfft](https://crates.io/crates/rustfft)'s,
  which uses the CPU's SIMD (NEON, SSE or AVX) where there is some, and
  WASM SIMD in a web build made for it (see [On the web](#on-the-web)).
- **The CPU's queries** (`height_at`, `sample`, buoyancy) run the same
  FFT on the CPU at the time asked, once per moment (the last three asked
  are kept), so what floats rides the waves that are drawn. Buoyancy and
  `sample` also need the sway's speed, which costs about half a moment
  more; when a moment worked out without it is asked again with it (a
  WebGL2 upload, then buoyancy at the same time on the next fixed step),
  the next moments are worked out with it from the start, so each is still
  worked out once, until a moment so worked out goes unasked. A frame
  of a WebGL2 sea with something floating at 128 cells costs 0.21 ms of
  CPU field instead of 0.31 ms (0.82 to 0.87 instead of 1.35 to 1.42 ms
  at 256 cells; `upload_and_buoyancy_frame_cost`, release, one thread,
  medians of five rounds alternating before and after, three runs on an
  idle Apple M4 Max on 2026-11-22; on a busy machine it gave 0.21 against
  0.35 ms and 0.93 against 1.55 ms). A
  GPU test reads the drawn surface back and compares it with `height_at`: 9.9 mm worst
  with the GPU's FFT, 9.1 mm with the CPU's upload, on a 1.5 m sea; the
  GPU's field matches the CPU's to 6 mm (it runs in half floats).
- **The clock.** Waves from a spectrum, like all waves, are drawn on the
  simulation's clock, where floating bodies ride them: `ctx.time.sim_time()` plus
  `fixed_alpha()` of a fixed step (`Water::drawn_time`; the GPU's pass
  gets it in full precision, taken within `SPECTRUM_PERIOD`). Until the
  game first pauses or changes speed this is the frame's clock to a
  microsecond, so nothing looks different. A paused game's sea stands
  still, and it works out and uploads
  nothing while paused; at another simulation speed the waves run at that
  speed. After a pause the drawn waves are the ones floating bodies ride,
  where the frame's clock would leave them off by as much as the waves
  move in the time paused (a GPU test pauses for 1.2 s, then runs at double
  speed: the field drawn is the CPU's at the drawn time to 6 mm with the
  GPU's FFT and 0.5 mm uploaded on WebGL2, and 0.6 to 1.7 m off the
  frame clock's waves; `a_paused_or_sped_up_sea_is_drawn_on_the_simulations_clock`).
  `frame.time.x` in a shader pauses with them, but isn't the simulation's
  time to the tick after a loaded save or a slow frame: a game shader
  that draws something in step with the waves should take the drawn time
  in a material value instead. Waves from the wave table are worked out in
  their shader, which gets the drawn time the same way: a write of a few
  bytes a frame, none while the game is paused.
- **Sharing the fixed steps' moments.** Floating bodies ask for the
  waves at each fixed step's time, and the drawn time falls between two
  steps, so with a variable frame rate the two never meet. The WebGL2
  upload therefore blends the moments of the two steps around the drawn
  time, which the floating bodies ask for anyway: a frame works out at
  most the moment one step ahead, and none when it falls between the same
  steps as the last. On the simulation's clock this holds through pauses
  and speed changes (`pausing_resuming_and_changing_speed_keep_one_moment_a_step`
  runs the engine's clock through a pause, a single step, resuming, double
  and half speed: at most one moment a step all along). The blend is within a millimetre of
  the moment it stands for (0.98 mm worst on the 1.5 m sea at 128 cells,
  both in the half floats they are uploaded in;
  `the_drawn_blend_of_two_steps_is_the_moment_between`). Without floating
  bodies it blends only when that costs no more moments than drawing the
  frame's own (two once, to start), so frames faster than the steps work
  out one moment a step instead of one a frame. Measured with `variable_frame_rate_cost` (release, one thread's CPU
  time, rounds alternating before and after, three runs on an idle
  machine on 2026-11-22, which agreed within 2 %; both columns include the
  faster half-float upload below): with something floating, 50 steps a second
  and frames varying by a quarter, the moments worked out a frame fall
  from 1.35 to 0.35 at 144 frames a second, 1.83 to 0.83 at 60 and 2.67 to
  1.67 at 30.

  | Cells | 144 Hz | 60 Hz | 30 Hz |
  |---|---|---|---|
  | 64 | 0.045 → 0.019 ms | 0.067 → 0.040 ms | 0.104 → 0.077 ms |
  | 128 | 0.195 → 0.079 ms | 0.287 → 0.171 ms | 0.445 → 0.330 ms |
  | 256 | 0.84 → 0.34 ms | 1.25 → 0.74 ms | 1.94 → 1.43 ms |

  Without floating bodies, 0.128 → 0.056 ms at 128 cells and 0.56 → 0.24
  ms at 256 at 144 frames a second, 0.128 → 0.114 and 0.56 → 0.49 ms at
  60; at 30 the same moments either way, and the same cost. (On a busy
  machine, load average 100 to 170, before the faster upload, the floating
  rows were 0.35 → 0.21, 0.41 → 0.31 and 0.68 → 0.60 ms at 128 cells and
  1.59 → 1.14, 2.06 → 1.50 and 3.14 → 2.61 ms at 256.)
- **The upload's half floats.** The field goes up as half floats, a
  conversion of every one of its numbers each frame, which on its own
  cost about as much as a moment of the field at 128 cells. Where the CPU
  converts half floats itself (F16C on x86, FP16 on ARM, used through the
  [half](https://crates.io/crates/half) crate, which checks at run time)
  the upload uses it, a chunk of 1024 at a time; elsewhere (the web, an
  older x86) a branch-free conversion that a loop vectorises. Both give
  the bits the conversion gave before for every one of the 2^32 floats
  (`every_float_converts_as_the_reference`, run by hand; the test suite
  checks zeros, subnormals, infinities, NaNs and rounding ties). Measured
  alone with `half_upload_cost` (release, one thread's CPU time per
  upload, medians of five runs of 100, three sets on an idle Apple M4 Max
  on 2026-11-22), against 0.124 ms (128 cells) and 0.53 to 0.54 ms (256)
  for a moment of the field:

  | Cells | Upload of one moment | Upload blending two |
  |---|---|---|
  | 128 | 0.083 to 0.089 → 0.0067 ms | 0.107 → 0.0128 ms |
  | 256 | 0.333 to 0.354 → 0.0265 ms | 0.427 to 0.428 → 0.051 to 0.052 ms |

  With both, a WebGL2 frame with something floating costs the "after"
  column of the table above: 0.08 ms of CPU field at 128 cells and 144
  frames a second (0.17 ms at 60, 0.33 ms at 30), and 0.34, 0.74 and
  1.43 ms at 256 cells; the browser's conversion was not measured.

Cost, measured on an idle Apple M4 Max (Metal) on 2026-11-22, three runs
(1-minute load 1.3 to 1.8). The GPU column is from `spectrum_waves_cost`
in the engine's tests; the CPU columns from `cpu_field_cost`, the median
of 15 new moments in each of five rounds, one thread:

| Cells | GPU time over a Gerstner sea (1280x720) | One CPU field | With the sway's speed (buoyancy) |
|---|---|---|---|
| 64 | 0.15 to 0.19 ms | 0.028 to 0.029 ms | 0.044 to 0.046 ms |
| 128 (default) | 0.18 to 0.23 ms | 0.121 to 0.124 ms | 0.190 to 0.195 ms |
| 256 | 0.22 to 0.27 ms | 0.53 to 0.54 ms | 0.82 to 0.84 ms |

On a machine busy with other work (load average 70 to 116) the GPU
column read 0.57 to 1.02 ms and the CPU columns up to three times these.

The GPU column is the whole frame's GPU time against the same sea with
`Waves::sea` (the copies between FFT passes aren't timed). The CPU
columns are paid in a frame only when something asks the CPU (a WebGL2
upload, a query, a floating body), once per moment however many points
are asked; the underwater check skips the query while the camera is
clearly above or below every wave. The CPU's field used to be a plain
radix-2 FFT, worked out output by output as the GPU's passes do: in the
same runs it takes 0.13 ms at 64 cells, 0.61 ms at 128 and 2.8 to
2.9 ms at 256 (4.2 ms with the sway's speed): the field is now about
five times cheaper. Splitting it across worker threads was
tried and left out: on a busy machine waiting for the threads cost more
than the whole field (0.4 to 40 ms at 256 cells).

On a desktop any size is cheap enough for buoyancy, even 256 cells (about
a millisecond a moment with the sway's speed).

### On the web

In a browser the CPU's FFT runs on the page's one thread, and on WebGL2 it
runs every frame (the upload). `web/smoke/spectrum.mjs` times it in a
headless browser with the fixture `examples/web_spectrum.rs`: one new
moment, and one with the sway's speed, at each size, in three builds. In
Chromium 156 (headless) on the same Apple M4 Max, the machine busy with
other work (load average 80 to 135), the median of three page loads of
fifteen readings each, over two sessions (the ranges cover both):

| Cells | One moment | With the sway's speed | One moment, WASM SIMD | With the sway's speed, WASM SIMD |
|---|---|---|---|---|
| 64 | 0.06 ms | 0.09 ms | 0.04 ms | 0.06 ms |
| 128 (default) | 0.24 to 0.25 ms | 0.35 to 0.36 ms | 0.16 to 0.17 ms | 0.24 to 0.26 ms |
| 256 | 1.10 to 1.14 ms | 1.65 to 1.70 ms | 0.70 to 0.74 ms | 1.04 to 1.07 ms |

The ordinary web build takes up to about twice the desktop's time above
(which has NEON).
A WebGL2 frame pays one moment for the upload, and one with the sway's
speed as well when something floats or asks `sample` at that time, so the
default 128 cells cost about 0.6 ms of a 16.7 ms frame at worst, and 256
cells about 2.8 ms (less while the frame shares the fixed steps' moments,
above).

**128 cells is the web's default and the cheapest correct choice**: it is
cheap enough on any build, and it is what the GPU path draws, so the same
seed gives the same sea on every machine. Halving the grid (64 cells)
saves under half a millisecond and drops the shortest waves; 256 cells is
fine on a fast machine but costs about 2.8 ms (1.8 ms with WASM SIMD) a
frame on WebGL2. There is no update-rate setting: the field is drawn at
the drawn time (from the two fixed steps around it, see above), once
per moment however many queries ask, and an older moment would leave
floating bodies off the drawn waves.

**WASM SIMD** is optional. `web/build.sh --simd` turns it on: the
`wasm-simd` feature and `simd128` for the whole module, always together:

```sh
web/build.sh --simd --features 3d --bin my_game
```

That makes a moment 1.4 to 1.6 times faster (0.08 ms saved at 128 cells,
0.4 to 0.6 ms at 256), and the module then needs a browser with
fixed-width SIMD (Chrome 91, Firefox 89, Safari 16.4). Each half alone is
no good, which is why the feature refuses to compile without the flag:
`simd128` alone changed nothing (0.99 to 1.05 times), and rustfft's SIMD
code alone made a moment three times slower (0.99 ms instead of 0.24 at
128 cells), its SIMD functions called from code built without SIMD. The
default build leaves both off, for older browsers. (By hand, the same
build is `--features ponko/wasm-simd` with
`CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C target-feature=+simd128"`,
or the flag added to `RUSTFLAGS` if you set that.)

## Floating bodies

Give a 3D physics body a `Buoyancy` (`Buoyancy::cuboid(size)`,
`Buoyancy::sphere(radius)`, or your own sample points with
`Buoyancy::points`) and the game pushes it up by the water it
displaces at each fixed step, and drags it along with the water's motion
(waves and current). A body half as dense as water settles half under
and follows the waves; the result is deterministic on the fixed step.

```rust
{{#include ../../examples/water/game.rs:crate}}
```

`drag` (4 by default) is how quickly the water pulls a body along: the
share of the velocity gap it closes per second for a floating body.
Light things float as well as heavy ones: a beach ball that falls in bobs
up and settles on the surface.
Bodies crossing the surface start contact ripples (`ripples: false`
turns that off), and `submerged` says how much of the body was under
water at the last step.

## Contact ripples

`Water::touch(at, radius, strength)` starts a ring of ripples. They run
in a small simulation (a damped wave equation on a grid) over a square of
`ripple_area` metres, and only there:

- on a lake or river, the square is around the water's centre: rings
  appear up to half of `ripple_area` from it (a lake's square covers the
  whole lake up to 64 m; a river's is 48 m);
- on a sea, or any water with `follow_camera`, it follows the camera:
  rings appear up to half of `ripple_area` from the camera along x and z,
  24 m by default, and stay where they are on the water as the camera
  moves on.

A touch outside the square does nothing. A larger `ripple_area` spreads
the same texels over more water, so small rings get coarser.

The simulation takes 60 steps a second on the simulation's clock, so rings
look the same at any frame rate, stop while the game is paused and follow
`ctx.time.set_speed`. A frame takes four steps at most: below 15 frames a
second they fall behind. Rings spread at about 3 m/s at every quality.
Only on a square with texels finer than about 7 cm (under 19 m across at
`High`, 10 m at `Medium`, 5 m at `Low`) are they slower. Three contacts
start per step and the rest wait their turn.

With compute shaders a compute pass runs each step on the GPU. Without them
(WebGL2) the CPU runs the same simulation and uploads the grid while
anything moves (128 x 128 texels at `Medium`), and nothing while the water
is still; a GPU test checks the CPU leaves the grid the compute pass does.

## Quality and cost

| Quality | Mesh cells | Detail octaves | Refraction | Reflection steps | Planar mirror | Ripple texels |
|---|---|---|---|---|---|---|
| `Low` | 48 | 1 | off | sky only | ¼ of each side | 64 |
| `Medium` (default) | 96 | 2 | on | 12 | ½ of each side | 128 |
| `High` | 160 | 3 | on | 24 | ½ of each side | 256 |

GPU time added by a 1280x720 frame of open sea, against the same frame
without water, measured with timestamp queries (median of three runs,
each the median of its frames; the spread is the nine runs of three
invocations), on an Apple M4 Max (Metal) on an idle machine (2026-11-22,
revision `9235ea05`, load average 1.8 to 2.1):

| Preset | Added GPU time | Runs |
|---|---|---|
| `Low` | 0.15 ms | 0.154–0.155 ms |
| `Medium` | 0.60 ms | 0.593–0.666 ms |
| `High`, screen-space reflection | 1.98 ms | 1.95–2.04 ms |
| `High`, planar mirror | 0.51 ms | 0.50–0.54 ms |

An earlier run on the same machine under heavy load from other work (load
average 90 to 180) measured three to four times these (0.68, 2.66, 3.83
and 2.04 ms). The planar
mirror looks cheaper only because the test scene is a few boxes: it
draws the scene a second time, so its cost grows with the scene, while
screen-space reflections cost the same whatever is on screen. Measure
with `cargo test --release --features gpu-tests --lib water_quality_gpu_cost --
--ignored --nocapture`.

## Free when unused

The kit makes nothing until you spawn water: no passes, textures or
shaders. A GPU test checks that a game running the kit's update with no
water draws the same image with the same draw calls, passes and GPU
memory as a game without it, and that the kit made no render target,
compute pass, effect or shader. Headless tests check that despawning
water, or rebuilding it at another quality, leaves none of its textures,
shaders or passes behind.

## Backends and the web

The water's shaders are checked for every native backend (with and
without multisampling) and translated to GLSL ES 3.0 for WebGL2 in tests.
On WebGL2 everything works: contact ripples and waves from a spectrum
are worked out on the CPU and uploaded (see above), and the flat-sky
reflection uses the frame's sky colour times the ambient light, as the
rest of the renderer does without a sky shader. GPU tests run both on a
device limited to what WebGL2 allows.

## From C and C++

`PonkoWaterDesc` is a versioned descriptor: fill it with
`ponko_water_desc_lake`, `_river` or `_sea`, change fields (up to
`PONKO_WATER_MAX_WAVES` waves, a flow map as RGBA8 texels, which is
copied) and spawn it with `ponko_ctx_spawn_water`. `ponko_game_water`
adds the plugin; `ponko_ctx_water_sample`, `ponko_ctx_water_touch` and
`ponko_ctx_despawn_water` do the rest, and `ponko_ctx_water_drawn_time`
gives the time the surface is drawn at (Rust `Water::drawn_time`). C++
wraps them as `ponko::water_desc::sea(...)`, `ctx.spawn_water`,
`ctx.water_height`, `ctx.water_drawn_time` and `game.water()`. `ponko_ctx_set_buoyancy_box` and `_sphere` float boxes
and balls in fresh water. Everything else about a floating body is a
`PonkoBuoyancyDesc`, a versioned descriptor: `ponko_buoyancy_desc_box`,
`_sphere` or `_points` fills it (your own sample points, up to
`PONKO_BUOYANCY_MAX_POINTS`, are copied into it), then change the
water's density (`PONKO_FRESH_WATER_DENSITY` from the presets), the
drag or the ripple switch and give it to the body with
`ponko_ctx_set_buoyancy`; `ponko_ctx_buoyancy` reads it back. C++ starts
from `ponko::buoyancy_desc::box`, `sphere` or `from_points`:

```cpp
{{#include ../../examples/cpp/guide.cpp:buoyancy_desc}}
```

The ripples that wait for the water's next update (Rust
`Water::waiting_contacts`) are `ponko_ctx_water_waiting_contacts` (C++
`ctx.water_waiting_contacts(water)`). Each step of the ripples takes three; a body whose
ripple switch is off starts none, so a test sees the switch by its effect.
The update drains the waiting ones as the ripples step, so to ask only whether any
started, read the running total (Rust `Water::contacts_started`,
`ponko_ctx_water_started_contacts`, C++ `ctx.water_started_contacts(water)`)
in a system that runs after physics, once with the switch on and once with it
off: no maximum over the ticks needed.

A sea from
a spectrum is `PonkoWaterDesc` version 2: set `has_spectrum` and fill
`spectrum`, a `PonkoWaveSpectrum` that `ponko_wave_spectrum(wind,
height)` starts with the engine's defaults (C++ `ponko::wave_spectrum`
and `water_desc::with_spectrum`). A program built against version 1 keeps
its Gerstner waves.

Version 3 adds `glint` and `glint_sharpness`, the [sun's glint](#the-suns-glint)
(the presets fill in the defaults, 1 and 600; `glint` must be finite and
not negative, `glint_sharpness` finite and above 0). A program built
against an older version gets the default glint.

Version 4 adds `wind_ripple_strength` (Rust
`WaterDesc::wind_ripple_strength`): 1, the presets' value, is the usual fine
ripples of the wind, 0 a smooth surface that still has its waves and contact
ripples. Finite and not negative; a program built against an older version
gets the usual ripples.

Version 5 adds `bottom_shows` (Rust `WaterDesc::bottom_shows`): how deep the
bottom can be seen, in metres, or 0, the presets' value, for as deep as the
light gets. Finite and not negative.

Not bound yet: `WaterGlint::low_sun` (a C or C++ glint is the same at
every sun height, the default), the setters `Water::set_color`, `set_foam`
and `set_glint`, and `rebuild_water`; a C or C++ game changes the look or
the quality by despawning the water and spawning it again.
