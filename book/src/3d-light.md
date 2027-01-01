# Light and shadows

> **Maturity: [tested](maturity.md).** Game: Shard Grove, played headless by
> `tests/shard_grove.rs`. Tests: `tests/lights.rs`, `tests/environment.rs`,
> `tests/reflection_probes.rs` and the light, shadow and reflection render
> tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in
> the list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

The sun and its shadows, lamps, and the light that comes from the sky and
from reflections. For light that bounces between surfaces see
[Global illumination and baking](3d-bake.md).

| To | Read |
|---|---|
| set the sun and its shadows | [Light and shadows](#light-and-shadows) |
| softer or sharper shadow edges | [Fixed-width shadow filters](#fixed-width-shadow-filters), [Contact-hardening shadows](#contact-hardening-shadows) |
| put a lamp in the room | [Point and spot lights](#point-and-spot-lights) |
| let lamps cast shadows | [Shadows from point and spot lights](#shadows-from-point-and-spot-lights) |
| reflect the sky or a room | [Sky IBL and local reflections](#sky-ibl-and-local-reflections) |

## Light and shadows

To begin with a sunny day, an evening or a night whose settings already fit
each other, use a [ready-made look](looks.md#ready-made-looks-and-your-own):
`ctx.show_look(Look::Evening, 0.0)`.

`ctx.scene3d.lighting` holds the sun, the strength of the sky's light, and
the shadows:

- `sun_direction`: which way sunlight travels. Straight down is noon;
  a low angle gives long shadows.
- `sun_color` and `sun_intensity`: the sun's color and brightness.
- `ambient_intensity`: how strong the soft light from the sky is. Where it
  comes from depends on the [sky](3d-sky.md#sky-and-fog): the default atmosphere works
  it out from the sun; a flat sky (`ctx.scene3d.sky.atmosphere = false`)
  takes it from three colors on `ctx.scene3d.sky`. Either is also what
  [sky IBL](#sky-ibl-and-local-reflections) lights surfaces with.
  The default, 1.5, is brighter than the sky itself, because a picture shows
  less of the difference between sun and shade than an eye sees outside. What
  reflects the sky never shows it brighter than it is.
- `ambient_saturation`: how much of the sky's color is in that light, from 0
  (grey) to 1 (as blue as a clear sky lights a real shadow, which looks navy
  in a picture). Default 0.4. The sky itself looks the same, and colors you
  chose (a flat sky, a sky shader, an environment map, `night_light`) are
  left alone.
- The colors of a flat sky, on `ctx.scene3d.sky`:
  - `sky_color` and `ground_color`: light from above and below.
  - `equator_color` (`None` by default): light from the horizon. With it the
    ambient goes from the ground color below, through this on the horizon,
    to the sky color above, so walls facing sideways get a color of their
    own (a three-color gradient, as other engines' "trilight" ambient).

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:trilight}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:trilight}}
```

</div>
</div>

- `shadows` and `shadow_distance`: the sun casts soft shadows up to that
  far from the camera (60 units by default), fading out at the edge.
- `shadow_cascades` (1 to 4, default 4): how many shadow maps share that
  distance. Each covers a stretch further out than the one before, so
  shadows stay sharp near the camera even when they reach hundreds of
  units; neighbouring cascades blend where they meet. Fewer are cheaper:
  each one draws its shadow casters again.
- `shadow_resolution` (256 to 4096, default 2048): the width of each
  cascade's shadow map. The maps take `4 × resolution² × cascades` bytes of
  GPU memory (64 MB by default). Change it while the game runs and the
  maps are made again at the new size.
- `shadow_splits` (default `None`): where the cascades end, as fractions
  of the shadow distance (`[0.05, 0.15, 0.3]` ends four cascades at 5 %,
  15 %, 30 % and 100 %); `None` (in C and C++ all three 0) mixes even and
  logarithmic spacing.
- `shadow_refresh` (1 to 8, default 2): how many frames the far half of
  the cascades keeps the box it is drawn in. Each far cascade is drawn into
  a box a little bigger than it needs (texels about 20% coarser) and the
  boxes take turns being fitted to the camera again, so while the camera
  moves inside them their shadow maps can be kept; a cascade whose box the
  camera leaves gets a new one at once, and every cascade does when the sun
  moves. 1 fits every cascade to the camera every frame, in a tight box, so
  a moving camera draws them all every frame.

  At any setting a shadow map (a cascade or a light's view) is kept only
  while it holds what drawing it again would draw: a still scene draws no
  shadow pass at all, and shadows never lag behind their casters. A map is
  drawn again on the frame something it holds changes: a model moving,
  appearing or going, a level-of-detail switch, an instance batch or
  instance cell where the map can see it (only the maps it reaches), a mesh,
  material or texture its casters use. Maps holding skinned or morphing
  models, crowds, meshes drawn from GPU buffers, or custom vertex functions reading
  the time or the camera are drawn every frame. The rules are in the API
  docs of `Lighting::shadow_refresh`.

  Exact shadows have a price where something moves or is animated in every
  far cascade (traffic, crowds, skinned walkers): those cascades are drawn
  every frame, and in the boxes they hold, which are a little bigger than
  a tight fit and so hold more casters. In the benchmark town (trees,
  moving vehicles and skinned walkers in every cascade) the sun's shadow
  passes cost more at `shadow_refresh` 2 and 4 than at 1.
- `shadow_lag` (default off): lets the far cascades fall behind their
  casters to draw fewer shadow passes. While a far cascade holds its box its
  map is kept whatever its casters do, so a far shadow can trail its moving
  caster by up to `shadow_refresh - 1` frames and catch up in a step; each
  far cascade is still drawn at least every `shadow_refresh` frames. The
  near cascades and point and spot lights stay exact, and a change to a
  mesh, material, shader or instance batch still redraws at once. In the
  benchmark town it takes the sun's shadow passes from 0.30 to 0.16 ms of
  GPU time a frame at `shadow_refresh` 2, and to 0.09 ms at 4, on an Apple
  M4 Max (`crates/ponko_bench/SHADOW_LAG.md` has the measurements).
  Here is what the lag looks like: exact shadows, the lagging ones on the
  same frame, and the pixels that differ. A post in the far cascade moves
  sideways every frame (`shadow_refresh` 4); its lagging shadow is still
  where the post stood a few frames ago (an offscreen capture by the test
  `lagging_far_cascades_trail_moving_casters_by_at_most_the_refresh`, with
  `PONKO_RENDER_TEST_IMAGES=1`):

  ![Exact and lagging far shadows of a moving post, and their difference](images/shadow-lag.png)
- `shadow_sun_step` (radians, default 0): how far the sun may turn before
  its shadows follow. Snapping to texels hides camera moves, not a turning
  sun: in a day and night cycle every shadow edge would re-rasterize and
  shimmer each frame, and no far cascade could be kept. With a step (0.01
  to 0.03 suits a day cycle) the cascades are drawn from a held direction
  that jumps to the true one only once the sun has turned more than the
  step from it, so shadows stay still (and cached) in between and move in
  small steps. Lighting keeps the exact direction. A sun wobbling across
  the boundary never flips back, because after a jump it must turn a whole
  step again; changing the step or turning shadows off starts the hold
  over. From C and C++ it is `shadow_sun_step` of `PonkoLightingEx`.
- `shadow_strength` (0 to 1, default 1): how dark the sun's shadows are,
  as the share of the sun's light a shadow takes away. At 1 no sunlight
  reaches a point in shadow, which then shows only the sky's ambient
  light; at 0.8 a fifth of the sunlight still does, so a surface in
  shadow keeps some of its shape from the sun's direction (a stylised
  look, or a scene whose ambient light is too weak for its shadows). It
  costs nothing. The sky kit's cloud shadows are apart from it, and point
  and spot light shadows ignore it. From C and C++ it is
  `shadow_strength` of `PonkoLightingEx` version 2.
- `shadow_filter` (`ShadowFilter::Sharp`, `Soft`, `Softest`, the default,
  `Tent5`, `Tent7` or `ContactHardening`): how soft the sun's
  shadow edges are. Each lit pixel looks the shadow up once (`Sharp`: a
  smooth 2×2 texel edge), four times (`Soft`: 3×3), nine times (`Softest`:
  4×4, or `Tent5`: a 5×5 tent) or 16 times (`Tent7`: a 7×7 tent). On a
  large, high-resolution screen the lookups are a good part of drawing every
  lit pixel, so `Sharp` or `Soft` is a cheap win on weaker GPUs. See
  [fixed-width shadow filters](#fixed-width-shadow-filters) for how wide
  each edge is. `ContactHardening` makes edges as the sun does: see
  [contact-hardening shadows](#contact-hardening-shadows).

The shadow maps follow the camera and move in whole texels, so shadow
edges stay still while the camera moves.

A shadow map (a cascade, or a point or spot light's view) that would be
drawn exactly as it was last time is kept instead: nothing it covers moved,
appeared or went, and its light, its box and the shadow settings stayed the
same. A still scene with a still camera draws no shadow casters at all, and
a moving model redraws only the maps that see it. Shadows look the same
either way. Maps that see skinned or morphing models, buffer-driven meshes,
or materials whose shader moves vertices itself (or cuts out pixels with its
own `surface`) are drawn every frame, as their shadows can change without
anything the engine sees changing.

Only casters whose shadow can land on something the camera sees (out to
`shadow_distance`) go into the cascades: a tree behind the camera with
the sun in front of it is skipped. Casters smaller than one of a
cascade's texels are left out of it too, so pebbles cast in the near
cascades and not in the far ones, where their shadow wouldn't show.

Every model casts a shadow, and each one costs as much in the shadow maps
as on screen. For small things that crowd the ground, such as grass and
pebbles, turn it off per mesh with `ctx.gfx.set_mesh_shadows(mesh, false)`:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:mesh_shadows}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:mesh_shadows}}
```

</div>
</div>

Per entity, a `ShadowMesh` picks what goes into the shadow maps instead of
the model: a simplified copy or a billboard for a detailed model far away
(a shadow there covers a few texels, so a tenth of the triangles casts the
same one), or `ShadowMesh(None)` for no shadow at all. An entity with a
`ShadowMesh` and no `Model` casts only a shadow: one simple stand-in for
the shadows of many small pieces, such as a fence, that cast none
themselves. On a `TerrainTile`, `ShadowMesh(None)` turns the ground's own
shadow off. Scene files write it as `"ShadowMesh": { "mesh": "file.glb" }`
or `{ "mesh": null }`.

The other way round, `ShadowOnly` keeps a model out of every camera while
its shadow still falls: the body of a first-person character, whose camera
sits inside its head, still casts a whole shadow on the ground. It works on
plain and skinned models. Editor picking still selects a shadow-only model,
so it can be found and edited. Scene files write it as `"ShadowOnly": null`;
from C and C++ it's `ponko_world_set_shadow_only` and
`world.set_shadow_only(e, true)`.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:shadow_mesh}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shadow_mesh}}
```

</div>
</div>

Shadows are often where a big 3D scene's GPU time goes: every caster is
drawn once per shadow cascade it falls in, also when it's behind the
camera. The [profiling tools](performance.md#profiling-a-frame) count the
triangles drawn into the shadow maps separately from the camera's.

### Fixed-width shadow filters

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Every filter but `ContactHardening` blurs each shadow edge by the same
number of shadow map texels, so an edge is as wide in the world as a texel
of the cascade it falls in, times the filter's width. How wide, from 10 %
to 90 % of the way from lit to shadow, across a straight edge:

| Filter | Lookups | Kernel (texels across) | Edge width (texels) | Moves out along the normal (texels) |
|---|---|---|---|---|
| `Sharp` | 1 | bilinear, 2 | 0.8 | 1.5 |
| `Soft` | 4 | 4 bilinear half a texel apart, 3 | 1.6 | 1.5 |
| `Softest` | 9 | 9 bilinear a texel apart, 4 | 2.4 | 1.5 |
| `Tent5` | 9 | tent of radius 2.5, 5 (6 touched) | 2.8 | 2.5 |
| `Tent7` | 16 | tent of radius 3.5, 7 (8 touched) | 3.9 | 3.5 |

The tents weigh each texel by the tent's area over it: the 5×5 and 7×7
tents other engines call their medium and high soft shadow quality (a game
ported from one keeps its edges; `Soft` is close to their low one). Each
pair of neighboring texels is one bilinear lookup, placed between them so
the hardware's blend gives their two weights' ratio, so a 5×5 tent takes 9
lookups and a 7×7 one 16. A wider kernel compares the shadow map further
from the point, where a surface sloped to the sun is nearer or further than
at the point, so the tents move the lookup out along the surface's normal
by their radius instead of 1.5 texels, as those engines do, against acne.
`Sharp`, `Soft` and `Softest` keep their 1.5. The tents draw the same on
the GL backend (WebGL2): they use only the comparing lookups it has.

```rust
# use ponko::prelude::*;
# use ponko::render::ShadowFilter;
# fn f(ctx: &mut Ctx) {
// The softest fixed-width edges: a 7x7 tent, 16 lookups per lit pixel.
ctx.scene3d.lighting.shadow_filter = ShadowFilter::Tent7;
# }
```

From C and C++ the filters are `shadow_filter` in `PonkoLighting` and
`graphics_quality`: `PONKO_SHADOW_FILTER_SHARP` (1) to
`PONKO_SHADOW_FILTER_CONTACT_HARDENING` (4), `PONKO_SHADOW_FILTER_TENT5`
(5) and `PONKO_SHADOW_FILTER_TENT7` (6); in C++ `ponko::shadow_filter_tent5`
and so on.

A tent costs a tenth to a third of a millisecond more than `Softest` at
1920×1080 on an Apple M4 Max ([measured](#what-the-shadow-filters-cost)). No
preset turns one on.

### Contact-hardening shadows

A real shadow is sharp where it touches what casts it and blurs the
further it falls: the sun is a disc, not a point, so the further a shadow
is from its caster, the wider the band from which part of the sun shows.
The fixed filters blur every edge alike. `ShadowFilter::ContactHardening`
(often called PCSS) draws the real thing: the foot of a pole has a crisp
shadow, its tip a soft one.

```rust
# use ponko::prelude::*;
# use ponko::render::ShadowFilter;
# fn f(ctx: &mut Ctx) {
let lighting = &mut ctx.scene3d.lighting;
lighting.shadow_filter = ShadowFilter::ContactHardening;
// How large the sun is for shadows, in degrees across: the real sun's
// 0.53 by default; larger makes softer shadows.
lighting.shadow_sun_size_degrees = 1.0;
# }
```

- `shadow_sun_size_degrees` (degrees, 0 to 10, default 0.53): a shadow's edge
  widens by `2 × tan(shadow_sun_size_degrees / 2)` per unit of distance from its
  caster, about 0.009 per unit for the real sun. It is apart from
  `Sky::sun_size_degrees`, the disc drawn in the sky, which games usually make
  larger than the real sun so it reads on a screen.
- The width is in world units, so an edge is as wide on both sides of the
  border between two cascades: no step where they meet. It is never
  narrower than `Softest`'s edge in a cascade (texels further out are
  bigger), and grows up to what a caster a quarter of `shadow_distance`
  away gives.
- Each lit pixel first looks for what casts its shadow (16 reads around
  it), then blurs across the width that distance gives (16 lookups).
  Pixels with nothing near enough to cast a shadow stop after the first 16,
  and so do pixels with casters all around. That is
  about 0.3 ms at 1920×1080 on an Apple M4 Max, and 1.1 ms where the sun
  lights most of a 2560×1440 picture
  ([measured](#what-the-shadow-filters-cost)).
- The lookups turn by a different angle at each pixel. With temporal
  antialiasing on they also turn every frame, and the antialiasing averages
  the pattern away; without it, the pattern stays still (a fine, steady
  dither in wide edges), so a still picture doesn't crawl.
- It follows everything the other filters do: cut-out casters (their
  holes let light through), the held sun direction of `shadow_sun_step`,
  far cascades kept from earlier frames.
- Of the [presets](3d-quality.md#graphics-quality) only Ultra uses it: with the real
  sun's size it is hard to tell from `Softest` in most scenes. It shows
  under a larger `shadow_sun_size_degrees` and long, low shadows.
  `fit_quality_to` turns it back to `Softest` on WebGL2: the GL backend's
  shading language can't read a shadow map's depths, so it draws
  `Softest` there anyway.
- From C and C++ it is `shadow_filter` 4 in `PonkoLighting` and
  `graphics_quality`. `PonkoLighting`'s layout is fixed, so
  `shadow_sun_size_degrees` (and `shadow_sun_step`) live in its versioned form,
  `PonkoLightingEx`: read it with `ponko_ctx_lighting_ex`, change it, give it
  back with `ponko_ctx_set_lighting_ex` (C++: `ctx.lighting_ex()` and
  `ctx.set_lighting(l)`). See [Settings that can grow](c-cpp.md#settings-that-can-grow).

## Point and spot lights

Attach a `d3::PointLight` or `d3::SpotLight` to an entity with a `d3::Transform`.
Point lights shine in every direction; spots aim along the transform's local
**−Z** (`forward()`). Transform scale never changes their range. Color is sRGB
(alpha ignored); intensity is linear radiant intensity. Cone angles are **half
angles in radians**, with `0 <= inner_angle <= outer_angle < pi/2`.

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
# fn lamps(ctx: &mut Ctx) {
ctx.world.spawn((ponko::d3::Transform::at(vec3(0.0, 3.0, 0.0)),
    ponko::d3::PointLight { color: Color::rgb(1.0, 0.3, 0.1), intensity: 30.0, range: 12.0,
                   ..Default::default() }));
let aim = ponko::d3::Transform::at(vec3(4.0, 3.0, 0.0)).looking_at(Vec3::ZERO);
ctx.world.spawn((aim,
    ponko::d3::SpotLight { intensity: 60.0, range: 20.0, inner_angle: 0.2,
                  outer_angle: 0.5, shadows: true, ..Default::default() }));
# }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:punctual_lights}}
```

</div>

Both types use the sun's Cook–Torrance GGX diffuse/specular model.
Distance attenuation is `max(1 - (distance/range)^4, 0)^2 / max(distance^2, 1)`:
finite near the source, smoothly zero at the range. Spots also smoothstep from
the inner cone to the outer cone; equal angles give a hard edge.
Nonfinite or nonpositive intensity/range and invalid cone angles disable a light.

The CPU culls lights conservatively and bins them into 16×9 screen tiles with
24 logarithmic depth slices, independently for each camera (including target
and reflection cameras). Pixels loop over their cluster's list, with no fixed
per-cluster cap or silent overflow. CPU lists and GPU textures retain capacity
and grow only at new high-water marks. Allocation-free steady state refers to
the engine's light collection and packing; the GPU driver's upload machinery
is outside that guarantee. Packed textures also work on WebGL2. Adapter texture
limits bound the maximum number of visible lights and cluster references;
exceeding them reports an explicit capacity error.

### Shadows from point and spot lights

Set `shadows: true` on a light (the spot light above has it) to have
models block it. A spot light takes one shadow view, looking down its cone,
and a point light six, one per cube face. Of the shadowed lights whose
range reaches into view, those nearest the camera get theirs first, up to
`light_shadow_views` views a frame (12 by default, at most
`d3::PointLight::MAX_SHADOW_VIEWS`, 24); any left over shine unshadowed. A
light behind the camera takes none from the ones you see, and when a nearer
light comes into view, the shadow it takes over fades out and its own fades in,
a quarter of a second each. With global illumination on, lights that only its
probes see get the views that are left. So keep shadows for the lights that
need them: a desk lamp, headlights, a torch, a muzzle flash.

Every view is a square tile of one depth atlas, packed again each frame,
so many small far lights fit beside a few large near ones. A light's tiles
are as wide as it looks big: one whose reach fills the view (or that the
camera stands in) gets `light_shadow_resolution` texels (default
`d3::PointLight::SHADOW_SIZE`, 1024), one twice as far away half that, down to 64.
Set a light's `shadow_resolution` to pick its size yourself (64 to 2048).
Sizes are powers of two; when the views don't all fit the atlas, the
largest shrink first, and only if even the smallest don't fit are the
farthest lights left unshadowed.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:light_shadow_atlas}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:light_shadow_atlas}}
```

</div>
</div>

Light shadows use the same caster meshes as the sun (`ShadowMesh`, mesh
shadows off), are filtered over 3×3 texels (kept inside each light's tile,
so they never pick up a neighbor's), and are pushed a little off the
surface against shadow acne, like the sun's. `Lighting::shadows` off turns
them off too. Only the main camera sees them: target and reflection
cameras get the light unshadowed. The atlas is made the first time a light
casts shadows.

Point and spot lights don't have the sun's
[contact-hardening](#contact-hardening-shadows) edges and keep the 3×3 filter:
every lamp that reaches a pixel would pay for them again
([tried](#contact-hardening-for-lamps-tried-not-shipped)). A
light's shadow edge is 3 texels of its tile wide: a smaller tile (a
farther light, or a lower `shadow_resolution`) gives a softer edge.

`light_shadow_atlas` (1024 to 8192, a power of two, default
`d3::PointLight::SHADOW_ATLAS_SIZE`, 4096) is the atlas's width and height: it takes
`4 × size²` bytes (64 MB by default) and holds sixteen 1024² views, or 256
of 256². A budget of 0 views turns point and spot light shadows off and
frees it; a new atlas size makes it again.

Try `cargo run --release --features 3d --example lights` (`LIGHTS=1000`).
The scene has colored points and spots, with shadows and bloom disabled.
A windowless release benchmark of 0, 100 and 1,000 lights is available with
`cargo test --release --features gpu-tests --lib offscreen_light_benchmark -- --ignored --nocapture`.
It reports `ctx.perf.render_stats()` CPU and GPU milliseconds after warmup at 1280×720.

### A window, a screen, a strip light

Such a light has a size: it is soft, its highlights are shaped like it, and
its shadows widen with distance. The engine has points, spots and the sun, and
no light with a size: its shadows would cost too much in every frame
([measured](#area-lights-measured-not-shipped)). How to get their look:

- **Windows and fixed panels in a static room: bake them.** Give the
  window or panel an `emissive` material (brighter than 1 to glow: glTF's
  `KHR_materials_emissive_strength` does that) and [bake the
  lighting](3d-bake.md#baked-lighting). The baker's rays treat a glowing surface as
  a light of its exact shape and size: soft light, soft shadows that
  widen with distance, from every glowing surface, at no cost per pixel
  while the game runs. Moving models take that light from the probe volume.
- **Changing light (a screen, a light switched on and off, daylight
  through a window): emissive plus a lamp.** Keep the emissive surface for
  what the eye sees, and put a spot light a little in front of its middle
  (so the panel's own mesh doesn't shadow it), aimed out of it, with an
  outer angle wide enough to cover what the panel lights (up to about
  80 degrees, `outer_angle` 1.4) and a soft cone (`inner_angle` well below
  `outer_angle`). For a strip light, a row of two or three point lights
  along it. Turn on `shadows` for the one nearest the camera if things
  should block it.
- **Bounced light from glowing surfaces: global illumination.** With
  [global illumination](3d-bake.md#global-illumination) on, the probes see glowing
  surfaces as they see everything else, so a bright screen tints the room
  around it (coarsely: one probe every `spacing` units).
- **Highlights:** a lamp gives a round highlight on glossy surfaces where a
  panel would give a long one. A rougher floor hides the difference; a
  [screen-space reflection](3d-picture.md#screen-space-reflections) or a reflection
  probe shows the emissive panel's real shape in shiny surfaces.

## Sky IBL and local reflections

Ambient light uses diffuse irradiance and a GGX-prefiltered environment with
roughness levels and a split-sum BRDF lookup. The diffuse part comes from
order-2 spherical harmonics of the environment (nine coefficients, projected on
the GPU from every texel of the cube), so it is smooth, with no sampling noise,
and looked up from a small cube like before. The procedural sky is baked when
its lighting or camera altitude changes. Without an atmosphere, the existing
sky and ground colors supply the environment. `ambient_intensity` scales the
light from the sky and `ambient_saturation` says how much of its color that
light keeps; reflections show the sky as it is, and direct sun lighting is
unchanged. Smooth and metallic
surfaces now show the sky in their reflections instead of a flat tint, and
rough ones are lit by the sky's direction and color, not just up and down.

Set `ctx.scene3d.environment` to use a linear HDR environment across the
scene. The renderer uses the same diffuse irradiance and GGX filter for
these images. `ambient_intensity` scales their light on surfaces (and
below 1 their reflections); their colors stay as they are. Local probes
still blend in as you enter their volumes, and screen-space reflections
still replace the environment where the traced ray hits. The visible sky
and fog remain controlled by `Sky`. Setting `environment` back to `None`
returns ambient lighting to the sky.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) -> Result<(), Error> {
ctx.scene3d.environment = Some(ctx.gfx.load_environment("studio.hdr"));
# Ok(()) }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:environment_map}}
```

