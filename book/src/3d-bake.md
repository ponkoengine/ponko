# Global illumination and baking

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/three.rs`,
> `tests/level_bake.rs` and the global illumination and baked light render
> tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in
> the list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

Light that bounces: a red wall that tints the floor beside it, a room that is
lit through its window. Either worked out while the game runs, for worlds and
suns that move, or once ahead of time, for levels that stand still and for
weak machines.

| To | Read |
|---|---|
| bounced light that follows the sun | [Global illumination](#global-illumination) |
| bounced light that costs next to nothing | [Baked lighting](#baked-lighting) |
| bake a level with one command | [Bake a level](#bake-a-level) |
| bake a world made in code | [Bake from code](#bake-from-code) |

## Global illumination

`ctx.scene3d.lighting.gi` is bounced light: sunlight, sky light and lamp
light that hits a surface and lights others from there. A red wall in the
sun tints the floor beside it red, a room lit through a window is lit all
over, and a closed room goes dark instead of taking the sky's ambient
light, all following the sun through a day and night. It is on from the
High preset up, which is what a game starts with, and off in the lighter
ones.

Real rooms are dark next to the street outside: with one window, the floor
deep inside gets about a hundredth of the light in the shade outdoors, which looks
black at an exposure set for the street. Put lamps in, or let the eye adapt
with [auto exposure](3d-picture.md#auto-exposure). For a cellar that is
never black, `gi.sky_indoors` leaves a part of the sky's light in rooms it
can't reach, the least light there is anywhere: 0 is none, 1 is all of it, as
in the [ready look](looks.md) for indoors. `gi.enabled = false` turns bounced
light off, and the sky's light is everywhere, as on the lighter presets.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:gi}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:gi}}
```

</div>
</div>

How it works: a grid of light probes moves with the camera, `extent`
across, one every `spacing` world units (the default 32 x 16 x 32 at 2
units is 17 x 9 x 17 probes). Each frame `probes_per_frame` of them look
around: each draws six small (16x16) views of what is near it, lit as
usual (the sun, point and spot lights, each with its shadows, and the sky) and with
the probes' own light as the ambient light, so light bounces once more
each time a probe looks again. The views never take the sky's ambient
light: there a probe that hasn't looked around yet counts as dark, and
past the grid's edges the outermost probes' light carries on. Light gets
into the probes only from what they see, so a closed room stays dark and
one lit through a window gets only the light that comes in through it. Each probe keeps how much light reaches it
from every direction, and how far away the surfaces around it are. A
surface then takes its ambient light from the eight probes around it,
each counted only as far as it can see the surface (from those
distances), which keeps light from leaking through walls. The probes
that look first are the new ones, nearest first (the grid moves a whole
spacing at a time, and keeps the probes that are still inside it), then
the ones that looked longest ago, nearer ones sooner.

