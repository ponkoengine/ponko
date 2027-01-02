# Sky, fog and weather

> **Maturity: [tested](maturity.md).** Game: Shard Grove, played headless by
> `tests/shard_grove.rs` (the built-in sky, without fog or weather). Tests:
> `tests/precipitation_example.rs`, `tests/sky_kit_example.rs`,
> `tests/days.rs`, `tests/fog.rs` and the sky, fog and precipitation render
> tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in
> the list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

What is behind the world and in the air: the sky, fog, light shafts, clouds,
rain and snow. A level can say most of it in its file, without code:
[The look of a level](looks.md).

| To | Read |
|---|---|
| change the sky and the fog | [Sky and fog](#sky-and-fog) |
| draw a sky of your own | [A sky of your own](#a-sky-of-your-own) |
| light the night with a moon | [Moonlight](#moonlight) |
| clouds, stars, day and night | [The sky kit](#the-sky-kit) |
| let it rain or snow | [Rain and snow](#rain-and-snow) |

## Sky and fog

`ctx.scene3d.sky` draws a physical sky behind the 3D world, lit by the sun in
`ctx.scene3d.lighting`: blue by day, orange and red when the sun is low, dark blue
with stars at night. The same air lights the scene: the sun turns orange
and dims as it sets, and the sky's light (bluish in the shade) lights the
scene. One world unit counts as a meter. What follows is the code's side; a
level says the same in [its look](looks.md).

- `atmosphere`: on by default, and it draws the whole background. Off, the
  sky is flat: the background is the clear color (`ctx.gfx.clear`), and
  the ambient light comes from `sky_color`, `ground_color` and
  `equator_color` (see [Light and shadows](3d-light.md#light-and-shadows)). Those
  three are used only by the flat sky, like `fog_color`.
- `haze`: dust and water in the air. More gives a paler sky, a bigger
  glow around the sun and redder sunsets.
- `sun_size_degrees` (degrees across), `stars` and `night_light` (moonlight and
  starlight, when the sun is down).
- `moon`: the moon, and its light at night: see [Moonlight](#moonlight).
- `land_color`: the land past the end of your level, which fades into the
  haze at the horizon. Give it the color of your floor and a small level
  seems to go on; the sun and the sky light it as they light the floor.
  Reflections and the light from below show it too.
- `fog_density`, `fog_height` and `fog_falloff`: height fog, thickest at
  `fog_height` and thinning out above it. It takes the sky's color behind
  it (or `fog_color` without an atmosphere) and covers the sky near the
  horizon too.
- `fog_start` and `fog_end`: distance fog, none closer than `fog_start`
  and all fog past `fog_end`, whatever the height. Off while `fog_end`
  isn't past `fog_start` (the default). It takes the same color as the
  height fog, and covers the land below the horizon but not the sky.
- `fog_sun_glow` and `fog_sun_focus`: sunlight the fog scatters toward
  the camera, so both kinds glow when looking toward the sun; the focus
  (0 to under 1) draws the glow in close around it.
- `fog_sun_tint` and `fog_away_tint`: tints over the height fog's color
  looking toward the sun and away from it, blended linearly by the cosine
  of the angle to the sun: a warm ground mist toward a low sun and a cool
  one behind the camera. The distance fog keeps the plain color. White
  (the default for both) changes nothing.
- `fog_distance_glow`: the distance fog's share of `fog_sun_glow` (the
  height fog takes it in full). 1, the default, glows both alike; 0.8
  keeps the far distance fog a little dimmer toward the sun than the
  ground mist.
- A material's `fog_limit` (`MaterialDesc`, C and C++
  `PonkoMaterialDescEx`; 0 to 1, default 1) caps how
  much of it the fog can cover: below 1, at least `1 - fog_limit` of the
  surface shows through however thick the fog (a sea drawn to the
  horizon keeps its line).

`Sky::sun_direction_at(hour)` gives the sun's direction for a time of
day, for a day and night cycle: it rises in the east (+X) at 6, is
highest at noon and sets in the west at 18.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:sky}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sky}}
```

</div>
</div>

For a big open world, distance fog hides where the streamed world ends:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:distance_fog}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:distance_fog}}
```

</div>
</div>

Light shafts let the sun's shadows reach into the fog: where the mist is
in a tree's shade it stops glowing, so beams of sunlight show between the
trunks. They need fog with a sun glow and shadows, and reach as far as
the shadows do. Each pixel samples the shadow map 16 times along its
view ray, with a different offset every frame; temporal antialiasing
smooths that grain away.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:light_shafts}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:light_shafts}}
```

</div>
</div>

That march runs in every surface's shader, and again in every
see-through layer over it: a forest seen through a window, over a lake,
marches each pixel three times. `sky.light_shaft_mode` (not in 0.2.0: on `main`, for 0.3.0) moves it to a pass
of its own after the depth prepass, at half or a quarter of the
resolution, which the surfaces then read:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:light_shaft_pass}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:light_shaft_pass}}
```