</div>
</div>

A panorama is 2:1 (+Y at the top, +X at the center).
`load_environment_cube` takes six square images in +X, -X, +Y, -Y, +Z, -Z
order. HDR and EXR files hold linear light
and are the best source. PNG, JPEG and the other 8-bit formats work too, also
in a packaged game: their colors are read as sRGB, as in any picture, and are
never brighter than 1, so the sun and lamps in them light the scene weakly
and leave no strong highlights. A scene can also use the generated
`EnvironmentMap::studio()`. Maps are resampled to 128² per face and
filtered on the first drawn frame after changing the map or its intensity.
The filters use render passes and work with the WebGL2 limits. In C and C++
the loaders set the scene's environment directly (`ponko_ctx_load_environment`,
`ponko_ctx_load_environment_cube`, `ponko_ctx_set_studio_environment`,
`ponko_ctx_clear_environment`, `ponko_ctx_has_environment`; `ctx::load_environment`
and friends), so there is no map to free; a failed load keeps the old one.

A reflection probe captures six 128² linear HDR views only when requested.
Place its entity inside a room, then request a bake after creating the room.
The capture includes opaque geometry, emissive materials, sky and existing
lights; transparent objects are omitted, and where nothing is drawn the sky
shows. Captures use sky IBL to avoid recursive local reflections. Moving a probe
or changing the scene requires another bake. A bake asked for while the window
is hidden happens on the next frame that is drawn.

