# The picture: exposure, colour, glow

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/three.rs`,
> `tests/live_look.rs` and the post-processing, antialiasing, upscaling and
> reflection render tests. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: offscreen render tests,
> required on Windows (DirectX 12 on the WARP software adapter) and run on
> Linux and macOS only where a GPU is found.

What happens to the lit picture on its way to the screen: brightness, colour,
glow, smooth edges, and effects of your own over all of it.

| To | Read |
|---|---|
| exposure, glow, colour, vignette, grain | [Post-processing](#post-processing) |
| blur what is out of focus | [Split toning and depth of field](#split-toning-and-depth-of-field) |
| let the eye adapt to dark and light | [Auto exposure](#auto-exposure) |
| change the look in one part of the level | [Blending looks](#blending-looks-postlerp-and-volumes) |
| dark corners, and smooth edges | [Ambient occlusion and post antialiasing](#ambient-occlusion-and-post-antialiasing), [Temporal antialiasing](#temporal-antialiasing) |
| draw fewer pixels and look as good | [Temporal upscaling](#temporal-upscaling) |
| mirror the room in a wet floor | [Screen-space reflections](#screen-space-reflections) |
| write an effect over the whole picture | [Screen effects](#screen-effects) |

## Post-processing

The 3D frame is lit in HDR: light can be brighter than white. On its way
to the screen, `ctx.scene3d.post` decides how it looks:

- `exposure`: brightness in stops (+1 doubles it).
- `bloom` and `bloom_threshold`: light brighter than the threshold glows
  into its surroundings (0 turns bloom off). The glow is a soft halo on the
  screen that fades with distance from the light. It lands on whatever is
  there, near or far, including the flat sky's clear color, which otherwise
  stays exactly as set. A dark model beside a lamp catches the edge of that
  halo, and so does the background around it.
- `temperature` and `tint`: white balance, cooler or warmer, greener or
  pinker.
- `contrast` and `saturation`: 1 keeps them as they are.
- `tonemap`: how bright light rolls off to white. `Tonemap::Aces` (the
  default) is film-like, `AgX` keeps the hue of bright colors,
  `Neutral` stays closest to the materials' own colors.
- `lut`: a color lookup table for grading in an image editor. Start from
  `Post::neutral_lut(32)`, save it as a PNG, paint over it, and load it
  with `ctx.gfx.load_texture`.
- `vignette`: darker corners.
- `film_grain` and `film_grain_response`: animated noise over the picture
  as film shows it, 0 to 1 (off by default); the response (0.8 by
  default) keeps it out of the bright parts. It costs no pass of its own.
- `motion_blur`: camera motion blur, 0 to 1 (off by default): each pixel
  smears along the path its point of the scene took across the screen as
  the camera moved since the last frame, by that share of it (a shutter
  open for that share of the frame), up to `Post::MAX_MOTION_BLUR` (not in 0.2.0: on `main`, for 0.3.0) of the
  screen's height. It is worked out from the depth buffer and the last
  frame's camera, so models moving before a still camera stay sharp, and so do
  [held items](3d-camera.md#held-items-in-first-person); a cut
  reported with `ctx.gfx.reset_temporal_history()` draws without it. One
  full-screen pass of 12 color reads per pixel while it is on.

A screen has only 256 steps per color, too few for a night sky, fog or a dim
wall: they would show as bands. So the picture is dithered, with noise of one
step at most, which also hides the steps. It is always on and needs no setting;
a flat clear color stays exactly as set. The [`Post::retro`](styles.md) look, which has steps of its
own, and HDR output go without it.

On an HDR display, the tone mapped highlights can go above white instead
of rolling off to it: see [HDR displays](hdr.md) (`Game::hdr_output`).

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:post}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:post}}
```

</div>
</div>

Lens effects sell speed or a camera look:

- `chromatic_aberration`: red, green and blue drift apart toward the edges, 0 to 1.
- `lens_distortion`: bends the picture, -1 to 1. Above 0 bulges the middle
  out (barrel), below 0 pinches it in (pincushion).
- `lens_scale`: zooms in after the bend (above 1) to hide the edges it pulls in.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:lens}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:lens}}
```

</div>
</div>

Sprites, text and UI drawn on top are not changed. Nor is the
background color from `ctx.gfx.clear`.

Where a model's antialiased edge meets that background, only the share
of the pixel the model covers is graded, and the background color is
mixed back in as it is: an edge pixel is a mix of the model's graded
color and the background, as if each sample had been graded on its own,
whichever antialiasing draws it. Light over the background with no
coverage of its own (an additive surface, bloom's halo) is graded as it
would be on a black model.

### Split toning and depth of field

Both are off by default.

`split_toning` (a `SplitToning`) tints the dark parts of the picture one way and the bright
parts another, as film grading does (teal shadows and orange highlights).
`shadows` and `highlights` are tints blended in with soft light: grey
(`Color::GRAY`, the default) changes nothing. `balance` (-1 to 1) moves
where shadows end and highlights begin. It costs no pass of its own, about
twenty instructions per pixel of the tone mapping pass, and nothing while
both tints are grey.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:split_toning}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:split_toning}}
```

</div>
</div>

`depth_of_field` (a `DepthOfField`) blurs what is out of focus, as a camera lens does:
sharp at `focus_distance` (world units from the camera) and `focus_range`
either side of it, then blurrier, up to `blur` (the radius of a blurred
spot as a fraction of the screen's height; 0.01 is about 11 pixels at
1080p, at most 0.05) at twice the focus distance and at two thirds of it.
`DepthOfField::blur_at(distance)` says how blurry something is.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:depth_of_field}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:depth_of_field}}
```

</div>
</div>

It is one full-screen pass before bloom while it is on: 32 color and 32
depth reads per pixel, about 0.8 ms at 1920x1080 on an Apple M4 Max,
whatever the blur, and no extra image. Things in front of the focus blur
over what is behind them; transparent surfaces blur with what is behind
them, since they write no depth. The antialiased edge of something sharp in
front of a blurred background can leave a faint fringe in it.

`tilt` tilts the plane of sharp focus, as a tilt-shift lens does (radians,
default 0, at most 80° either way), about an axis across the screen through
the focus point; `tilt_axis` turns that axis on the screen (radians
counterclockwise, default 0: horizontal). A camera looking down at flat
ground at an angle `a` below the horizon keeps all of it sharp with a tilt
of 90° − `a`. A negative tilt does the opposite and leaves a thin sharp band
across the picture, sharp even looking straight down, where everything is
at one depth: the "reverse tilt" that makes a real scene look like a model.
The sharp range grows with the focus distance along the plane.
`DepthOfField::focus_distance_at` and `blur_on_screen` give the focus and
the blur at a point of the screen. The tilt costs one division per sample.

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let dof = &mut ctx.scene3d.post.depth_of_field;
dof.enabled = true;
dof.focus_distance = 120.0; // the ground in the middle of the screen
dof.focus_range = 18.0;
dof.blur = 0.008;
dof.tilt = -0.6; // a sharp band across the screen, soft above and below
# }
```