Inside the grid the bounced light replaces the sky and ground ambient
light (and reflection probes' diffuse light). Past its edges a second,
coarser grid carries the light on, as far as `reach` from the camera along
the ground (48 units by default): its probes stand three times as far apart
(6 units), and take one frame in six, so what you see of a building across
the street is dark inside too, and the light doesn't change 16 units from the
camera. Past that grid it fades back to the ambient light over one of its
spacings. `reach: 0.0` leaves the second grid out. Where it is darker than the sky's light would
be (indoors), reflections of the sky darken with it.

What to expect:

- **Cost.** Per frame: one more pass over the world to find what is near
  the grid, a 1024² shadow map of that (every fourth frame, and whenever the
  grid moves), `probes_per_frame` times six small
  views, a compute pass, and eight probe lookups in every lit pixel. In a
  town of 900 buildings at 1920x1080 on an Apple M4 Max the probes take
  1.1 to 1.3 ms of GPU time a frame and their lookups 1.4 to 1.8 ms
  ([measured](#what-global-illumination-costs)). The High and Ultra
  presets turn it on. Memory: about 2.5 kB per
  probe (13 MB for the two default grids) and 10 MB for the views and their
  two shadow maps.
- **Detailed worlds.** The probes' views leave out models smaller than one of
  their pixels, and of a mesh of more than 4096 triangles, such as a level
  loaded as one file, they draw only the pieces they see. Together a frame's
  views draw about a million triangles of models at most: where a probe sees
  more than its share, fewer probes look around each frame (at least one), and
  the light catches up later. In the Bistro, 4.2 million triangles in one
  mesh, that took the views from 24 ms of GPU time a frame to 2 ms.
- **Lag.** Probes take turns, so bounced light catches up with a change
  (a door opening, a lamp turned on, the camera arriving somewhere new)
  over a few seconds at the defaults: 17 x 9 x 17 probes at 4 a frame is
  a full round in about 13 seconds at 60 frames a second, nearest probes
  first. New probes come four times as fast: after the game starts, or the
  camera arrives somewhere new, the fine grid is full in about 3 seconds. Probes whose light is still changing get more of the turns (the
  renderer reads back how much each one's light changed the last time it
  looked, a frame or two late), so the light that bounces around a room
  after a change settles sooner: with a lamp switched on in a closed room
  inside the default grid, at the default 4 probes a frame (and without the
  coarse grid, which takes one frame in six), the roof is
  within 5% of where it settles from 600 frames on, where taking turns by
  age and distance alone took 1200
  (`probes_whose_light_changes_take_more_turns_so_a_lamp_settles_sooner`
  in `src/render/gi_render_test.rs`). The probes that haven't seen a
  change yet wait a little longer for theirs. Slow changes like the sun's
  are followed smoothly. More probes a frame catch up faster.
- **How close it comes.** Light keeps bouncing for as long as the probes
  keep looking, so what it settles on is the light after every bounce, which
  a path tracer gives once it bounces until the light runs out (a white
  room passes on nearly all of it: there that is twice as bright as after
  four bounces). Against such a reference (256 bounces; the tests
  `realtime_gi_settles_closer_to_the_path_traced_room_than_flat_ambient_light`
  and `..._open_scene_...` in `src/render/baked_render_test.rs`, with the
  error measured as in "Baked lighting"; they check the errors are still
  the ones quoted here, and that this page quotes them), it settled at 0.05 in the
  red-walled room lit through a roof opening (flat ambient light: 0.69)
  and at 0.03 in an open sunlit scene with a red wall and a canopy (flat:
  0.08). In the room it takes a while: 1500 frames at 16 probes a frame,
  light bouncing about a hundred times between white walls. What the
  camera sees gets there much sooner: each probe also keeps how much its
  light grew the last two times it looked, and surfaces take the light it
  heads for (the bounces still to come, added up from how much each one
  keeps), while the probes' own views keep bouncing the light as it is.
  In a closed room with bright walls lit by a lamp, the roof is within 6%
  of where it settles from 200 frames on (13 rounds of the probes), never
  more than 2% over it, while the probes' latest light alone is 13% short
  then
  (`probe_light_in_a_bright_closed_room_settles_within_200_frames` in
  `src/render/gi_render_test.rs`). When the light changes, the estimate
  can run a few percent off for a few rounds.
- **Coarse light.** It is diffuse light at the probes' spacing: it can't
  tell apart spaces much smaller than that. Walls hold it when they are
  at least about a tenth of the spacing thick; for thin walls, use a
  smaller `spacing`. The coarse grid past `extent` needs walls three times
  as thick; where all its probes around a surface are inside walls, as in a
  corridor between two of them, the surface counts as dark
  (`past_the_fine_grid_a_closed_hall_stays_dark_and_open_ground_lit`). Its
  light never gets into the fine grid's probes. A probe that would lie in the
  ground or a floor, or just above it, moves up, half the way to the next one at
  most, so the lowest ones light the room over the floor. A probe inside a
  wall gives no light. Its views show
  it the backs of the surfaces around it (of one-sided materials), and a
  probe behind a single plane that shows only its front counts as inside
  something too. In a
  closed room of light grey walls 20 cm thick, under the sun and a bright
  sky, the walls just under the roof are at 6 to 7 of 765 (the sum of the
  8-bit channels) with probes 1 unit apart and at 11 to 68 with them 2 units
  apart, by the roof's height, against 445 to 533 with one side open
  (`a_closed_room_catches_no_sky_light_along_its_edges`; a few dots on that
  line are brighter). Little light gets
  lost in the walls either: a closed grey room lit by a lamp comes within
  17% of a path tracer's light, with probes 2 units apart
  (`a_light_grey_room_is_as_bright_as_the_path_tracer_has_it`), and a room
  lit through its window only, at the default settings, comes within 22% of it
  on the floor and the walls
  (`a_room_with_a_window_is_lit_from_it_at_the_default_settings`).
  A wall thinner than the views' near plane (a centimeter) the probe
  itself doesn't see. The distances its neighbours saw give it away: when
  the ones on both sides see a surface just before the probe, over at least
  half of the narrow cone of directions around it, it is in a wall. So a
  10 cm wall on a plane of probes 2 units apart keeps the room behind it
  dark, its floor at 3 of 765 against 429 in the lit one
  (`a_thin_wall_on_a_plane_of_coarse_probes_keeps_the_dark_room_dark`).
  Where two surfaces meet in one pixel of a probe's small views, a floor
  that runs on under a wall is shaded under the wall, or past it. Such a
  pixel takes the light of the one beside it that shows a single surface.
  At a wall's edges the same holds: the probes in a raised wall are found
  down to 0.1 above its bottom edge, the ones in open air 0.1 under it stay
  lit
  (`a_raised_partition_buries_the_probes_just_inside_its_bottom_edge`,
  `probes_in_open_air_just_under_a_walls_bottom_edge_are_not_taken_for_buried`),
  and one in a doorway's frame lights the next room no more than one in the
  doorway does, which carries the light a unit or more into the room.
  Small things within a cell don't get their own bounced light, which is
  what ambient occlusion is for.
- **What the probes see.** Their views draw the opaque surfaces of models,
  instance batches and [crowds](crowds.md#in-probes-window-views-and-occlusion-culling)
  near the grid (up to four spacings past it), with
  the coarser levels of detail; surfaces further away are sky to them.
  They are lit with the sun's, point lights' and spot lights' shadows, so
  a lamp behind a wall bounces no light into the room past it (only
  lights the camera's view gave shadow views have them, as in that view).
  With a shadowed spot light aimed at the wall between two rooms, the
  room past the wall stays black (its floor at 3 of 765, the sum of the
  8-bit channels, against 120 to 171 in the lit room); probes lit as if
  the wall weren't there, as before they read those shadows, lit it as
  brightly as the lit room (135)
  (`a_shadowed_spot_light_bounces_no_light_past_the_wall_it_shines_at`,
  reference image `gi_spot_interior`). A room built of instance batches
  bounces light as one of models does: its red wall tints the floor;
  probes that leave the batches out, as before they drew them, see the
  sky through the walls, and the floor takes untinted grey sky light
  (`instance_batches_in_the_probes_views_tint_a_batch_room`, reference
  image `gi_instanced_room`, on both culling paths). Glowing surfaces glow
  in the views too: a glowing panel alone lights a closed room's roof in
  its own color (`a_glowing_panel_lights_a_closed_room_through_the_probes`).
  Instance batches are culled for the probes in a bounded number of views
  whatever the size of the grid: on the CPU path one per probe face (at
  most 6 x 16 a frame), keeping only instances at least one probe pixel
  wide; on the GPU path seven (the probes' shadow map and one per face
  direction), since every view keeps a list as long as the batch there.
  Those face views get the size cut too: an instance is left out unless
  it is at least a pixel wide seen from one of the frame's probes (on a
  field of 160,000 pebbles at 1080p, the GI passes take 1.8 ms against
  44 ms without the cut, on an idle Apple M4 Max, 2026-11-22, three runs
  within 1%: `gi_cost_small_instances`). A whole cell of instances too far from every probe for
  its widest instance to be a pixel wide is left out before its instances
  are tested, on either path, and what is drawn stays the same: on
  250,000 rocks strewn over 1 km x 1 km in cells of 16, the CPU path's
  preparing takes 0.68 ms a frame against 2.9 ms testing every cell, and
  the GPU path's culling 0.54 ms either way (`gi_cost_far_cells`, same
  machine and day, three runs within 1%; on a busy machine these had been
  about 2.8, 9 and 1 ms). Batches of distance levels get the same cut on the CPU
  path: they keep 4 bytes per instance for it (a radius around the
  instance's origin that holds its bounds), built the first frame global
  illumination is on and dropped once it has been off for 120 frames.
  [Instance cells](3d-crowds.md#streaming-instance-cells)
  are in the probes' views as their batch is, within the same bounds: a
  cell's light matches its batch's, and a freed cell is out of every
  probe view from the next update (its bounced light then fades as the
  probes look again).
- **Not transparent surfaces or particles.** The probes skip both.
  Transparent surfaces would have to be sorted and blended in every 16x16
  view, and the update would have to carry their tint: drawing the 900
  glass panes of the test scene above in the probes' views as if they were
  opaque, the least it could cost, added up to 0.16 ms at the defaults
  (0.01 to 0.16 ms over three runs),
  for a tint the probes' coarse light mostly averages away. Particles
  change every frame while a probe looks again only every few seconds, so
  they would leave stale light behind; the probes' capture doesn't even
  collect them. Light from either still reaches surfaces directly as
  usual.
- **No new calls.** These follow the same `Lighting::gi` settings in Rust,
  C and C++; there is nothing to bind.
- **Where it runs.** It needs compute shaders and an 18th texture slot in
  material shaders, which every desktop and laptop GPU has (Vulkan, Metal,
  DirectX 12). Elsewhere, as on WebGL2, it is skipped and the ambient light
  is as without it.

## Baked lighting

For a level whose walls, floors and buildings don't move, the bounced
light can be worked out ahead of time instead of every frame: `bake_lighting`
path traces it into lightmaps (a texture of light over each static
model) and a probe volume (for the models that move), and the game draws
with the result. It costs a texture lookup per pixel at run time, needs no
compute shaders and no texture slot of its own, so it works on every GPU
tier, WebGL2 and the Low preset included, where [global
illumination](#global-illumination) doesn't run.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:baked}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:baked}}
```

</div>
</div>

### Bake a level

A level file needs no code for it:

```sh
ponko bake levels/house.json        # writes levels/house.lit beside it
```

```json
"LevelLook": { "baked": "levels/house.lit", "baked_on": "low" }
```

The level then shows its baked light whenever it is loaded. `baked_on` is the
best graphics quality that does: with `"low"` a player on Minimal or Low sees
it, and above that the game's own [global illumination](#global-illumination)
and lamp shadows do the work. Without it every quality shows the bake. It
follows when the player changes the quality.

In the editor it is **Bake the light** in the inspector's Light and Sky, under
Baked Light (with nothing selected). It takes the level as it is on the screen, saved or not.

- **Lightmap coordinates aren't needed.** The built-in shapes (`shape:cube`)
  and most models have none. They still block the light and pass it on, and
  the probe volume, a light meter every metre (further apart in a very large
  level), lights everything: rooms get dark corners, coloured walls tint what
  is near them. What they don't get is detail finer than a metre, such as a
  soft shadow under a table. Models with lightmap coordinates get lightmaps
  too.
- **What moves stays out:** bodies that aren't fixed, held things, what is
  attached to those, characters with bones. For something your code moves (a
  door, a flickering lamp), give it `"Unbaked": null`.
- **A bake can be older than its level.** The file keeps a mark of what its
  light came from: where models and lamps stand, their colours, the sun and
  the sky, prefabs and the size of model files. A game in development says so when it
  loads a level that changed since (also in `ctx.look_problems()`), and the
  editor shows it beside the button. Changed pictures and material files
  aren't noticed.
- In a tool of your own it is `ctx.bake_level("levels/house.json")`. There is
  no C or C++ call for it yet; `ponko bake` works for the levels of any game
  started with `cargo run`.

### Bake from code

The steps:

1. **Lightmap coordinates.** A lightmapped mesh needs a second set of
   texture coordinates, `uvs1`, laying its surface out flat without
   overlaps. A glTF file's `TEXCOORD_1` arrives there (most modelling
   tools make one: Blender's "Lightmap Pack", for example).
   `MeshData::generate_lightmap_uvs(texels_per_unit)` makes them for a
   mesh without them: flat pieces (charts) by the way each triangle faces,
   packed apart from each other. Call it on the mesh you bake and draw, in
   its own size: a mesh scaled later stretches its texels with it.
2. **The scene.** `LightBakeScene::new(&lighting, &sky)` takes the sun and
   the sky's light as the renderer lights with them, also those of an
   atmosphere (without a sky kit's clouds). `add(BakeModel::new(&mesh, transform))` adds a model,
   `with_material` takes its base color, emissive color and sidedness,
   and `with_albedo_map(BakeTexture::from_rgba(width, height, &pixels)?)`
   its base color texture, read through the mesh's first texture
   coordinates: a red and white wall bounces red light from its red half
   only. Models that should only block and bounce light, without
   lightmaps of their own, get `with_lightmapped(false)`.
   `add_point_light`, `add_spot_light` and `add_lights_from(&mut world)`
   add lamps, emissive materials glow. Or let the scene find its models,
   below.
3. **The bake.** `bake_lighting(&scene, &settings)` runs on every CPU
   core: from each lightmap texel `samples` rays gather the light that
   reaches it after `bounces` bounces, the lightmaps are smoothed, and
   then the probe volume (a probe every `probe_spacing` units over the
   scene) gathers its light from every direction. The same scene and
   settings bake the same bytes on any machine and any number of threads.
   `to_bytes` and `from_bytes` (or `ctx.gfx.load_baked_lighting(path)`,
   from `assets/`, and `try_load_baked_lighting` for the error as a
   value) save and load it; bake in a tool or a build step, as
   the `bake_lighting` example does
   (`cargo run --release --features 3d --example bake_lighting -- bake room.lit`).
4. **In the game.** `baked.lightmap(i)` is the `Lightmapped` component for
   the model added `i`th (`None` for models without a lightmap): put it on
   the entity drawing that mesh, where it was baked.
   `ctx.gfx.set_baked_lighting(Some(&baked))` uploads it; `None` turns it
   off. The probe volume stands where it was baked, in the coordinates of
   that moment, and follows the [world origin](terrain.md#large-worlds) from then on.

**From the world or a glTF file.** Instead of adding models one by one:

- `scene.add_world(&mut ctx.world, &ctx.gfx)` adds every `Model` in the
  world (their meshes, materials and base color textures), the first
  level of every `LodGroup` and every instance batch, then the world's
  lamps. Models whose mesh has lightmap coordinates get lightmaps; the
  others, instance batches, skinned models and models with the `Unbaked`
  component (moving doors, props) only block and bounce light. It reads
  meshes as they were created, so call `ctx.gfx.keep_bake_sources(true)`
  before loading the level (a tool or a bake step; it keeps a copy of
  every mesh). After the bake, `added.insert_lightmaps(&baked, &mut
  ctx.world)` puts each `Lightmapped` on its entity.
- `scene.add_gltf(ctx, "levels/town.glb", transform)` adds a glTF file's
  static nodes (not its spawn points, prefabs, sensors or moving bodies)
  with their materials and base color textures, the first level of its
  levels of detail, and its point and spot lights. Meshes with
  `TEXCOORD_1` get lightmaps. Spawn the file as usual and
  `added.insert_lightmaps(&baked, &mut ctx.world, root)` lightmaps the
  spawned scene.

Either bakes the same bytes as the same models listed by hand
(`a_world_bake_bakes_the_same_as_its_models_listed_by_hand`).

**On the GPU.** `bake_lighting_gpu(&scene, &settings)` (desktop, not the
web) traces the same paths in a compute shader: the same sky, sun, lamps,
bounces, albedo maps and two-sided surfaces, without ray-tracing
extensions, on any adapter with compute shaders (WebGL2 has none, and gets
`ErrorKind::Unsupported`). Its random numbers differ from the CPU's, so it
bakes the same light with different noise:
`the_gpu_baker_matches_the_cpu_baker_within_the_noise` checks the relative
mean absolute difference to the CPU bake (over the texels both baked, and
the probes' light toward six directions) is under 4 % for the lightmaps
and 10 % for the probes, and within one and a half times the difference
between two CPU bakes with different seeds (2.3 % and 6.0 % in the room at
those settings, where the GPU came to 2.0 % and 6.0 %); a bake with the sun
moved is off by 36 % and 64 %. A town of 900 boxes (63.2 million rays) baked in
1.6 to 2.0 s on an Apple M4 Max's GPU against 5.6 s on its 14 CPU cores
(release, the machine busy with other work).

**Levels of detail and instance batches.** A `Lightmapped(first)` on a
`LodGroup` lights its first level from lightmaps: renderer `k` of that
level reads entry `first + k`, as `add_world` lays a group out. The other
levels, and instance batches (which have no lightmaps), take the probe
volume's light like moving models
(`a_lightmapped_lod_group_draws_its_first_level_with_the_lightmap_and_the_others_with_probes`,
`instance_batches_take_the_baked_probes_light_as_models_do`).

**Mixed with realtime light.** The bake holds only indirect light: the
sky's light (shadowed by the scene), the sun's, lamps' and the sky's light
bounced off surfaces, and emissive surfaces' glow. The sun and lamps stay
realtime with their realtime shadows, so moving models cast shadows on
lightmapped floors and the sun's direct light stays sharp. Lightmapped
models take their ambient light from their lightmap, every other model
(moving ones, instance batches, skinned meshes, levels of detail past the
first) from the probe volume where it covers them, and from the sky's ambient light past
it. Turn a lamp off or move the sun far, and the bounced light no longer
matches: bake again, or use [global illumination](#global-illumination).
Where both run, lightmapped models keep their lightmap and the others take
global illumination's probes. It is on at the High preset a game starts
with: where the bake is all the bounced light you want, turn it off
(`ctx.scene3d.lighting.gi.enabled = false`) and save its cost.

**Directional lightmaps.** With `directional` (the default) the bake
keeps, per texel, the direction most of the light came from, so normal
maps still shade bumps with the baked light. It doubles the lightmaps'
memory.

**Where it reads from.** The table of lightmaps and the probes are a
small `Rgba16Float` texture array, bound as the material's third texture
array (`custom_array2`) for every material that sets none; the pages are a
second array, bound as its second (`custom_array1`). Materials that set
their own third array or whose shader reads `custom_array2` (terrain is
one) get no baked light and keep the sky's ambient light; materials that
set their own second array take the probes' light instead of their
lightmaps. A texture array holds at most `max_texture_array_layers` pages
(256 on WebGL2, at least 16 pages of `page_size` squared fit everywhere:
`MAX_LIGHTMAP_PAGES`).

**Compression.** With `compress` (the default) the pages are BC6H blocks
(16 bytes for 4 x 4 texels, a byte a texel), in the file and on GPUs that
sample BC6H (desktop ones); other GPUs (WebGL2, most phones) get the
shared-exponent `Rgb9e5Ufloat` format, 4 bytes a texel. Uncompressed, a
texel is 8 bytes (half floats). The file is also packed with LZ4, so the
empty parts of the pages cost next to nothing.
A town of 900 boxes takes
1 MB as a file and 2.5 MB on the GPU, a fifth and a seventh of what it takes
uncompressed, and its light is 1.7 % off
([measured](#what-compressed-lightmaps-lose)). Light that changes steeply within four texels
in two colors at once (red rising where blue falls, across a power of
two) comes out a few percent off: bake with `compress` off for exact half
floats. Files baked before compression still load.

**Compared with realtime global illumination**, in the same town at 1920x1080 on
an Apple M4 Max: baked light added 0.06 to 0.07 ms to a frame, realtime light
0.84 ms. In a red-walled room the baked picture was 5 % off a path-traced one,
the realtime one 24 % after 80 frames, flat ambient light 39 %
([measured](#baked-light-against-realtime-global-illumination)).

What to expect:

- **Static.** Moving a lightmapped model leaves its light behind; bake
  again after the level changes. Moving models are lit by the probes,
  which are as coarse as `probe_spacing`.
- **No leaks.** Light is traced against the actual triangles, so a thin
  wall holds it back (the realtime probes leak through walls much thinner
  than their spacing, see `bounced_light_leaks_through_a_thin_partition_on_a_probe_plane`):
  `baked_light_does_not_leak_through_a_thin_partition` checks it.
- **Texel size.** Light changes no faster than `texels_per_unit` texels
  per unit; sharp contact shadows of bounced light need more texels
  (memory and bake time grow with their square). Seams between charts are
  hidden by filling a gutter around each chart.
- **Not baked:** specular light (reflections use the reflection probes and
  the sky as before), transparent surfaces (they let no light through in
  the bake and draw with the probes), particles, skinned meshes' own
  lightmaps.
- **Bake time.** That town traced 64 million rays in 2.5 to 4.6 s on
  a busy 14-core machine; time grows with texels times `samples`. A debug
  build bakes several times slower: bake in release. A saved bake is the
  pages (a byte a texel per layer, compressed) plus the probes, packed
  with LZ4.
- **C and C++.** `ponko_mesh_data_generate_lightmap_uvs`,
  `ponko_ctx_light_bake_scene_new` with `ponko_light_bake_scene_add` and
  the lamp calls, `ponko_bake_lighting` (it reads only the scene, so it can
  run on a thread of the game's own), `ponko_baked_lighting_to_bytes`,
  `_from_bytes` and `ponko_ctx_load_baked_lighting`, the
  `PonkoLightmapped` component (`ponko_baked_lighting_lightmap` gives it)
  and `ponko_ctx_set_baked_lighting`. In C++: `ponko::light_bake_scene`,
  `ponko::baked_lighting` and `ctx.set_baked_lighting`.

## Details

Measurements, and what was tried and turned down. No game needs them.

### What global illumination costs

At the High preset, before it was on there and now (release builds, 1920x1080,
an Apple M4 Max busy with other work, so all of it runs slower than alone;
2 January 2027):

| Scene | GPU time a frame before | Now | Of that, the probes | The opaque pass |
|---|---:|---:|---:|---:|
| Town of 900 buildings (`gi_cost`) | 3.4 ms | 6.4 ms | 1.3 ms | 1.3 to 3.1 ms |
| The Bistro of the [known scenes](known-content.md) | 14.9 ms | 20.9 ms | 2.4 ms | 4.9 to 8.1 ms |

Most of it is the lookups in every lit pixel, now also past the fine grid, as
far as `reach`. Where that is too much, `gi.reach = 0.0` or the Medium
preset gives it back. The measurements below are older, without the coarse
grid.

In a test scene at 1920x1080 on an Apple M4 Max (900 buildings, 1682 bushes in
one instance batch, a lamp with shadows; the `gi_cost` benchmark in
`src/render/gi_render_test.rs`, on a machine busy with other work, so ranges
over four runs), the probes' passes (`gi shadows`, `gi views`, `gi update`)
took 0.55 to 0.85 ms of GPU time a frame at the defaults and the probe lookups
added 0.6 to 1.5 ms to the opaque pass; at 16 probes a frame `gi views` alone
took 0.85 to 0.96 ms. Before instance batches were in the probes' views the
same passes took 0.35 to 0.65 ms (three runs): the difference is the bushes,
and without them they cost the same as before. The lamp's shadows cost the
probes nothing to speak of: they read the shadow map the camera's view already
drew. Measured again (2026-11-25, three release runs, the machine at load
averages of 56 to 90 from other builds): the probes' passes took 0.47 to 0.73
ms at the defaults and the lookups added 0.57 to 1.31 ms to the opaque pass;
without the bushes the passes took 0.45 to 0.80 ms, and with the lamp's shadow
left out of the probes' views 0.43 to 0.86 ms, so neither the batches nor the
light shadows showed a cost past the noise there. Finding probes buried in thin walls and the settled light (above) add a
few reads per probe looking around: over three interleaved runs each, `gi
update` took 0.01 to 0.29 ms of GPU time with them and without, too noisy a
pass to tell them apart. Telling how much of each distance cone stops just
before the next probe (it finds probes buried just under a wall's top, see
"Coarse light") is one more comparison per view pixel summed into a distance
tile: over two interleaved runs of each of the benchmark's four scenes at the
defaults, `gi update` took 0.40 to 0.47 ms with it and 0.35 to 0.48 ms
without, on a machine busy with other work, so no difference past the noise.
Drawing the sun's shadow map for the probes every fourth frame took `gi
shadows` in the Bistro from 1.3 ms a frame to 0.4 ms. Looking the probes up once
per 2 x 2 pixels, in a pass of its own, instead of in every pixel was tried
and dropped: the town's frame took 2.56 to 2.66 ms with it and 2.53 to 2.69 ms
without, a room filling the screen 3.39 and 3.37 ms of lookups and opaque pass
at 3840x2160, so on this GPU the extra pass cost what it saved.
Reading the four distance texels around each way instead of one (see "Coarse
light"): over two interleaved runs of each of the four scenes, `gi update`
took 0.17 to 0.31 ms with it and 0.22 to 0.29 ms without, on a machine very
busy with other work, no difference past the noise.

### What compressed lightmaps lose

In the town [below](#baked-light-against-realtime-global-illumination) (`lightmap_compression_cost` in
`src/render/baked_render_test.rs`, release, an Apple M4 Max busy with other
work):

| | uncompressed | compressed |
|---|---|---|
| file | 5,382,809 bytes (17,187,316 in the format before compression) | 996,177 bytes |
| GPU memory (two 1024 pages, the table and 8,092 probes) | 17,199,104 bytes (25,165,824 before the table got its own array) | 2,519,040 bytes with BC6H, 8,810,496 shared-exponent |
| light, relative mean absolute difference over the baked texels | | 1.7 % (12 % at the 99th percentile) |
| directions, mean absolute difference | | 0.024 |

Compressing took 0.31 s after a 5.6 s bake. In the red-walled room the
light came out 0.95 % off (7.5 % at the 99th percentile), the image a mean
0.23 of 255 apart, and its error to the path-traced reference 0.0549
against 0.0536 uncompressed, with the GPU memory going from 1,096,704 to
179,200 bytes.
`compressed_lightmaps_draw_as_their_blocks_decode_in_every_format` checks
that the GPU draws the blocks exactly as they decode on the CPU (a mean
difference of 0 of 255 on an Apple M4 Max), and the shared-exponent
format within 0.02 of 255. 

### Baked light against realtime global illumination

The two were compared (`baked_lighting_cost` in
`src/render/baked_render_test.rs`, an Apple M4 Max, idle, three runs on
2026-11-22, 1-minute load 2.2 to 2.7; the error is the mean difference to a path-traced image of the
same view, over 8 x 8 pixel tiles, as a share of its brightness):

| | flat ambient light | realtime global illumination | baked, 4 texels a unit | baked, 8 texels a unit |
|---|---|---|---|---|
| error in the red-walled room | 0.39 | 0.24 after 80 frames (0.59 before it kept the sky's light out of its probes) | 0.055 | 0.049 |
| bake time (release, all cores) | | | 0.07 s (11,275 texels) | 0.24 to 0.27 s (40,324 texels) |
| GPU memory | | about 8.5 MB (probes and views) | 1.5 MB uncompressed, 0.19 MB compressed (BC6H) | 3.5 MB uncompressed |

In a town of 900 boxes and a 120 x 120 ground at 1920x1080 (one lightmap
per box at 1 texel a unit, probes every 4 units: 163,503 texels and 8,092
probes, baked in 1.43 to 1.45 s, 2.4 MB on the GPU compressed), the GPU
frame took, in three runs (median, then range), best of five rounds each:

| | flat ambient light | realtime global illumination | baked |
|---|---|---|---|
| desktop limits | 0.853 (0.851–0.854) ms | 1.693 (1.686–1.695) ms | 0.916 (0.916–0.918) ms |
| Low preset | 0.350 (0.347–0.404) ms | (off at Low) | 0.421 (0.416–0.429) ms |
| WebGL2's limits (16 texture slots) | 0.843 (0.839–0.844) ms | (doesn't run) | 0.912 (0.907–0.913) ms |

The lightmap and probe lookups add 0.06 to 0.07 ms over flat ambient
light, while realtime global illumination adds 0.84 ms (its update and
views about 0.3 ms, the rest in the opaque pass). An earlier run on a
busy machine gave 2 to 4.6 ms for every column and had baked faster than
flat, which it can't be. The WebGL2
row is this GPU (Metal) with WebGL2's texture slot limit, not a browser;
`baked_lighting_fits_in_webgl2s_sixteen_texture_units` checks the shader
translates to GLSL ES 3.0 within WebGL2's 16 texture units. The path-traced
reference is traced with the baker's own tracer (camera rays, 1024 a pixel,
no lightmaps, smoothing or probes), so it shares the bake's model of the
sky and the lamps. It bounces light four times, as the bake (three) plus
the camera's ray; realtime global illumination keeps bouncing it, so run
longer it gets brighter than this reference, toward one that bounces
until the light runs out (0.05 against that after 1500 frames, flat
ambient light 0.69: see "How close it comes" under "Global
illumination").