<div class="lang-pair">

```rust
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) -> Result<(), ponko::prelude::Error> {
let volume = ponko::d3::ReflectionProbe {
    size: vec3(12.0, 4.0, 8.0),
    ..Default::default()
};
let probe = ctx.world.spawn((ponko::d3::Transform::at(vec3(0.0, 2.0, 0.0)), volume));
ctx.gfx.bake_reflection_probe(&mut ctx.world, probe)?;
// To use a file instead: ctx.gfx.try_load_reflection_probe(&mut ctx.world, probe, "room.hdr")?;
# Ok(()) }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:reflection_probes}}
```

</div>

`d3::ReflectionProbe` defaults to a 10-unit axis-aligned box, a 1-unit fade
inside its boundary, intensity 1 and box projection enabled. Transform scale
and rotation do not change the box. Box projection intersects the reflection
ray with its walls before sampling; disable it for distant environments.
Where volumes overlap, the two smallest that reach a pixel are used: a room
inside a bigger one wins in its interior, and fades into the bigger one (or the
sky) across its `blend_distance`. Sky lighting fills any remaining weight;
outside all volumes, only the sky contributes.
Unbaked probes have no influence. `content` is context-owned: leave it zero
until baking or loading assigns it. A saved world keeps that a probe was baked,
not its picture: after loading it is captured again.