Motion blur follows the camera only (`motion_blur`, above): what moves by
itself in front of a still camera stays sharp. The example `tunnel_walk`
(`cargo run --example tunnel_walk --features 3d`) turns it, auto exposure,
contact shadows, the view model and far terrain on and off with a key each:

```rust
# use ponko::d3::ViewModel;
# struct Walk { hills: ponko::terrain::FarTerrain }
# fn looks(ctx: &mut Ctx, walk: &mut Walk, [exposure, blur, contact, held, far]: [bool; 5]) {
{{#include ../../examples/tunnel_walk.rs:looks}}
# }
```

### Auto exposure

`auto_exposure` (an `AutoExposure`, off by default) makes the exposure
follow the picture's brightness, as eyes and cameras adapt: walk from
daylight into a dark cave and the picture brightens over a few seconds;
walk back out and it darkens again.

Each frame the lit HDR frame is metered. The meter takes the mean of its
log luminance, so one bright lamp doesn't decide it, over what the 3D
frame drew (the background color from `ctx.gfx.clear` doesn't count). The
middle counts more than the edges by `center_weight` (0 meters the whole
picture evenly, 1 leaves the corners out), and an optional `mask` texture,
stretched over the picture, weights it by its red channel: a white disc in
the middle for spot metering, or black under a HUD panel. The exposure that
brings that average to middle grey (0.18), moved by `compensation` stops
and held between `min` and `max` stops, is the target. The exposure moves
toward it at most `brighten_speed` or `darken_speed` stops a second; 0
holds it where it is, and `f32::INFINITY` jumps.

`Post::auto_exposure_response` (an `AutoExposureResponse`) says how much of
the difference from the target it corrects. Within `neutral_band` stops of
the target the exposure doesn't move, so a scene keeps its authored
brightness until it is clearly too dark or too bright; past the band only
the excess counts, and `correction` (0 to 1) is the share of it corrected:
with a band of 1 and a correction of 0.5, a picture three stops too dark is
brightened by one. With `proportional` the speeds are stops a second per
stop still to go (at least 0.05), so the exposure moves fast after a big change and slows
as it settles. The default (no band, full correction, a steady speed) is
auto exposure as described above.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:auto_exposure}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:auto_exposure}}
```

</div>
</div>

`exposure` still applies on top, so fades and volumes that set it keep
working. The first frame drawn with auto exposure on starts at the target,
as does the first after `ctx.gfx.reset_temporal_history()` (a teleport or a
new level): the picture doesn't adapt to a cut. `post.auto_exposure_target(average)` (not in 0.2.0: on `main`, for 0.3.0)
gives the target for a metered average with the response's band and
correction (`AutoExposure::target(average)` without them), for working out
settings. The
adapted exposure stays on the GPU; nothing is read back.

It works with every tone map and with [HDR output](hdr.md) (middle grey
stays middle grey; highlights above white keep their headroom), on every
GPU tier, and on WebGL2: it uses render passes and a 16-bit float image
only. Each camera of a split screen (`d3::View`) meters its own picture and
adapts on its own.

Off, it costs nothing: no pass, no image, and one skipped branch in the
tone mapping pass. On, it is a metering pass over an eighth of the frame's
width and height, a few passes that reduce that to one value and one that
adapts it, with two one-pixel images and the meter's small ones. On an
Apple M4 Max (Metal, a release build, the machine busy with other work,
the best of three medians a run):

| Frame | Auto exposure passes | Tone mapping, off / on |
|---|---|---|
| 1920x1080 | 0.42 ms (all three runs) | 0.25 / 0.27 ms |
| 2560x1440 | 0.21 to 0.43 ms | 0.44 / 0.46 ms |

Most of it is the metering pass (0.12 to 0.24 ms) and the fixed cost of
each small pass; the numbers move with the GPU's clock more than with the
frame's size. `auto_exposure_cost` in `src/render/auto_exposure_render_test.rs`
measures them.

### Blending looks: `Post::lerp` and volumes

`a.lerp(&b, t)` is the settings `t` of the way from `a` to `b`, for a
transition between two looks (day to night, entering water). Amounts and
colors blend. An effect on at one end and off at the other (ambient
occlusion, depth of field) fades its strength to nothing at the end where
it's off; auto exposure narrows its range to nothing there. Choices
that can't mix switch halfway: the tone map, the lookup
table, antialiasing, multisampling, the render scale and the ambient
occlusion's quality.

A `PostVolume` is a box with settings of its own and a blend distance:
inside it the camera sees its look, and over the blend distance outside it
the look fades smoothly back into what's around it.
`PostVolume::blend(&base, &volumes, camera)` mixes a list of them over a
base look by the camera's position, in order, so where volumes overlap the
later one wins (list a room after the building around it). Volumes are
plain values, kept wherever the game likes; blend them into
`ctx.scene3d.post` every frame after the camera moves:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:post_volumes}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:post_volumes}}
```

</div>
</div>

In C++ a blend of two looks is `ponko::post_lerp(a, b, t)`, on the same
`post_ex` values:

```cpp
{{#include ../../examples/cpp/guide.cpp:post_lerp}}
```

The `post_volumes` example walks a camera from a meadow through a cave
volume into a garden volume and back.