</div>
</div>

- `LightShaftMode::InMaterial` (the default) marches 16 steps in each
  surface and layer. `Half` and `Quarter` march 28 steps once per block of
  2 x 2 or 4 x 4 pixels, along the ray of the block's farthest pixel; a
  see-through layer reads the result part of the way along it.
- Depth edges stay sharp: a solid surface only uses the blocks whose rays
  end near it, and marches itself where there are none, so a thin pole in
  front of a bright shaft neither picks up the shaft nor darkens the mist
  beside it.
- The blocks are coarser than pixels. Soft shafts look the same; very
  thin shadows in the mist come out a little softer, and the grain is in
  blocks, which temporal antialiasing and the temporal upscaler smooth
  out as they do the in-material grain.
- With the pass on, solid surfaces always go through the depth prepass.
  Its image holds 16 bytes per block (8.3 MB at half of 1920 x 1080) and
  exists only while the shafts are on in that mode.
- Where the pass can't run, the surfaces march as with `InMaterial`, the
  same picture: on WebGL2 and on GPUs with too few texture slots for the
  material shaders (the image is the 21st, after the decals', global
  illumination's, the reflections' and the terrain height map's), in
  [target cameras](3d-shaders.md#render-targets), for the
  sky behind everything and for held items. Each split-screen view runs a
  pass of its own.

In the `light_shafts` example the shafts took 5.7 ms a frame in the material,
2.4 ms at half and 2.0 ms at a quarter of the size, at 1920 x 1080 on an Apple
M4 Max ([measured](#what-the-sky-costs)).

### Moonlight

At night the moon lights the scene. While the sun goes from four to ten
degrees below the horizon, the directional light goes over to the moon, with
all that it has by day: shadows, highlights, light shafts. Less of
`night_light`, which comes from everywhere, is left then: the shade gets darker,
and what the moon shines on brighter.

`ctx.scene3d.sky.moon` says how:

- `phase`: 0 new, 0.25 half and growing, 0.5 full (the default), 0.75 half
  again. The moon stands as far behind the sun as its phase says: a full one
  is opposite the sun and up all night, a new one is with the sun. A half moon
  gives half the light; a new moon, or one below the horizon, gives none, and
  the night is as even as `night_light` alone makes it.
- `light`: 1 by default, where a full moon makes the open ground about half as
  bright again. 2 is a bright night with strong shadows, 0 a night without
  them.
- `direction`: which way its light travels, for a moon that stands where you
  want it.
- `size_degrees` across, and `brightness` to look at (0 draws none).

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let scene = &mut ctx.scene3d;
scene.lighting.sun_direction = ponko::render::Sky::sun_direction_at(22.0);
scene.sky.moon.phase = 0.4; // nearly full
scene.sky.moon.light = 1.5; // and bright
# }
```

Nothing of it needs the sky kit, only the atmosphere. A level says it in its
[look](looks.md) with `moon` and `moonlight`. From C and C++ the moon is in
the [sky kit's settings](#the-sky-kit) (`moon_phase`, `moon_light`), and counts
with the kit off too.

`lighting` keeps the sun as you set it: the moon's light is only in the
picture. If your game has a light of its own in the sun's place (another
planet, say), point `lighting.sun_direction` along that and set `sky.sun`
(a `SkySun`, Rust only for now) to the real sun: the colors of the sky, the
clouds and the stars follow that one, and the moon keeps out of it.

### A sky of your own

A game with its own sky (a stylized gradient, painted clouds, a night
sky) gives the engine a sky shader: WGSL with one function,
`fn sky(dir: vec3<f32>) -> vec3<f32>`, the sky's light in each
direction, without the sun's disk. Set it as `ctx.scene3d.sky.shader`
and the engine uses it everywhere it looks at the sky: the background
(run for every pixel), the fog's color, reflections and the ambient light
(baked from it), transparent surfaces and what reflection probes capture.

```rust
{{#include ../../tests/three.rs:sky_shader}}
```

Sky shaders are Rust-only for now: C and C++ have no `SkyShader` yet
(see [Still Rust-only](c-cpp.md#still-rust-only)).

- The shader reads `frame` (the sun's direction and color, the time) and
  the four values in `sky.shader_params` as `frame.sky_params[0]` to
  `[3]`; it can use the engine's helpers (`fbm2`, `noise2`, `hash2`) and
  declares no bindings. `ctx.gfx.load_sky_shader(path)` loads one from a
  file, which hot reload watches.
- A `SkyShader` is a [handle](handles.md): `ctx.free(shader)` drops its
  pipelines (a sky still set to it shows the atmosphere) and stops
  watching its file, and `ctx.live_counts().sky_shaders` counts them.
- The sun keeps the color and intensity in `ctx.scene3d.lighting`: the
  atmosphere's reddening is off. `sun_size_degrees` and `stars` still draw the
  sun's disk and the stars, and every fog setting applies.
- The ambient light is the sky shader's own light; with
  `sky.authored_ambient` it comes from `sky_color`, `ground_color` and
  `equator_color` instead, while the background, fog and reflections
  still show the shader's sky.
- The background follows `shader_params` at once. What fog, reflections
  and ambient light read is baked again when they, the sun or the
  lighting change, at most every `SkyShader::REBUILD_FRAMES` frames, so a
  parameter that moves every frame costs one bake that often. A sky that
  moves with `frame.time` alone (drifting clouds) moves only in the
  background: drive slow changes, like a time of day, through the
  parameters. Reflection probes with `ProbeRefresh::LightingChanged`
  refresh when the shader or its parameters change.

The `stylized_sky` example paints a banded sky with flat clouds through a
day, its colors set from the time of day; space switches to the built-in
atmosphere and back.

The sky costs two small passes a frame: one works it out for every
direction into a 256x128 texture, one draws it where nothing else was.
In the `shaders` example, the left and right arrows turn the time of day
and F turns fog on and off.

### The sky kit

The engine brings one sky shader of its own, ready to use: the sky kit.
Set `ctx.scene3d.sky.kit` to a `SkyKit` and the sky gets the physical
atmosphere with clouds drifting in the wind and a star field that turns
through the night. `DayNight` moves the sun and the
moon through the day; call its `update` once a frame. The picture goes with
the hour as in the [ready-made looks](looks.md#ready-made-looks-and-your-own):
exposure, haze, glow and the light from the sky. With `looks` off those stay
the game's.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:sky_kit}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sky_kit_day}}
```

</div>
</div>

- `clouds`: `coverage` (0 clear to 1 overcast), `kind` (0 flat sheets to
  1 tall heaps), `wind` (meters per second across the ground), `altitude`
  and `thickness` of the layer, `density`, `self_shadow` (how dark their
  shaded sides are), `silver_lining` (how they shine with the sun behind
  them) and `shadows` (how dark their shadows on the ground are).
  `detail` (0 to 1, default 0) sculpts the marched clouds: heaps carved
  from a small tiling 3D noise volume (Perlin-Worley shapes, cellular
  puffs eroding their edges, wispy toward the base), lit through several
  orders of scattering, with dark "powder" edges turned from the light and
  the sky's light falling off toward their bases. It shapes only what the
  volumetric presets march; the flat layer, the sky texture and the cloud
  shadows keep the coarse shapes.
- The [moon](#moonlight) is the sky's (`sky.moon`), and its light falls on the
  clouds too. `DayNight` moves its phase on each day.
- The stars use `sky.stars`, and the sun keeps `lighting.sun_direction`:
  as with the atmosphere, it reddens and sets near the horizon.
- The clouds cast shadows on everything lit by the sun, from a small
  map of the cloud layer drawn every frame, and they reach the fog: its
  glow toward the sun dims when clouds cover the sun, and an overcast sky
  greys it. The fog takes the color of the air, without the clouds, so none
  of them show on what stands in front of them.
- Everything the sky shader hook reaches sees the clouds: reflections, the
  ambient light (bright clouds light the ground a little, an overcast dims
  it) and what reflection probes capture.

`quality` picks how the clouds are drawn. `Low`, `Medium` (the default)
and `High` raymarch them through the layer at half the frame's width and
height, blended with the frames before (temporal reprojection) so the
steps' grain averages out; they differ in the steps per ray. `Low` and
`Medium`, the presets for mid-range GPUs, march only one pixel of each
2 x 2 block of that image a frame, a different one each frame, and keep
the reprojected clouds for the other three: they settle on the same
clouds as a full march within a few frames, a little softer while they
move fast across the screen. `High` marches every pixel every frame.
`Flat` draws a 2D cloud layer in the sky shader instead, with no cloud
passes; a WebGL2-class GPU always gets it.

A game can fly over the marched clouds: with the camera above their base
(`altitude`) they cover the ground, the water and what is see-through below
them, and planes and effects above them stay in front. A mountain that
reaches into them fades into them; how far in is an estimate, since the
clouds have no exact distance. The flat layer is only seen from below, and
so are the marched clouds in windows that show another camera's view.

At 1920x1080 on an Apple M4 Max the kit took 0.57 ms (`Flat`), 0.45 ms
(`Low`), 0.90 ms (`Medium`) and 3.96 ms (`High`)
([measured](#what-the-sky-costs)). A new kit's `quality` is `CloudQuality::Auto`: what the
[graphics quality](3d-quality.md#graphics-quality) says. Any other value is kept whatever
the player picks.

A game that never sets the kit pays nothing for it: no passes, textures
or shaders are made until it is on, and turning it off stops its passes.

From C, `PonkoSkyKit` is a versioned descriptor: fill it with
`ponko_sky_kit_defaults`, set it with `ponko_ctx_set_sky_kit` (`enabled`
false turns the kit off, but for the moon, which is in there too) and read it back with `ponko_ctx_sky_kit`.
`PonkoDayNight` is the clock: `ponko_day_night_new(hour, &clock)`, then
`ponko_ctx_update_day_night` once a frame (or `ponko_day_night_advance`
and `ponko_ctx_apply_day_night` to drive it yourself), and
`ponko_moon_illumination` says how much of the moon is lit at a phase. In
C++ they are `ponko::sky_kit`, `ponko::day_night` and the ctx calls
above.

The `sky_kit` example runs a day on fast forward over a field of blocks;
space pauses the clock, C cycles the cloud cover and Q the quality.

## Rain and snow

> **Not in 0.2.0.** On `main`. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Weather that follows the camera needs no emitter:
`ctx.scene3d.precipitation` takes a `Precipitation`, made from the
`Precipitation::rain()` or `Precipitation::snow()` preset. The particles
fill a box round the camera but are fixed to the world, as if the camera
were looking into a field of them that fills all of space, so they stay
continuous when the camera moves fast, turns or jumps, and they keep their
precision kilometres from the origin. Rain is drawn as thin streaks along its
motion and snow as soft flakes that sway. Both are lit by the sun (through
its shadows and the sky kit's cloud shadows) and by the sky, at day and at
night, and fogged like the rest of the scene.

- `intensity` (0 to 1) is the setting to change while the game runs. The
  drawn intensity, `ctx.scene3d.weather.intensity`, follows it over `fade`
  seconds, with particles fading in and out one at a time. To end a shower
  gradually, set it to 0. Setting `None` stops the drawing at once.
- `wind` (metres per second along x and z), `fall_speed`, `size` (width and
  length), `color`, `count` and `radius` set the look. `top` is a height in
  the world above which nothing falls, a cloud base.
- `ctx.scene3d.weather` holds the state that game code reads: `intensity`,
  and `wetness` and `snow_cover`, which build up over `build_up` seconds
  while it rains or snows and go back down over `dry_up`. A material shader
  reads the same three from `ponko_weather()` (`x` intensity, `y` wetness,
  `z` snow cover) to darken wet ground or whiten roofs.

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
use ponko::render::{Precipitation, PrecipitationCover};
// A 4 m square roof, 3 m up, in 0.5 m cells.
let roof = PrecipitationCover::new(vec2(10.0, -2.0), 0.5, 8, vec![3.0; 64]);
ctx.scene3d.precipitation = Some(
    Precipitation::rain()
        .with_intensity(0.6)
        .with_wind(vec2(4.0, 1.0))
        .with_cover(roof), // by hand; without it, solid roofs count
);
// Later: the snow sets in over its fade time.
ctx.scene3d.precipitation = Some(Precipitation::snow().with_intensity(0.4));
// Game code reacting to the weather.
let w = ctx.scene3d.weather;
let puddles = w.wetness > 0.5;
# let _ = (puddles, w.snow_cover);
# }
```

**Roofs keep it out by themselves.** It stays dry under everything solid (what
has a `Collider3D`, the blocks of a `BlockMap`, a terrain), indoors and seen
through a window from outside, and it rains through an open roof. The engine
looks down on the level about 20 m around each camera, in cells of 25 cm; a hatch
that opens lets the rain in. A roof that is only a model, without a collider,
isn't seen, but the ceiling below it usually is. The feature `physics3d` has to be
on. `ctx.scene3d.rains_on(point)` says whether what falls now reaches a point: a
fire that goes out, a bed of plants that is watered.

This costs nothing while nothing falls and nothing is wet or snowy. In a
development build, the first frame of snow took 2.8 ms to look at a house on open
ground, the next six 1 ms each and ten more 0.24 ms; after that it is next to
nothing, and 0.3 ms in a frame that moves the grid along, once every metre the
camera goes.

Where nothing is solid, or to say it yourself, `cover` takes a
`PrecipitationCover`, which counts instead of what the engine sees: a grid of
heights from above, such as roofs, bridges or a water surface. Nothing is drawn
below them. A grid of 64 × 64 cells is 16 KiB, uploaded once whenever it changes.

Every view draws its own: the main camera, each window view
(`ctx.scene3d.views`) and each target camera, round its own camera, so a
picture-in-picture view, a thumbnail or a screenshot camera has rain round
it, not round the main camera. A target camera whose `particles` are off
(`TargetCamera::with_particles(false)`, as reflection-probe captures use)
and an item icon draw none.

Weather that differs by region and over time, and a camera far above it:

- `map` takes a `PrecipitationMap`: amounts from 0 to 1 at points a few
  hundred metres apart, each scaling `intensity` there. Fewer particles
  fall where the amount is lower (each fades out at its own amount, so a
  front thins the rain smoothly as the camera crosses it), and the game
  moves a front by changing the amounts. Each view reads the 16 × 16
  points nearest its camera from its frame uniform; past them, the nearest
  carries on. Material shaders read it too: `ponko_weather_amount(xz)`, and
  `ponko_weather_at(world)`, which is `ponko_weather()` scaled by it and 0
  under a roof.
- As the camera climbs from `height_fade.x` to `height_fade.y` metres above
  `ground` (30 and 150 by default; a game over hills sets `ground` from its
  terrain), the drops round it thin out and a distant layer comes in: a
  quarter as many particles, larger by the ratio of `distant_radius`
  (1,500 m) to `radius`, in a box round the column from the ground up to the
  camera or `top`. From kilometres up, rain below is faint long streaks and
  snow a haze. `distant_radius = 0` turns the layer off.

What lies on surfaces is a material setting: `MaterialDesc::weathering`
(and `TerrainMaterialDesc::weathering`), from 0 to 1. Models from files, block
maps, roads and terrain files have it at 1, but for what moves with a skeleton,
is seen through or has a shader of its own. A material made in code has 0. With it,
wet surfaces darken and turn glossy with `weather.wetness`, and snow
settles on upward faces with `weather.snow_cover` (in patches while thin),
both scaled by the map. It works with the built-in shader and after a
custom shader's `surface` (the terrain's too), so on models, instance
batches and terrain tiles alike. C and C++ set it in `PonkoMaterialDescEx`.

Under a roof, floors and walls stay dry and free of snow, so ground and walls
can share a material indoors and out. A roof is here what is solid with at
least half a metre of air under it. One box as the collider of a whole house or
a rock is none, and snow lies on what is seen inside it. The same 20 m around
each camera count: a room farther away is still snowy, seen through its door. A
`cover` of the game's own counts instead. A material shader reads it from
`ponko_open_sky(world, normal)` (1 outdoors, 0 under a roof) and
`ponko_weather_on(world, normal)`, the weather on that surface;
`ponko_weather_at(world)` is that for level ground.

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
use ponko::render::{MaterialDesc, Precipitation, PrecipitationMap};
// Snow in the west, none in the east, points 250 m apart.
let amounts: Vec<f32> = (0..16 * 16).map(|i| if i % 16 < 8 { 1.0 } else { 0.0 }).collect();
let front = PrecipitationMap::new(vec2(-2000.0, -2000.0), 250.0, 16, amounts);
ctx.scene3d.precipitation = Some(Precipitation::snow().with_map(front).with_ground(0.0));
// Ground that wets and whitens where it falls.
let ground = ctx.gfx.create_material(MaterialDesc::color(Color::rgb(0.4, 0.45, 0.3)).with_weathering(1.0));
# let _ = ground;
# }
```

The cost is one instanced draw per view of `ceil(intensity * count)` quads
(fewer from high up), placed, lit and fogged on the GPU, with no CPU work
per particle and no allocation per frame in the pass. Heavy rain or snow
took about 0.1 ms at 2560 × 1440 on an Apple M4 Max
([measured](#what-rain-and-snow-cost)). Point and spot lights don't
light the particles, and they are drawn over see-through surfaces instead
of being sorted among them. Native (C/C++) bindings don't have it yet.

## Details

Measurements, and what was tried and turned down. No game needs them.

### What the sky costs

What the shafts cost on the `light_shafts` example (mist over a lake and
a forest behind three panes of glass, temporal antialiasing on), as GPU
time per frame over the same frame without shafts, on an Apple M4 Max
(medians of five runs; `PONKO_BENCH=600 PONKO_BENCH_STEP=16.667 cargo run
--release --example light_shafts --features 3d` with `SHAFTS=material`,
`half`, `quarter` or `off`):

| Resolution  | `InMaterial` | `Half` | `Quarter` |
|-------------|--------------|--------|-----------|
| 1920 x 1080 | 5.7 ms       | 2.4 ms | 2.0 ms    |
| 3456 x 2234 | 19.4 ms      | 7.6 ms | 6.4 ms    |

The pass itself is 0.6 ms of that at 1080p (0.4 ms at a quarter); the rest
is the sky's own march and the surfaces' reads.

The clouds: at 1920x1080 on an Apple M4 Max (Metal), on an idle machine (2026-11-22,
revision `9235ea05`, load average 1.8 to 2.4; nine runs in three
invocations of `cloud_presets_gpu_time`, which agreed within 0.05 ms), the
kit added a median of 0.57 ms (`Flat`), 0.45 ms (`Low`), 0.90 ms
(`Medium`) and 3.96 ms (`High`) to a frame. Marching every pixel, as they
did before, `Low` takes 0.85 ms and `Medium` 1.81 ms: interleaving halves
both. In this scene `Flat` costs a little more than `Low`; it still has no
cloud passes and is the one that runs on WebGL2-class GPUs. On a busy machine (ten runs, before these)
the same presets had measured 0.64, 1.33, 1.43 and 3.96 ms.
`CloudQuality`'s documentation has the ranges.

### What rain and snow cost

At 2560 × 1440 on an
Apple M4 Max (Metal), the `precipitation` example's frame took about
0.1 ms more GPU time with heavy rain or heavy snow (intensity 1, weathered
ground included) than without, from close to the ground or from high up,
and about 0.15 ms more with a second view inset. Run it with
`PONKO_BENCH=400 KIND=rain INTENSITY=1 STILL=1 cargo run --release --example
precipitation --features 3d`; `SIZE` sets the window in logical pixels
(`SIZE=1280x720` on a 2× display is 2560 × 1440), and `HIGH=1`, `FRONT=1`
and `INSET=1` measure the other cases. 