Four probes can have an environment at a time. Repeated bakes reuse the same
slot, and a despawned probe gives its slot back. Baking a fifth is an error,
unless one of the four [captures by itself](#probes-that-refresh-by-themselves):
that one makes room. A probe can instead
load a linear HDR or EXR 2:1 equirectangular image (+Y at the top, +X at the
center). Loading and runtime capture use the same prefilter. Images must have
finite radiance; negative values clamp to zero and values above 65504 clamp to
the half-float range.

The renderer stores cube faces and roughness levels in a 2D RGBA16F atlas,
using the existing sky binding. No extra sampled-texture binding, compute pass
or cube array is required: the same render-pass path supports WebGL2. The atlas
uses 12 MiB, the scratch cube 0.75 MiB, and each allocated capture's six targets
0.75 MiB (plus retained multisample/depth target-camera resources). The BRDF
lookup is generated once per renderer. Baking costs six scene views plus
64-sample diffuse/specular filtering; it is synchronous GPU work on the next
rendered frame, so request bakes during loading or at infrequent scene changes.

### Probes that refresh by themselves

With a changing time of day or weather, a baked probe goes stale. Add a
`d3::ReflectionRefresh` to the probe's entity and the engine captures it again
by itself, when its `when` says:

| `ProbeRefresh` | Captures again |
|---|---|
| `Never` | never: the probe keeps what was baked or loaded |
| `OnDemand` (the default) | once when the probe has no content, then on each `ctx.gfx.refresh_reflection_probe` |
| `Every(seconds)` | that long after the previous capture started |
| `LightingChanged(threshold)` | when the sun's direction or color, the sky's colors, haze or ambient intensity changed by more than that share since the previous capture (0.02 is about a degree of sun) |

```rust
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {
use ponko::d3::{ProbeRefresh, ReflectionProbe, ReflectionRefresh, Transform};
ctx.world.spawn((
    Transform::at(vec3(0.0, 2.0, 0.0)),
    ReflectionProbe { size: vec3(12.0, 4.0, 8.0), ..Default::default() },
    ReflectionRefresh {
        when: ProbeRefresh::LightingChanged(0.02),
        blend_seconds: 0.5,
    },
));
# }
```

`examples/reflection_refresh.rs` runs a day in a minute over a courtyard of
mirror balls with such a probe (Space turns the refresh off and on, to see the
stale capture a probe baked once would keep).

A refreshing probe needs no bake: it gets its slot on the first frame drawn and
starts from the sky's environment. A level can have more of them than the four
slots: the ones nearest to the camera have them, and as the camera moves on, a
far one fades out within half a second and a near one fades in. A refresh never stalls a frame. It is
spread over `ReflectionRefresh::REFRESH_STEPS` (14) frames, and each frame
does at most one step for all probes together: render one 128² face of the
cube, filter one face's roughness levels, project the spherical harmonics, or
make the diffuse light from them. The steps work on a copy of the probe's maps
that nothing shows yet; then the probe blends from its old capture to the new
one over `blend_seconds`, easing in and out, so a sky that changes at once
never pops in the reflections. A refresh asked for while another one runs
waits its turn; a new capture of the same probe renders its faces while the
previous blend finishes and filters them after it.

That one step is the refresh's budget per frame. On an Apple M4 Max (Metal,
128² output, 400 cubes in the scene), each step added at most 0.7 ms to the
frame (median over 20 refreshes, three runs on a busy machine; a blend frame
alone about 0.06 ms); the capture step grows with the scene, like any 128²
camera. The offscreen test `probe_refresh_cost` (ignored by default) prints
these times. The timed passes show as `probe refresh` in the GPU profiler,
next to `target cameras` for the captured face. The reflection trails the sky
by about the refresh's frames plus the blend: in the day-to-dusk test
(`a_day_night_cycle_keeps_a_refreshing_probe_matching_one_baked_every_frame`,
a whole day in under three minutes at 30 frames a second), a refreshing probe
stays within a quarter of the sky's change of one baked every frame and
changes by under 4 levels of 255 between frames.