From C and C++, split toning, depth of field and the sample count are
fields of `PonkoPostEx` (`ponko::post_ex`), the versioned form of
`PonkoPost` (see [Settings that can grow](c-cpp.md#settings-that-can-grow)):
`split_toning_shadows`, `split_toning_highlights` and `split_toning_balance`,
`dof_enabled`, `dof_focus_distance`, `dof_focus_range` and `dof_blur`, and
`msaa` (2 or 4; `ponko_game_msaa` sets it at startup, this changes it while
the game runs), and from version 2 `ssr_thin_objects` (see
[Screen-space reflections](#screen-space-reflections)), from version 3
`upscaler` (see [Temporal upscaling](#temporal-upscaling)), and from
version 4 auto exposure: `auto_exposure`, `auto_exposure_min`,
`auto_exposure_max`, `auto_exposure_compensation`,
`auto_exposure_brighten_speed`, `auto_exposure_darken_speed`,
`auto_exposure_center_weight`, and `auto_exposure_has_mask` with
`auto_exposure_mask`, and from version 5 `ssr_transparent` (reflections on
transparent surfaces). Version 6 adds `auto_exposure_neutral_band`,
`auto_exposure_correction` and `auto_exposure_proportional`, version 8
`dof_tilt` and `dof_tilt_axis`. Read the descriptor
with `ponko_ctx_post_ex` (`ctx.post_ex()`), change it, and give it back
with `ponko_ctx_set_post_ex` (`ctx.set_post(post_ex)`).
In C++, `ctx.set_post` also takes a plain `ponko::post` and leaves the other
fields as they are. `Post::lerp` is `ponko_post_ex_lerp`
(`ponko::post_lerp`), and `PostVolume::blend` is `ponko_post_blend_volumes`
(`ponko::blend_post_volumes` with `ponko::post_volume` boxes, made like
`PostVolume::new` with `ponko::post_volume_around`); a `PonkoPostVolume` is a
plain box with a pointer to its look.

### Ambient occlusion and post antialiasing

`ctx.scene3d.post.ambient_occlusion` enables GTAO: screen-space horizon integration
with normals reconstructed from depth, followed by a depth-aware bilateral
filter. Only ambient/indirect light is occluded; direct sun, punctual lights
and emissive surfaces retain their light. Radius is in world units. Start
with radius 1, intensity 1, 3 slices and 6 steps per direction. Rust clamps
slices to 1–8 and steps to 1–16; the C API rejects values outside these ranges.
It is on by default, with 2 slices and 4 steps at half resolution, so that
things stand on the ground instead of floating over it; `enabled = false`
turns it off.

`ctx.scene3d.post.contact_shadows` adds contact shadows in the same pass: each
pixel steps toward the sun across the depth buffer, up to that many world
units, and loses the sun if something on screen sits in front of a step.
They catch the small, sharp shadows the shadow map is too coarse for:
under feet, pebbles and cups, and in creases. 0.3 suits people and props;
0 (the default) is off. Like AO they only see what is on screen.

`ctx.scene3d.post.anti_aliasing` chooses `AntiAliasing::None` (default), `Fxaa`,
`Smaa` (SMAA 1x) or `Taa` (temporal, below). FXAA and SMAA run on
tone-mapped LDR before sprites and UI,
in addition to the configured geometry MSAA. FXAA is cheaper; SMAA searches
edges and uses the reference area/search lookup textures (MIT licensed,
notices in `crates/ponko_render/src/render/smaa/`).

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:ao_aa}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ao_aa}}
```

</div>
</div>

`Post::ao_half_resolution` traces at half width and height and resolves to
full resolution with depth-aware weights. Contact shadows remain sharp:
their march runs at full resolution during the resolve in this mode.
`Post::ao_temporal` rotates slice directions over eight frames and reprojects
history using the previous camera matrix, independently of TAA. Depth mismatch,
sky and offscreen reprojections reject history; a local clamp limits trails.
It uses the same object motion vectors as TAA (below), so moving models
reproject with their own motion.
Neighbouring pixels don't turn in lockstep: each pixel's turn is offset by
a 4x4 pattern, so every small block of pixels samples all the turns in
every frame and the bilateral filter averages them. That filter weights a
neighbour by its distance off the pixel's surface and, along the surface,
by how far apart the pixels lie, so ground seen at a grazing angle far
away is filtered too. Each pixel's occlusion is also measured against
what its slices would see unoccluded, not against the slice count, so
open ground reads as open whichever way a few slices point. Together they
keep a still scene still at long range: with only the AO history running,
the frame-to-frame change of a field 100 to 400 m away fell from a mean of
up to 0.77 levels (the whole field pulsing every eight frames) to under
0.05. Without the history, four neighbouring pixels also take their samples
at different distances. At half resolution a small extra pass averages each
traced pixel with the eight around it before the resolve stretches the image,
so a few samples leave no bands beside a wall. With the history, the resolve sees only four traced pixels, so a
faint flicker is left (under 0.15 levels, with no darker or lighter frames
overall). That is less than the frame-to-frame change temporal
antialiasing's own jitter causes.
Half resolution is on by default, accumulation off. High uses both; Ultra does too
with more samples. Lower presets leave AO off.

GTAO uses one RG8 trace target (full or half resolution), one full-resolution
output and two fragment passes; half resolution without a history adds a
second half-size RG8 target and its averaging pass. Temporal mode adds two full-resolution RGBA16F
history targets; spatial mode allocates no history. With SSR the full-resolution
output is the first mip of the shared image; its reflection mip is untouched.
Enabling it also enables the solid depth prepass on GPUs that normally skip
that prepass. It is skipped on WebGL2/downlevel devices without compute
capabilities, matching the engine's optional advanced-effects fallback.
FXAA and SMAA use fragment passes, including on WebGL2: FXAA adds one LDR
intermediate and one pass, SMAA adds three passes and edge/weight targets.
Targets are reused until resize. No timing claim is made without a measured
scene. Screen-space AO cannot see offscreen or hidden occluders and can halo
at silhouettes. Target cameras and transparent surfaces do not receive AO.
History resets on resize, mode changes and AO sample/radius/intensity changes.
Use fewer slices/steps with temporal mode to offset reprojection and bandwidth costs.

At 1920×1080 on an Apple M4 Max the two passes took 2.35 ms at full
resolution, 0.76 ms at half and 0.36 ms with the temporal mode as well
([measured](#what-ambient-occlusion-costs)).

### Temporal antialiasing

`AntiAliasing::Taa` (`anti_aliasing::taa` in C++) spreads the work of
antialiasing over frames. Each frame the camera is nudged by a sub-pixel
amount (a 16 position Halton sequence), so every frame samples the picture
at slightly different spots; the lit HDR frame is then blended with the
last result, moved along each pixel's motion. It runs on the HDR frame
before bloom, screen effects and tone mapping, so bright edges do not
flicker and bloom stays steady, and it also smooths shading and thin
details that FXAA and SMAA cannot see. The geometry MSAA stays on under it.

Motion comes from two places. Anything that did not move relative to the
world is found from the depth buffer and the last frame's camera. Models
whose transform changed since the last frame (tracked per entity, while
TAA or temporal AO is on) are drawn again, right after the depth prepass,
into a small two-channel motion image: how much further the model moved on
screen than the camera alone explains, worked out from the model matrix it
had the frame before. Only models that moved are drawn there, and while
nothing moves the pass is skipped: the image keeps the zeros the last
motion pass left, so a still scene costs nothing extra. Both TAA and temporal AO (`ctx.scene3d.post.ao_temporal`)
add it to the camera's motion, taking it from the nearest surface in each
3x3 block of pixels (one depth sample a pixel) so the edges of moving
models follow them; a pixel just beside a moving model's motion that
holds none itself starts over from this frame, so the background a
model uncovers can't fetch the model again from the history. Where the
history disagrees with the colors around a pixel (something moved into
view, a light changed), it is clipped to them, so there are no trails
behind moving models. The result is softened a little, so
`ctx.scene3d.post.taa_sharpness` (default 0.25, 0 to 1) sharpens it back,
except across a model's edge against the flat background: the edge is a
mix the tone mapping grades apart (see [Post-processing](#post-processing)),
and sharpened before grading it would overshoot into ungraded light.

The history starts over by itself on window resizes, render scale
changes, when TAA or another screen effect is turned on or off, and when
the camera jumps far or turns sharply in one frame. After a camera cut the
engine cannot see (a teleport that keeps the angle, a switch to a new
scene), or after teleporting an object across the screen, call
`ctx.gfx.reset_temporal_history()`. It resets temporal AO and screen-space
reflections too, and a model teleported on that frame has no motion. A
reset asked for on a frame that draws nothing (a loading frame) applies to
the next frame that does.

To drop the motion of one model and keep the rest of the picture's
history, call `ctx.gfx.reset_motion(entity)` (`gfx.reset_motion(entity)`
in C++) after teleporting it, or when its animation snaps to another pose
with no blend (`Animator::play`, a cut between clips): it then has no
motion on the next drawn frame, and the frame after measures from there.
For a level-of-detail group pass the group's entity, and for a mesh posed
through `SkinOf` the mesh's own entity.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:reset_motion}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:reset_motion}}
```

</div>
</div>

Skinned and morphing models are followed as they bend. While TAA or
temporal AO is on, the engine keeps each posed model's skin matrices and
morph weights from the last frame; a model whose pose changed is posed a
second time as it was, on the compute and the CPU skinning paths alike,
and the motion pass reads where each corner was from there, so a swinging
arm writes its own motion even when the character stands still. A held
pose costs nothing extra. A model with no past (new, back in view, another
mesh, another number of joints) has no motion on its first frame.

A material's `vertex` function moves vertices with its own motion too:
the motion pass runs it as of this frame and the last (see "Motion of
`vertex`" under [The shader contract](3d-shaders.md#the-shader-contract)), so swaying
grass and trees, waves and particles from a GPU buffer that keeps its last
frame write how far each corner moved. Models drawn with a shader whose
`vertex` reads `frame.time` or `items` are drawn into the motion image
every frame, even while their transform holds still; others only when
they moved. What it does not see: a `vertex` function animated by
material values or textures, unless it asks `drawing_last_frame()`, and
meshes drawn from a GPU buffer that doesn't keep its last frame, whose
elements move only with their entity. These rely on the color clipping
above.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:taa}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:taa}}
```

</div>
</div>

What to expect:

- **Cost.** Two passes: one draws the motion of the models that moved
  (depth-tested against the opaque pass, so it costs their vertices and
  nothing else), one resolves the frame. The motion pass is skipped on a
  frame where nothing draws into it (no model moved, no shader `vertex`
  moves on its own, no crowd, no held item moves) once an earlier pass
  cleared the image. At 2560x1440 on an Apple M4 Max
  the resolve took 1.1 to 1.6 ms, the motion pass 0.2 ms
  ([measured](#what-temporal-antialiasing-costs)).
  Memory: three full-size HDR images (the lit frame and two histories, 8
  bytes a pixel each), a motion image (8 bytes a pixel) and its
  multisampled partner (8 bytes a sample, discarded after use on tiled
  GPUs); the opaque pass also keeps its depth for the motion pass. With TAA
  off none of this is allocated or drawn.
- **Skinned and morphing models** cost a second posing of each model
  whose pose changed (one more compute dispatch, or one more CPU posing
  and upload on the fallback), a second copy of its posed vertices, and
  the last frame's skin matrices and morph weights; the motion pass draws
  them with one more vertex buffer (the second posing writes positions
  only). With TAA and temporal AO off nothing is kept. For 400 figures that
  took about 1 ms more GPU time. Most of
  it is one more compute dispatch per moving model, so characters that
  hold a pose cost nothing.
- **Moving `vertex` functions** cost one more draw of their models in the
  motion pass every frame (their vertices, `vertex` run twice), whether
  they moved or not, and nothing in the other passes. Shaders whose
  `vertex` reads neither `frame.time` nor `items` cost nothing, nor does
  anything with TAA and temporal AO off. 30,000 swaying
  trees took 0.15 ms more.
- **Particles, trails and transparent surfaces** have no motion of their
  own. They reproject with the opaque surface behind them, so a still
  one is clean and a fast one can ghost a little before the clipping
  catches it. A `vertex` function's own motion (wind, waves) is part of
  the motion of solid models, as above.
- **Meshes drawn from a GPU buffer** (see [GPU buffers and
  particles](3d-shaders.md#gpu-buffers-and-particles)) move with their
  entity: the model matrix of the last frame and of this one are applied to
  the buffer's elements. What the buffer does to each element between
  frames (a particle's own motion) is tracked only for a buffer that keeps
  its last frame (`set_gpu_buffer_motion(buffer, true)`): it takes twice the
  memory and one GPU copy of the buffer a frame while TAA or temporal AO is
  on (about 4 MB read and written for 262,144 elements; the copy is too
  short for this machine's pass timer to measure). Elsewhere a fast
  particle can ghost a little like the particles above.
- **LOD groups** have no motion of their own either (except skinned
  levels posed by the group's skeleton, which move like skinned models):
  they suit scenery that stays put. A moving object is best drawn as a
  `Model`.
- **Jitter** moves only the 3D camera. Shadow maps, sprites and UI, picking
  rays and anything you read back on the CPU use the unjittered camera;
  GTAO and screen effects see the same jittered depth as the frame, so they
  agree with it.
- **Resolution scale.** With a `render_scale` below 1 the temporal upscaler
  (next section) takes TAA's place and resolves straight to the window's
  size.
- **WebGL2** cannot run it (it needs the compute-class devices that
  ambient occlusion needs, and reads the multisampled depth), so there
  `Taa` draws with FXAA instead, without any error.

### Temporal upscaling

Drawing the 3D frame at two thirds of the window's size each way
(`ctx.scene3d.post.render_scale = 0.67`) draws less than half the pixels.
The engine brings the frame back to the window's size by itself, and rebuilds
what a smaller frame lacks from the frames before it: thin grass, far fences
and smooth edges. There is nothing else to turn on:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:upscaler}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:upscaler}}
```

</div>
</div>

Which to use when:

| You want | Set |
|---|---|
| the best picture, and the GPU keeps up | `render_scale` 1, with multisampling, SMAA or TAA (see [Graphics quality](3d-quality.md#graphics-quality)) |
| more frames a second in a heavy scene, nearly the same picture | `render_scale` 0.67, nothing else |
| it to run at all on a weak GPU | `Upscaler::Bilinear` with `sharpen` 0.5, at `render_scale` 0.67 (Low does this) or 0.5 (Minimal) |
| big square pixels | [`Post::retro`](styles.md) |
| a browser without WebGPU (WebGL2) | the same settings: the frame is stretched there, after the antialiasing you picked |
| more frames shown than drawn | [Frame generation](3d-quality.md#frame-generation), experimental |

`Upscaler::Temporal` is the default, `Upscaler::Bilinear` the plain stretch
with `sharpen`. There are no other upscalers: AMD's FSR, Apple's MetalFX and
NVIDIA's DLSS were in the engine until this one was put next to them, where
they looked no better or cost more.

What it gives, measured on an Apple M4 Max at 1920x1080 against the same view
drawn at twice the size (root mean square error in 8-bit levels, lower is
better; the camera or the figure moves, except where it says still):

| | drawn at full size | stretched | rebuilt |
|---|---:|---:|---:|
| meadow in the evening, 0.67 | 7.4 | 9.7 | 7.7 |
| meadow at night, 0.67 | 3.4 | 4.0 | 3.1 |
| meadow at noon, 0.5 | 6.2 | 11.3 | 8.1 |
| village, 0.67 | 3.2 | 5.8 | 4.3 |
| village, 0.67, still | 3.2 | 5.8 | 3.3 |

It costs 0.34 ms at 1920x1080 on that GPU, whatever the render scale, and
saves far more where the frame is heavy with pixels: the village's frame
takes 2.9 ms at full size, about 2 ms rebuilt from 0.67 and 1.7 ms stretched.
Where a frame is light it gains little: 1.5 ms against 1.3 ms for the meadow
with everything on low. That is why Low stretches: at 2560x1440 the rebuild
is 0.6 ms, and in three example scenes Low took 1.28, 2.38 and 1.87 ms with
it against 0.62, 1.48 and 1.30 ms without (Medium: 1.15, 2.77 and 2.18 ms).
The window's size decides the cost, so a 4K window
takes about four times as long. It has not been timed on an AMD or NVIDIA GPU.

**How it works.** Every frame the camera is moved by a part of a pixel (a
Halton sequence of about eight positions per window pixel: 18 at 0.67, 32 at
0.5), so the drawn pixels land on other spots each time. Each window pixel
takes the samples that landed near it into its history, as strongly as they
are near. The history is moved along with the camera and the moving models
and held to the colors nearby, so nothing leaves a trail; what was just
uncovered starts from a smooth stretch and sharpens within a few frames.
`ctx.scene3d.post.taa_sharpness` sharpens the result (`sharpen` is the
stretch's).

What to know:

- It is the antialiasing too: `anti_aliasing` is not used while it runs. At a
  `render_scale` of 1 or more, and with `Post::retro`, it doesn't run.
- Everything in the 3D frame is drawn at the render size: lighting, ambient
  occlusion, reflections, bloom, depth of field and tone mapping. Sprites,
  text and UI are drawn after it, at the window's.
- Sparks, smoke and glass have no motion of their own. Where they changed
  the picture, this frame counts more than the history, so they neither
  trail nor vanish, and are as soft as the stretch while they move.
- Textures are read `log2(render_scale)` mip levels sharper, so their detail
  is there to rebuild. Material textures and decals get it by themselves, a
  custom shader's own samples through `texture_mip_bias()` (see
  [The shader contract](3d-shaders.md#the-shader-contract)).
- `lens_distortion` and `chromatic_aberration` bend the picture after the
  motion is known, so its edges get a little softer.
- Changing the `render_scale` while the game runs, as automatic quality does,
  keeps the history: there is no flicker at the step.

### Screen-space reflections

`ctx.scene3d.post.ssr` (0 to 1; 0 is off, 1 the default) makes glossy surfaces
reflect what is on screen: wet streets, polished floors, still water. Each
pixel follows its reflected view ray across the depth buffer, in 48
jittered steps that grow from 1.5 pixels near the surface to many
pixels near the ray's end, then halves the step that first went behind
something six times to find the hit. The ray reaches up to
`ctx.scene3d.post.ssr_max_distance` world units (default 30). The opaque pass uses
what it hit in place of the sky or reflection probe the surface would
reflect otherwise, with the surface's own Fresnel, so a dielectric floor
reflects mostly at grazing angles and a metal one everywhere. Reflections
stay at full strength up to roughness 0.35, then fade out by 0.6, the
roughness of a new material. They are on by default and cost nothing
while nothing in the game is smooth enough to show them.

How blurred a reflection is follows the cone of light a rough surface
reflects: it is narrow where the ray starts and widens with distance. So
the blur depends on the surface's roughness and on how far its ray went
before it hit something. A chair leg's reflection on a rough floor stays
sharp where the leg meets the floor and blurs toward the seat; a tower's
reflection in the same floor is one soft glow. Mirrors stay sharp at any
distance. The trace stores each ray's footprint per unit of the cone's
width (its hit distance, projected to pixels); the opaque pass multiplies
it by the cone for the surface's roughness (the angle that holds most of
the GGX lobe) and picks the depth-aware reflection level of that width,
interpolating between levels. Footprints narrower than two of the
trace's pixels blur the trace's own level with four taps instead of
mixing in a coarser level, so thin bright details (a neon tube, a lit
window frame) keep their brightness. A pixel whose ray found nothing
takes the mean footprint of the nearest rays that did: the blurred light
that reaches it from the levels is theirs. The dispatch that builds the
reflection levels (below) also averages the hits over 4x4 and 16x16 of
the trace's pixels, so finding them takes a miss at most three reads.

Where the ray finds nothing (it leaves the screen, passes behind
something, or runs out of length) the environment's reflection stays. The
reflection also fades out near the screen's edges and over the last 40% of
the ray, so it never cuts off hard.

So a mirror never shows what is off the screen or hidden behind something
on it. Ray-traced reflections would; `crates/ponko_bench/RAY_TRACING.md`
measures both and why the engine doesn't use hardware ray tracing yet.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:ssr}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ssr}}
```

</div>
</div>

What to expect:

- **When it runs.** Only in a game with a solid material smooth enough to
  show something (roughness below 0.6, or a map or shader that sets it), a
  decal, or rain. Transparent materials count with `ssr_transparent`. A pixel
  that would show less than 3.5% of its reflection (stone of roughness 0.5
  seen from above) sends no ray.
- **Cost.** With reflections on, a frame in High took 0.35 to 0.44 ms more
  at 1920x1080 on an Apple M4 Max
  ([measured](#what-screen-space-reflections-cost)), and they hold about
  30 bytes a pixel: 60 MB at that size. The High and Ultra presets turn
  them on. With `ssr` at 0 nothing is allocated or drawn.
- **Blur limits.** The footprint follows roughness and hit distance (see
  above), up to about 32 full-size pixels: the coarsest level. It is a
  screen-space approximation of the cone, not a cone traced through the
  scene: a pixel blurs what is on screen around its own hit, by its own
  ray's length. A sharp contact reflection shows the trace's half
  resolution as a mirror does. A miss more than 16 to 32 of the trace's
  pixels from any hit shows the environment; nearer ones take the hits'
  mean footprint, so a wide blurred reflection fades out softly even where
  its hits are sparse. Where neighboring rays hit a nearer object
  instead, their footprint is that object's: a farther object's blurred
  reflection stops there with a straight edge.
  Depth-plane rejection
  reduces bleeding across receiver edges.
  Confidence-premultiplied filtering fades misses toward the environment.
  There is no setting for it and nothing new to call from C or C++: it
  follows `ssr` (`PonkoPost::ssr` in C) and the surface's roughness.
- **Last frame's colors.** The reflections are mixed in while the frame
  is lit, so the colors come from the last frame's image, at the point
  the hit was then. The first frame after they are turned on, after a
  resize or after a camera cut reflects only the environment, and a moving
  object's reflection trails it by a frame.
- **Only what is on screen** is reflected: not what is behind the camera,
  off to the side or hidden behind something else. A reflection fades out
  as what it shows leaves the screen.
- **Normals.** A ray leaves by the normal the opaque pass lights the pixel
  with, so a reflection follows normal maps, decals and normals a material
  shader sets, not only the surface's shape: ripples on water, tiles,
  scratches. The depth prepass writes that normal as it draws each solid
  and cut-out surface, into a normals image beside the depth (a second
  color target), so no surface is drawn again for it. (The opaque pass
  can't write it: it reads the reflections the trace makes from it.) Where
  a material leaves the normal as the geometry has it, the trace keeps the
  normal it makes from the depth, which agrees exactly with the depth it
  marches (the stored one, averaged over the samples of an edge, made thin
  things' and contact reflections a little weaker); where a surface is too
  rough to show a reflection (roughness 0.6 or more), no ray is traced at
  all. Crowds drawn on the GPU and solid stencil materials write no normal
  and keep the depth's. Cost: the prepass takes a little longer, by less
  than drawing the surfaces again would (Apple M4 Max, 1280×720, 4× MSAA:
  200,000 static instances, prepass 0.98 → 1.27 ms against a 0.86 ms
  separate pass, frame 5.17 → 4.53 ms), and no extra draw calls. Memory: 4 bytes a pixel for the
  resolved image (10 bits for each axis of the normal, 2 for whether it is
  glossy and tilted), and 4 more a sample for the multisampled one, except
  where the GPU keeps that in tile memory only (Apple GPUs: nothing). With
  `ssr` at 0 it is not allocated or written either. An offscreen test checks that a floor with a
  normal map leaning 15 degrees toward +u (+x there) reflects a box where
  the floor turned 15 degrees toward +x does, and not where the floor
  turned the other way does (it reflected it where the flat floor does
  before; reference `regression_ssr_normal_map`).
- **Grain.** The steps are jittered per pixel and per frame, but whether
  a ray hits something doesn't depend on its jitter: without TAA, a
  contact reflection is solid (an offscreen test bounds its noise at
  1920x1080), and only its edges keep a one-pixel stair from the half
  resolution, which TAA smooths. A thin object far above a surface (a
  rail, a cable) is reflected about as thin as it is seen: a ray counts as
  hitting it only within about two pixels of its travel, not within two of
  its steps, which far along the ray are tens of pixels long and made its
  reflection a blob. An offscreen test bounds the reflection's width
  without TAA. Rays still step over such an object now and then, so
  without TAA the reflection of a near one is dotted and dimmer (unless
  thin objects are on, below); TAA fills
  it in.
- **Thickness.** The screen shows the front of things, not how far back
  they go, so a ray that went behind something counts as hitting it only
  within an assumed thickness. That thickness comes from what the screen
  shows where the ray went behind: as deep as the thing is tall across
  the view (a rail is about as deep as it is tall, a wall is deep), up to
  0.1 plus 2% of the distance. Assumed from the distance alone, every thin
  thing far away was most of a metre deep: offscreen tests against a
  true mirror (a second, flipped copy of the scene) measured the
  reflections of thin rails 8 to 32 units away about 1.6 to 1.9 times as
  wide as a mirror shows them, and now 1.34 to 1.61 times; a thin bar near the
  floor went from 2.3 to 1.4 times. Finding the thickness costs a few depth
  reads where a ray goes behind something, about 0.1 ms of the trace at
  1920x1080 (0.43 to 0.46 ms, from 0.26 to 0.38 ms).
- **Thin objects** (`ctx.scene3d.post.ssr_thin_objects`, off by default,
  on in `GraphicsQuality::Ultra` only; after `High`, set it yourself) keep near thin things whole
  without TAA. A compute pass makes a coarse copy of the depth (the nearest
  depth of each 8, 16, 32 and 64 pixel block, with the plane of flat ones),
  and a second trace walks its blocks instead of taking long steps (a
  hierarchical, "Hi-Z", march): a block the ray stays in front of is
  skipped whole, by its plane where it is flat, and the next one looked at
  a level coarser; where something in a block could be in front of the ray,
  a level finer, and in the finest blocks the depth itself is read about
  half a pixel apart. Floors, walls and the sky go by in blocks of up to 64
  pixels; the depth is read near edges, where thin things are. Offscreen
  tests at 1920x1080 without TAA: every rail is reflected with 0.82 to 0.90
  of the light it shows itself and 0.90 to 1.07 times as wide (the nearest
  kept 0.48 of its light without the setting), 0.94 to 1.03 times as wide
  as a true mirror shows it (1.34 to 1.61 without), and the bar 1.2 above
  the floor keeps 0.98 of a true mirror's light, from a third. With TAA the
  gaps are filled anyway, so games with TAA can leave it off. Off, none of
  it is made or drawn and the trace is the same shader as without the
  setting (an offscreen test turns it on and off and gets the frame before
  back, pixel for pixel).

  Over simple scenes it costs about 0.2 ms at 2560x1440 on an Apple M4 Max.
  Where edges are everywhere the pass took up to 2.3 ms at 1280x720 and the
  whole frame up to 1.3 ms more, so `GraphicsQuality::High` leaves it off
  ([measured](#thin-objects-in-reflections-what-they-cost)). Turned on after
  the preset, it makes `ctx.scene3d.quality()` say `None` (custom). In C and
  C++ it is `ssr_thin_objects` of `PonkoPostEx`.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:ssr_thin}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ssr_thin}}
```

</div>
</div>

- **Transparent surfaces** get them with
  `ctx.scene3d.post.ssr_transparent` (off by default and in every
  preset): a glossy see-through surface (water, glass; roughness below
  0.7) then reflects the opaque scene on screen as a solid one does.
  Transparent surfaces aren't in the depth or the trace, so each such pixel
  marches its own ray in its fragment shader: 24 jittered steps across the
  depth behind it, up to `ssr_max_distance`, then four halvings to find the
  surface, fading out near the screen's edges and the ray's end. Turning it
  on draws every transparent surface after a copy of the scene's color and
  depth, as a material reading `scene_color` does. What it shows is this
  frame's opaque scene, sharp: other transparent surfaces aren't in it,
  and rough ones fade to the environment as solid ones do, without the
  blur by hit distance. Held items and target cameras don't get them. An
  offscreen test (`transparent_surfaces_reflect_the_scene_with_ssr_transparent`,
  reference `regression_ssr_transparent`) checks that a half see-through
  mirror pane reflects a glowing bar where a solid mirror pane does,
  within a pixel, and that with the setting off it draws exactly as with
  reflections off. Its cost grows with the transparent pixels on screen:
  over a glossy see-through pane filling the lower part of the screen at
  1920x1080 in High (`transparent_reflection_gpu_cost_at_1080p`, ignored
  by default; Apple M4 Max, a busy machine, three runs), the frame took
  +0.48 to +0.62 ms with it (the opaque pass lost the pane, 0.8 ms, and
  the transparent pass took 1.35 to 1.46 ms). 16 steps drew ragged edges
  in the test image; 32 only slightly smoother ones.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:ssr_transparent}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ssr_transparent}}
```

</div>
</div>

- **Target cameras** don't get them; nor does WebGL2 (like GTAO, they need
  a compute-class device).

## Screen effects

A screen effect is a shader run over the whole lit 3D frame, for looks
that belong to the picture rather than to one surface: under water, heat
haze, a dream blur, sun shafts, outlines. It defines one function:

- `fn effect(p: Pixel) -> vec3<f32>` gives the new light at each pixel,
  from `p.color` (the light there so far, brighter than white where the
  scene is bright), `p.world` and `p.distance` (the nearest solid
  surface and how far it is from the camera), `p.sky` (nothing solid
  there), `p.screen` (in pixels) and `p.uv` (0 to 1 across the screen).

It can read other pixels with `scene_color(screen)` and
`scene_position(screen)`, and everything a material shader reads:
`frame`, the noise helpers, and `material.custom` and the textures of the
material it's given ([values with names](3d-shaders.md#values-with-names) are
easier to read than `custom`). That includes the sun's shadow maps:
`sunlight(world, normal)` says how much sun reaches a point (0 in shadow,
1 lit), so an effect can march along the view ray and add light only where
the sun gets through, for sun shafts in fog or dust. Compute passes can
call it too. Make one with `ctx.gfx.create_effect` or
`ctx.gfx.load_effect` (hot reloaded, like material shaders), and run it by
adding a `ScreenEffect` to `ctx.scene3d.passes.effects`. Effects run in that order, each
on what the one before left, after the transparent models and before
bloom and the [post-processing](#post-processing). `p.world` is the nearest *solid*
surface: transparent models don't count.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:effect}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:effect}}
```

</div>
</div>

Each effect costs one full-screen draw: effects take turns between two
frame buffers, each reading one and writing the other, so the frame is
never copied. A game with no effects doesn't pay for them.

## Details

Measurements, and what was tried and turned down. No game needs them.

### What ambient occlusion costs

Offscreen release measurement on Apple M4 Max (Metal), 1920×1080, a floor and
2,501 boxes, no contact shadows or TAA: full-resolution 4 slices × 8 steps
**2.35 ms**, half-resolution 4 × 8 **0.76 ms**, half-resolution temporal 2 × 4
**0.36 ms** for the two AO passes combined. These are means of the final 20
of 80 frames per mode from the engine GPU timestamp profiler, excluding scene
rendering. They measure cost, not equal image quality; results depend on the
scene and GPU. Reproduce with
`cargo test --release --features gpu-tests --lib ao_gpu_timings_1080p -- --ignored --nocapture`.

### What temporal antialiasing costs

Measured offscreen in release on an Apple M4 Max (Metal) with the rendering
baseline at 2560x1440 and `PONKO_RENDER_TAA=1`: in `static-world` (nothing but
the camera moves) the empty pass took 0.01 to 0.06 ms on average with frames
up to 0.22 ms, and now takes nothing; in `game-like` (vehicles and walkers
moving) it draws, in 0.21 ms. The resolve reads the depth at one sample a
pixel instead of all four: 1.08 ms instead of 1.84 to 2.06 ms in
`static-world`, 1.55 ms instead of 2.36 ms in `game-like` (the same pictures
within the reference images' tolerance; the whole frame's GPU time 10.5 ms
instead of 11.4, and 8.1 instead of 9.0).

Skinned models: measured offscreen in release on an Apple M4 Max (Metal) with the rendering
baseline's `animated` scene (400 figures of 16 joints, every skeleton moving
every frame, 1280x720, `PONKO_RENDER_TAA=1`), against the same build with the
pose history off, on a busy machine: the skinning pass took about 1 ms more
GPU time (fastest frames 0.9 to 1.2 ms without, 2.0 to 2.1 ms with), the
motion pass 0.08 ms, preparing the frame about 0.2 ms more CPU time, and 400
KB more skin matrices were uploaded a frame.

Moving `vertex` functions: measured offscreen in release on an Apple M4 Max (Metal) with the rendering
baseline's `game-like` scene (1280x720, high quality, `PONKO_RENDER_WIND=1`:
30,000 trees swaying in their `vertex` and 4,096 cubes placed from a GPU
buffer that keeps its last frame) on a busy machine, against the same build
with `PONKO_RENDER_VERTEX_MOTION=0`: the motion pass took 0.20 ms instead of
0.05 ms of GPU time with `PONKO_RENDER_TAA=1`, and the frame's CPU time did
not change beyond the run-to-run noise (about 0.08 ms). At low quality (no
TAA, no temporal AO) there is no motion pass and the two builds measure the
same.