Each refreshing probe keeps its own copy of its maps and cube (2.5 MiB,
counted under `probes` in the GPU memory report). `bake_reflection_probe` and
loading a file still replace a probe's content at once and cancel its refresh.
`ReflectionRefresh` and `refresh_reflection_probe` have no C or C++ binding
yet: native games bake again with `ponko_ctx_bake_reflection_probe`.

## Details

Measurements, and what was tried and turned down. No game needs them.

### What the shadow filters cost

What the tents cost, measured on the rendering benchmark's town scene
(`game-like`, see `crates/ponko_bench/RENDER_SCENES.md`;
`PONKO_RENDER_SHADOW_FILTER` picks the filter, 5 and 6 the tents) at
1920×1080 with 4× multisampling on an Apple M4 Max, as the opaque pass's
GPU time (the pass that looks the sun's shadow up), 11 runs of 600 frames
per filter, the filters taking turns. The GPU was shared with other work,
so the runs spread widely; the median of each run's median and of each
run's fastest frame:

| Preset | `Softest` | `Tent5` | `Tent7` |
|---|---|---|---|
| High, median | 0.95 ms | 1.14 ms (+0.18) | 1.15 ms (+0.20) |
| High, fastest frame | 0.51 ms | 0.58 ms (+0.06) | 0.61 ms (+0.10) |
| Ultra, median | 0.91 ms | 1.07 ms (+0.15) | 1.23 ms (+0.31) |
| Ultra, fastest frame | 0.55 ms | 0.61 ms (+0.06) | 0.69 ms (+0.14) |

Contact hardening: measured on
the rendering benchmark's town scene (`game-like`, see
`crates/ponko_bench/RENDER_SCENES.md`; `PONKO_RENDER_SHADOW_FILTER`
picks the filter) at 1920×1080 with 4× multisampling on an Apple M4 Max,
as the opaque pass's median GPU time over three alternating runs:

| Preset | `Softest` | `ContactHardening` | Difference |
|---|---|---|---|
| High | 1.02 ms | 1.31 ms | +0.29 ms |
| Ultra | 0.92 ms | 1.18 ms | +0.26 ms |

That is about 5% of the frame's GPU time (5 to 6.5 ms). Where the sun
lights most of the screen it is more: 1.1 ms of a 5.4 ms frame in the
`meadow` example at 2560×1440.

### Contact hardening for lamps: tried, not shipped

Point and spot lights don't have the sun's
[contact-hardening](#contact-hardening-shadows) edges, and keep the 3×3
filter. A spike tried it: 16 reads to find the casters and 16 lookups
across the edge, in place of the 9, kept inside each light's tile, for
lights 0.05 units in radius. On the rendering benchmark's `shadow-heavy`
scene (3 point and 6 spot lights, all shadowed, over most of the screen;
see `crates/ponko_bench/RENDER_SCENES.md`), at 1920×1080 with 4×
multisampling on the High preset on an Apple M4 Max, it raised the opaque
pass's median GPU time from 2.65–3.06 ms to 4.12–4.68 ms (three runs of
each, alternated, on a machine busy with other builds). In `game-like`,
where 6 shadowed spot lights cover little of the screen, the difference
was within the noise (0.70–0.75 ms against 0.69–0.73 ms). The sun's costs
0.3 ms because each pixel looks it up once; every shadowed light that
reaches a pixel pays its 32 reads again, so the cost grows with how many
overlap. It would also need a size for every light (lights are points),
and a far light's tile can be 64 texels wide, too few for a wide edge. 