### What screen-space reflections cost

A half-resolution full-screen pass after the depth prepass
(each of its pixels stands for a 2x2 block), just after a full-screen
copy of the depth to one 32-bit float a pixel (`reflection depth`: the
trace reads the depth at every step, and reading the multisampled depth
cost more than the copy), and a copy of the opaque image after the
opaque pass. One compute dispatch builds up to four
smaller, depth-aware reflection levels from the trace, starting at
quarter resolution; it reads the depth only where there is something to
filter. The GPU profiler shows them as `reflection depth` (the depth
copy), `screen reflections` (the trace)
and `reflection blur` (on tile-based GPUs the latter overlaps the start
of the opaque pass, which then carries most of its time). A release
offscreen test (`reflection_filter_gpu_cost`, ignored by default), at
1920x1080 on an Apple M4 Max with a glossy floor and an emissive box,
measured about 0.28 ms for the trace and 0.05 ms of frame time for the
levels (frames with and without them, alternated); a scene measurement,
not a bound. The blur by hit distance (above) adds a second, half-size
target to the trace, a half-size pass that fills in the misses' footprint
(`reflection spread`, which waits for the levels' dispatch: that makes
the hits' averages it reads), and one texture read to GTAO's denoise.
Without GTAO, the opaque pass reads the footprint image itself where it
has a texture slot to spare (an 18th, or a 19th with global
illumination, which games ask for where the GPU has them); with only the
default 16, a full-size pass (`reflection mark`, about 0.02 ms) copies it
every frame. `reflection_gpu_cost_at_1080p` (release, ignored by
default; the High and Ultra presets, and High without GTAO with and
without that slot, thin objects off; they are below) measured on an Apple M4 Max on an idle
machine (2026-11-22, three runs within 0.02 ms; frames with and without
reflections alternated): the depth copy 0.06 ms, the trace 0.18 ms in
High, 0.26 ms in High without GTAO and 0.31 ms in Ultra (with GTAO the
trace overlaps GTAO's passes, so its own span is shorter), `reflection
spread` 0.04 to 0.05 ms (0.08 to 0.10 ms under Ultra's GTAO), the blur
0.03 ms (0.07 ms in Ultra), `reflection mark` 0.015 ms, and 0.35 to
0.44 ms of frame time in all with reflections on. On a busy machine
before, the trace had measured 0.32 to 0.38 ms and the frame 0.55 to
0.7 ms more. Before the depth copy the trace read the multisampled depth
and cost 0.44 to 0.62 ms alone with 32 steps; frames alternating the two,
in two scenes, put the copy and the 48-step trace together 0.12 to
0.18 ms below it. Only the trace reads the copy: GTAO and depth of field
measured no faster reading it than the multisampled depth (their reads
stay around their own pixel), temporal antialiasing reads every sample,
and soft particles read the depth once a fragment.
The High and Ultra presets turn SSR on. Memory: the
copy (8 bytes a pixel), the depth copy (4 bytes a pixel), the normals (4
bytes a pixel, see "Normals" above) and one image the opaque pass reads both the
reflections and GTAO from (8 bytes a pixel, plus a quarter of that for
the half-size reflections, plus under 1.8 bytes per full-size pixel for
the filter levels and the image they are made in (with the hits' means beside them), plus 1.5 for the
half-size images of the hits and their footprints). Turning them on also
turns on the solid depth prepass on GPUs that skip it. With `ssr` at 0 none of this is
allocated or drawn.

### Thin objects in reflections: what they cost

Its cost at 2560x1440 (Apple M4 Max, Metal, an idle machine,
2026-11-22, revision `9235ea05`: medians of three runs, each pairing the
trace with the setting off and on in one run, which agreed within
0.03 ms; the coarse depth pass has its own time, which an offscreen test
checks). Over a glossy floor with a box
(`thin_objects_gpu_cost_at_1440p`) and over the four rails
(`thin_objects_gpu_cost_over_rails_at_1440p`):

| 2560x1440 | trace, off | trace, on | coarse depth | on over off | frame, on over off |
|---|---|---|---|---|---|
| High (with GTAO), floor | 0.43 ms | 0.62 ms | 0.03 ms | +0.22 ms | +0.14 ms |
| High without GTAO, floor | 0.44 ms | 0.52 ms | 0.03 ms | +0.11 ms | +0.12 ms |
| rails | 0.36 ms | 0.24 ms | 0.03 ms | -0.09 ms | |

It was on in High at first, on the strength of these scenes: about
0.2 ms at most (0.21 to 0.24 ms in the three idle runs with GTAO,
against a 0.2 ms target; on the busy machine it had measured 0.19 ms;
with GTAO the trace's span is shorter because GTAO's passes run beside
it). The frame grows by less, 0.14 ms. Over the
rails it is cheaper than the trace without it: most of the screen is
skipped in large blocks. A scene with edges everywhere reads the depth
in more blocks, and costs much more: in the bench's eight render scenes
(`crates/ponko_bench/RENDER_SCENES.md`, 1280x720, 4x MSAA, `high`), the
screen reflections pass went from 0.24 to 0.47 ms with the setting off
to 0.34 to 2.31 ms with it on (1.88 ms in the shadow-heavy scene, 2.31
ms among see-through models), and the frame by up to 1.3 ms (up to 27%),
and wgpu made 20 to 23 more allocations a frame to record it. So
`GraphicsQuality::High` leaves it off and only `Ultra` turns it on; to
have it after High, set `ctx.scene3d.post.ssr_thin_objects = true`
after the preset, which makes `ctx.scene3d.quality()` say `None` (custom).

How it got there: the first version of this trace took the trace's own
steps and read the coarse depth along each (0.31 ms more than off at
1920x1080 in High, three cheaper takes on it measured no better). Two
ways to make it cheaper were measured against it, on the scenes of the
thin-object tests at 1920x1080 (the error: the light that differs, as a
share of the reflected light, and each reflection's energy and width
against the first version's), and timed as above:

| Tried | error, rails | error, bars | 1440p floor, High: on over off | rails |
|---|---|---|---|---|
| first version | | | +0.6 ms (one run; +0.92 ms without GTAO, three) | +0.58 ms |
| the Hi-Z march (shipped) | 4.7%; energy 0.94 to 1.0, width 0.90 to 1.0 | 0.04% | +0.19 ms | -0.11 ms |
| the first version at a quarter of the trace's size (4x4 pixels a ray) | 32%; energy 0.86 to 1.29, width 1.03 to 1.21 | 22% | +0.12 ms, and a pass to scale it up | +0.18 ms |

Most of the march's error is a change for the better: the first
version's reflections of the three farther rails were dashed (its
jittered steps missed parts of them), the march's are solid lines; the
nearest rail's reflection is the same. The quarter-size trace costs about
as much as the march and makes the reflections blocky; it was rejected. The march's first try read the
depth a pixel apart, at the same place along every pixel's ray, and lost
whole rows of a rail's reflection where the ray is behind the rail for
less than a pixel (a rail 14 away kept 0.71 of its light); half a pixel
apart keeps 0.99 of it, for the cost above. Memory: the coarse depth,
about 0.3 bytes a full-size pixel.