### Area lights: measured, not shipped

Lights are points, spots and the sun. A window, a screen or a strip light
has a size: its light is soft, its highlights are shaped like it, and its
shadows widen with distance. Rectangle and tube lights were measured for
the clustered path and turned down for now. [How to get their look without
them](#a-window-a-screen-a-strip-light).

The comparison is an offscreen test (`src/render/area_lights_render_test.rs`,
shaders in `area_lights_eval.wgsl`): a full-screen pass shades a bumpy
surface (roughness 0.25 to 0.9) with every light in a records texture laid
out like the engine's, as a pixel shades every light of its froxel. The
methods: the engine's point light; a rectangle with linearly transformed
cosines (LTC: Heitz et al. 2016, the horizon as Hill and Heitz 2017; two
lookups in 64x64 half-float tables, four edge integrals for diffuse and
four for specular); a rectangle with a representative point (Drobot 2014:
diffuse from the exact form factor, specular from the rectangle's point
nearest the reflected ray); a tube with a representative point (Karis
2013). GPU time at 1920x1080, every pixel within reach of every light, on
an Apple M4 Max (Metal), median of about 45 frames, three runs on an idle
machine on 2026-11-22 (1-minute load 2.0 to 2.1; the runs agreed within
0.001 ms; an earlier pair of runs on a machine with load average about 70
gave up to 15 % more)
(`area_light_gpu_cost_benchmark`, an ignored test: run it with
`cargo test -p ponko --lib --features gpu-tests area_light_gpu_cost_benchmark -- --ignored --nocapture`):

| Light | 8 lights a pixel | 32 lights a pixel | Each light, full screen | Against a point light |
|---|---|---|---|---|
| Point (the engine's) | 0.31 ms | 1.14 ms | 0.035 ms | 1x |
| Tube, representative point | 0.54 ms | 2.08 ms | 0.064 ms | 1.8x |
| Rectangle, representative point | 0.87 ms | 3.39 ms | 0.105 ms | 3.0x |
| Rectangle, LTC | 1.46 ms | 5.77 ms | 0.180 ms | 5.2x |

How close each comes to the light's real shading, against a reference
that samples the light's surface on a 64x64 grid (mean error of the
luminance, relative to the mean; share of pixels more than 10 % off), at
roughness 0.3, 0.6 and 0.9:

| Light | Diffuse only | Diffuse and specular |
|---|---|---|
| Rectangle, representative point | exact (within the reference's noise) | 4.5 to 4.7 %; 0 to 2 % of pixels |
| Rectangle, LTC | 2 % bright: the analytic horizon fit | not measured: the test's tables hold the identity, not a fitted GGX |
| Tube, representative point | 22 %: 6 % bright beside its middle, 2.2x off its ends (it ignores that a tube seen along its axis is narrower) | 27 %; 87 % of pixels |

The diffuse comparisons are tests that run with the rest
(`rectangle_light_diffuse_matches_the_sampled_reference`,
`tube_light_diffuse_is_close_beside_the_tube_and_bright_off_its_ends`).
All methods run on WebGL2: the lights are read from a float texture with
`textureLoad`, like the engine's point lights, and LTC's tables are
filterable half-float textures; the test draws the same picture on a
device opened with WebGL2's limits
(`area_light_shaders_draw_the_same_with_webgl2_limits`). Shipping LTC
would also need the fitted tables (two 64x64 tables, 64 KB) made and
checked against a GGX reference.

The shading alone would be affordable: a rectangle costs three and a half
point lights. Shadows are what isn't. A shadow that widens with distance,
as an area light's does, needs what the sun's contact-hardening filter
does for every pixel the light reaches: 16 reads to find the caster and
16 lookups to blur, which costs 0.26 to 0.29 ms at 1920x1080 for the sun
alone (see [Contact-hardening shadows](#contact-hardening-shadows)), and
each area light would also need its own shadow views in the atlas (a
one-sided rectangle up to five cube faces, a tube six). WebGL2 can't do it
at all: its shading language can't read a shadow map's depths. Without
it, an area light shadows like a point at its centre (a hard edge beside
a soft light, the look it is meant to replace) or not at all, and an
unshadowed light the size of a window lights everything in its reach,
through walls. So there is no rectangle or tube light yet, and nothing for
the C and C++ bindings to cover.
