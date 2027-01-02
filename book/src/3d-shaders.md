# Shaders of your own

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/shader_values.rs`, `tests/shader_diagnostics.rs`,
> `tests/material_contract.rs`, `tests/readback.rs`,
> `tests/render_pipelines.rs` and the shader, compute and render-target render
> tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in
> the list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

When the settings of a material or the picture don't do what you want, write
it in [WGSL](https://www.w3.org/TR/WGSL/): how a surface looks, what the GPU
works out, and what is drawn into a texture.

| To | Read |
|---|---|
| give a material a shader | [Custom shaders](#custom-shaders) |
| set its values from the game | [Values with names](#values-with-names) |
| fix a shader while the game runs | [Shader errors and reloads](#shader-errors-and-reloads) |
| look up what a shader may read and write | [The shader contract](#the-shader-contract) |
| work something out on the GPU | [Compute passes](#compute-passes), [Reading compute results on the CPU](#reading-compute-results-on-the-cpu) |
| draw with data the GPU made | [GPU buffers and particles](#gpu-buffers-and-particles) |
| add a pass between the engine's | [Custom passes](#custom-passes) |
| a mirror, a security camera, an item icon | [Render targets](#render-targets), [Item icons](#item-icons) |
| an effect over the whole picture | [Screen effects](3d-picture.md#screen-effects) |

## Custom shaders

A material can have its own shader, in [WGSL](https://www.w3.org/TR/WGSL/).
It doesn't have to do everything: it defines one or both of two functions,
and the engine does the rest (lighting, shadows, the depth prepass,
and transparency):

- `fn vertex(v: Vertex) -> Vertex` moves vertices, in world space: wind
  in grass, waves on water. `v.origin` is where the model is, so each
  model can sway or vary on its own.
- `fn ponko_drawn_position(v: Vertex) -> vec3<f32>` (optional) says where the
  camera draws the vertex, in world space, while the surface is still lit,
  fogged and textured where `vertex` put it. Distant scenery uses it to
  slide each vertex along its view ray to just inside the far plane: the
  screen position is the same, the depth keeps it behind everything near,
  and the fog still reads the true distance. Shadow maps draw the vertex
  where it is, and the model is culled by its mesh's bounds where it is:
  grow them (`Graphics::set_mesh_gpu_bounds`) to reach where it is drawn.
  Without it, a vertex is drawn where it is.
- `fn surface(s: Surface) -> Surface` changes each pixel: its `albedo`,
  `alpha`, `normal`, `roughness`, `metallic`, `occlusion` and `emissive`,
  filled in from the material first. It can read `s.world`, `s.uv`,
  `s.uv1` (the mesh's second texture coordinates), `s.color` (the model's
  tint times the vertex color), `s.view` (towards the camera) and
  `s.origin` (where the model is: a height above its base, a color per
  model).

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:shader}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shader}}
```

</div>
</div>

A shader can read:

- `frame.time.x`: seconds the game has run, which stand still in a
  [pause](sim-clock.md#what-a-pause-stops) (`frame.time.y`: since
  the last frame; `frame.time.zw`: the same two for the last drawn frame;
  an `f32`, so after hours it steps in milliseconds: see "Very long
  sessions" in [the simulation clock](sim-clock.md#very-long-sessions)),
  `frame.camera.xyz`, `frame.sun_dir.xyz`,
  `frame.sun_color.rgb`, `frame.sky.rgb` and `frame.ground.rgb`;
- `ponko_elapsed_time_wrapped(period_seconds)`: elapsed seconds within a
  whole-second period, calculated from the split `frame.time_seconds` and
  `frame.time_fraction` clock. Use it for smooth periodic motion in long
  sessions. See [Very long sessions](sim-clock.md#very-long-sessions).
- the wind, in `vertex`: `ponko_sway(v, 1.0)` is the vertex of a tree as the
  built-in shader [moves it](grass.md#trees-and-bushes) (2 is twice as far), and
  `ponko_gust(v.position.xz)` how hard it blows there, about 0 to 1.5, in the
  gusts that run over the grass; `frame.wind[0].xy` is its velocity;
- the [values](#values-with-names) and images you declare;
- without declared ones, `material.custom[0]` to `[3]`: four `vec4`s from
  `MaterialDesc::custom`, and `custom_texture0` and `custom_texture1` from
  `MaterialDesc::custom_textures`;
- the material's own textures,
  with `material_sampler`;
- `custom_array0` to `custom_array2` (`texture_2d_array<f32>`, from
  `MaterialDesc::custom_arrays`): texture arrays, many same-size images
  in one, picked by layer:
  `textureSample(custom_array0, material_sampler, s.uv, 2)`. Make one
  with `ctx.gfx.create_texture_array` or `ctx.gfx.load_texture_array`, as
  `TextureKind::Color` (painted colors) or `TextureKind::Data` (normal
  maps, masks and weights, read as stored). The engine binds the
  [baked lighting](3d-bake.md#baked-lighting) as the third array of materials that
  set none: a shader whose code reads `custom_array2` gets no baked
  light (and, if its material sets no array there, reads the bake's);
- the ground's height, where the game made a terrain height map (not in 0.2.0: on `main`, for 0.3.0):
  `ponko_terrain_height(xz)` (world x, z in; height out), `ponko_terrain_normal(xz)`
  and `ponko_terrain_height_covers(xz)`, in `vertex` and `surface` alike (see
  [Terrain height in a shader](terrain.md#terrain-height-in-a-shader));
- `discard`, for holes. Give the material `Blend::Cutout` with it, so that the
  shadow has them too;
- helpers: `hash2`, `noise2` (smooth value noise) and `fbm2` (five
  octaves of it), as even far from zero as near it, as long as the
  position still tells one pixel from the next;
- `ponko_normal_from_map(texel.xyz)`: the normal in a texel of a normal
  map your shader samples itself, from -1 to 1 (not in 0.2.0: on `main`, for
  0.3.0). Use it instead of `texel.xyz * 2.0 - 1.0`: normal maps marked
  `normal` hold only X and Y in a packaged game, with 0 in blue, and it
  works out Z for them;
- `texture_mip_bias()`: the mip bias the engine samples the material's own
  textures with (see [Temporal upscaling](3d-picture.md#temporal-upscaling)): a
  negative number while the temporal upscaler draws the frame smaller
  than the window, else 0. A shader that samples textures itself can
  pass it on: `textureSampleBias(custom_texture0, material_sampler,
  s.uv, texture_mip_bias())`.

#### Extra material inputs

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Put `// ponko: material inputs` on the first nonempty line of a material
shader to read twelve more per-material vectors in `custom_extra[0]` through
`[11]` and sixteen shared vectors in `custom_globals[0]` through `[15]`.
The original four vectors are still in `material.custom`. Both new blocks
start at zero. Set the shared vectors with `ctx.gfx.set_material_globals`
before drawing the frame. All opted-in material shaders read the same block,
and the last call before drawing supplies the frame's values.

```wgsl
// ponko: material inputs
fn surface(s: Surface) -> Surface {
    var out = s;
    let wetness = clamp(custom_extra[0].x * custom_globals[0].x, 0.0, 1.0);
    out.roughness = mix(s.roughness, 0.1, wetness);
    return out;
}
```

```rust
# use ponko::prelude::*;
# use ponko::render::{MaterialDesc, Shader};
# fn setup(ctx: &mut Ctx, shader: Shader) -> Result<(), Error> {
let inputs = ponko::render::MaterialInputs::default().with_value(0, vec4(0.75, 0.0, 0.0, 0.0));
let material = ctx.gfx.try_create_material(
    MaterialDesc::default().with_shader(shader).with_custom_inputs(inputs),
)?;
let mut weather = [Vec4::ZERO; 16];
weather[0].x = 0.4;
ctx.gfx.set_material_globals(weather);
# let _ = material;
# Ok(())
# }
```

Changing the shared vectors re-uploads 256 bytes and redraws cached
shadow maps (a vertex function may move geometry with them); setting the
same values again costs nothing. Materials whose shader has no directive
are drawn exactly as before: no extra uniform upload and no extra bind
group, whatever the opted-in materials do.

Use `// ponko: material inputs + textures` on that line to also enable
`custom_texture2`, `custom_texture3` and `custom_array3`. Set them through
`MaterialInputs::textures` and `MaterialInputs::array`. Sample them with
`material_sampler`. Empty image slots read white, with a single layer for
the empty array. The texture opt-in needs three more sampled-texture
bindings per shader stage, in addition to the renderer's bindings for the
device. WebGL2 and other devices with a 16-texture limit can use the
uniforms-only directive. On devices with too few slots,
`try_create_material` returns `ErrorKind::Limit` with the required and
available counts. The shader can still be checked by `ponko cook`, which
runs without a device.

| Directive | Adds | WebGL2 and downlevel GPUs |
|---|---|---|
| `// ponko: material inputs` | `custom_extra[0..12]`, `custom_globals[0..16]` | yes |
| `// ponko: material inputs + textures` | the above, `custom_texture2`, `custom_texture3`, `custom_array3` | `ErrorKind::Limit` (16 sampled textures per stage) |

The directive must be the first nonempty line: a comment above it turns
it into an ordinary comment, and the shader then fails to compile where it
reads the new names. The engine and `ponko cook` read it the same way.
Use a new shader handle to change a shader's directive; a hot reload that
changes it is refused and the last good version stays.

For C and C++, use version 6 of `PonkoMaterialDescEx`
(`ponko::material_desc_ex`) with `has_custom_inputs` set and fill
`custom_inputs`. Initialize it with `ponko_material_desc_ex_defaults`
or `ponko::material_desc_ex_of`, then use `ponko_ctx_create_material_ex`
or `ctx.create_material`. Pass a `PonkoMaterialGlobals`
(`ponko::material_globals`) to `ponko_ctx_set_material_globals` or
`ctx.set_material_globals`.

Transparent materials can also see what is behind them, for water,
glass and heat haze. With `s.screen` (the pixel's position on screen, in
pixels):

- `scene_color(screen)` is the lit color of the opaque scene there;
- `scene_position(screen)` is the world position of the opaque surface
  there, and `scene_distance(screen)` its distance from the camera.

Offsetting `screen` bends what shows through (refraction), and comparing
`scene_distance(s.screen)` with the surface's own distance gives how
deep the water is. A frame with such a shader copies the scene once
before its transparent models are drawn; frames without one don't pay
for it.

Read the scene through these helpers. The depth texture behind them,
`scene_depth_texture`, is multisampled except in a browser that has only
WebGL2, where the 3D frame has one sample and it is an ordinary depth texture:
`textureLoad(scene_depth_texture, texel, 0)` works in both (the last argument
is a sample index in one and a mip level in the other), and no other value of
it does. The depth it holds is reverse-Z: 1 at the camera's near plane, 0 at
the far plane and wherever only the sky is; `scene_position` and
`scene_distance` turn it into a position and a distance for you. On OpenGL (WebGL2, and native OpenGL ES) the engine binds it as a
float texture instead, because WebGL2's shading language can't load a texel
of a depth texture: it reads it through a non-filtering sampler there and
rewrites each `textureLoad(scene_depth_texture, ..)` in your shader to that
read, which returns the same depth. OpenGL can't sample the depth the
transparent pass tests against either, so there that pass reads a copy, made
by one full-screen pass in frames with a scene-reading material.

`ctx.gfx.load_shader("shaders/water.wgsl")` loads one from `assets/`; with
hot reload on, saving the file changes the running game. `cargo run
--release --example shaders --features 3d` shows a lake, grass in the
wind and a pattern made in a shader.

### Values with names

Say which values a shader's materials have, right where the code uses them:

```wgsl
/// How wide the white line at the shore is.
var<private> foam_width: f32 = 0.3; // value 0 to 1
/// The colour of deep water.
var<private> deep: vec3f = vec3f(0.05, 0.24, 0.42); // value color
/// Whether it is frozen.
var<private> frozen: bool = false; // value
/// Ripples, light and dark.
var ripples: texture_2d<f32>; // value

fn surface(value: Surface) -> Surface {
    var s = value;
    s.albedo = deep * sample(ripples, s.uv).r;
    return s;
}
```

A line with `// value` at its end is one: its name, its type, what it is when
a material doesn't say, the ends of its slider (`0 to 1`) and, on `///` lines
above it, what it does. A value is an `f32`, `i32`, `bool`, `vec2f`, `vec3f` or
`vec4f`; `// value color` makes a `vec3f` or `vec4f` a colour, written as it
looks on the screen and linear in the code, as all colours there. All together
have room for 16 numbers and two images; `sample(image, uv)` reads an image,
white where a material has none. It works in the shaders of models and sprites
and in screen effects.

The editor shows them as sliders, switches, colours and images in every
material with the shader. A [material file](materials.md) sets them by name in
`params`, and code does too:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, sea: ponko::render::Material, waves: Texture) {
ctx.gfx.set_shader_value(sea, "foam_width", 0.5);
ctx.gfx.set_shader_value(sea, "deep", Color::hex(0x0D3D6B));
ctx.gfx.set_shader_image(sea, "ripples", Some(waves));
# }
```

`ctx.load_material("materials/crate.json")` gives the material of a file, for what
has it in a level: `ctx.gfx.set_shader_value(burning, "gone", 0.5)`.

A material doesn't know which screen effect reads it, so for one of
`passes.effects` or `passes.target_effects` pass the effect itself, which has
both its shader and its material:

```rust
{{#include ../../tests/three.rs:effect_values}}
```

A screen effect of the 2D picture has its values in itself: `wave.params =
ctx.gfx.shader_values(shock).numbers(&[...])` ([effects of your own](drawing.md#effects-of-your-own)).

A name the shader doesn't have, because it was renamed, say, changes nothing
and is told once in the console. So is a value for a material without a
shader. `ctx.gfx.shader_values(shader)` lists what a
shader declares. A change of the default reaches every material that doesn't
set the value itself.

### Shader errors and reloads

A shader that doesn't compile is an error with the compiler's message,
pointing at the line and column in your own file (not in the engine's
code the shader is put together with): `load_shader` and `create_shader`
panic with it, `try_*` and the C API return it. With hot reload on, a
*file* that doesn't compile at load is not fatal: you get its handle, it
draws with a stand-in (the built-in look for a material or
[sprite](drawing.md#blend-modes-and-sprite-shaders) shader, the frame
as it is for a screen effect; a compute pass is skipped), its file stays
watched, and saving a fix loads it. When a reload has an error, the
message is printed and the last good version stays in use.

`ctx.gfx.shader_status()` has all of this as data for each shader, material
shaders, screen effects, compute passes and sprite shaders alike: whether its last
compile or reload worked (`ShaderOutcome`: `Compiled`, `Reloaded`,
`Failed`, `ReloadFailed`), how many edits were reloaded, the frame, and
for an error a `ShaderDiagnostic` with the line and column in your WGSL,
the cause, the compiler's notes, the line of code and the GPU variant
that was compiled. A tool or test can check there that an edit took
effect without reading the log; the `shader_status` MCP tool and the
`shaders.status` control method return the same.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/shader_diagnostics.rs:shader_errors}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shader_errors}}
```

</div>
</div>

In C, `ponko_ctx_shader_status_count` and `ponko_ctx_shader_status`
give a `PonkoShaderStatus` per shader (kind, outcome, reloads, frame,
and the first error's line and column), `ponko_ctx_shader_status_name`
and `ponko_ctx_shader_status_text` its name and its errors as text, and
`ponko_ctx_shader_status_json` everything as JSON.

What is checked, and where:

- **The compiler** (naga) checks every shader on every platform, the
  web included, before anything reaches the GPU. Most mistakes stop here,
  with a line and column. An error in the engine's code around yours
  (usually an unclosed brace, or a `vertex`, `surface`, `effect` or
  `compute` function with the wrong signature) says so
  (`in_engine_code`) and gives the line in the composed shader.
  The engine also refuses, on every platform, what naga accepts and
  browsers don't: operators mixed without the parentheses WGSL asks for,
  as in `a * b ^ c` or `a & b == c`. Write `(a * b) ^ c`.
- **The GPU** checks the pipelines when they're built: a binding no
  layout has, a limit the device lacks. These errors have no line. Each
  shader's pipelines are built in a GPU error scope, so a rejected one is
  an error (`the GPU rejected its pipelines: ...`) instead of breaking
  the device. On native GPUs and WebGL2 the answer comes at once: the
  new pipelines are never used, and on a reload the last good ones stay.
- **In a browser with WebGPU** the GPU answers a frame or so later. The
  new pipelines are used meanwhile; if the GPU rejects them, the next
  frame puts the previous ones back (or the stand-in, for a new shader),
  prints the error and records it in `shader_status` (`Failed`, or
  `ReloadFailed` with the reload no longer counted). In the frames in
  between, the browser may report a validation error in its console and
  skip drawing.
- **Not caught anywhere**: material shader variants built later
  (crossfading LOD levels, buffer-driven instances: see [Building
  pipelines before play](#building-pipelines-before-play)), and a
  screen effect's render target pipeline, built the first time it runs.
  They come from the same checked code, so they rarely fail; if one does
  on the web, the browser reports it in its console. Errors while a frame
  runs (out of memory, a lost device) are not shader errors and aren't
  reported here. On the web, files are watched on the page of [`ponko run
  --web`](web.md#playing-while-you-work) only.

Each shader is one WGSL file: there's no `#include` or `#import` for
your own shader code, so a line number always refers to the file the
shader came from (or to the composed shader when `in_engine_code` is
set).

The renderer builds each material shader into pipelines once and keeps
them in a cache keyed by the shader's code, the GPU features composed
into it, the target formats and the sample count. Shaders made from the
same code share one set of pipelines and compile once; a draw that needs
a variant not built yet (buffer-driven instances, say) builds it
there and then; and a hot reload throws away only the reloaded shader's
pipelines, so every other shader keeps drawing with what it has. A failed
reload throws away nothing. `ctx.gfx.pipeline_stats()` shows what the cache
did: shaders and pipelines alive, hits and misses, how many compiles and
builds there were and how long the slowest took, and how many pipeline
sets reloads invalidated:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let p = ctx.gfx.pipeline_stats();
println!(
    "{} pipelines, {} misses, slowest compile {:.1} ms, {} invalidated",
    p.pipelines, p.misses, p.slowest_compile_ms, p.invalidated
);
# }
```

The same numbers are in `perf_report`'s `render_inspector.pipelines`.

#### Building pipelines before play

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Making a material shader compiles it and builds its plain pipelines at
once: the driver compiles machine code, several milliseconds each, which is
a visible hitch during play. So make the shaders while loading.

The other variants need nothing from you. After each frame the engine looks
at what the loaded content can be drawn with and builds what is missing on
threads of its own, in sight or not: with a `LodGroup` in the world every
material's crossfade, with a mirrored model its mirrored pipelines, the
materials of instance batches and of meshes with a GPU buffer the ones those
draw with, and the same for stencil materials, reflections and held items.
A crossfade that comes before its pipelines are ready draws both levels
without the dither for those few frames. Anything else that is drawn in the
very frame it is made builds its pipelines in that frame, and
`render_stats().pipelines_built` counts every one a frame had to wait for:
0 once a scene has loaded. On the web there is one thread, so frames build
variants when they first draw them.

A loading screen can wait for all of it, and for what the engine can't see
coming (the first `ModelFade` on a shader, the web), by warming every
variant, a slice each frame so a loading bar can move:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
// Before making the shaders: the driver's cache from the last launch.
let _ = ctx.gfx.open_pipeline_cache("cache/pipelines");
// ... make the shaders, then once a frame while loading:
let warm = ctx.gfx.warm_render_pipelines_for(std::time::Duration::from_millis(30));
if warm.done() {
    let _ = ctx.gfx.save_pipeline_cache();
}
# }
```

Warming builds on several threads where the platform has them. To warm
only what play needed instead of every variant, save
`ctx.gfx.pipeline_manifest().to_text()` after playing (or ship it) and
pass the parsed manifest to `ctx.gfx.warm_render_pipelines_from` at the
next launch. The benchmark (`PONKO_BENCH`) prints how many pipelines its
measured frames made (none once everything is warm), and traces
(`PONKO_TRACE`) have `pipelines created` and `pipeline ms` counter tracks.

On Vulkan the file is the driver's pipeline cache. On Direct3D 12 it is
the engine's shader cache, `d3d12-shaders-<vendor>-<device>.bin` in the
same folder: wgpu compiles every pipeline's shaders with DXC each time it
makes one and keeps nothing between launches, which costs a game with a
thousand pipelines minutes of CPU on every start. So on Direct3D 12 the
engine makes the HLSL wgpu would make, compiles it with the same DXC and
keeps the bytecode, and builds the pipelines from it; the next launch
compiles only what is new. Shaders the engine compiled once in a launch
are not compiled again in that launch either. The file is checked when it
is read (a damaged or cut file is ignored and the shaders are compiled
again), names the engine, DXC, adapter and driver it was written for
(another one starts afresh), drops entries unused for eight launches and
stays under 256 MB. `PONKO_DX12_SHADER_CACHE=0` turns it off,
`PONKO_DX12_SHADER_CACHE=log` prints what it did when it is saved. Open
the cache before the first 3D drawing: the 3D renderer's own pipelines
are built from it too. Pipelines whose layout comes from the shader
(`layout: None`), GLSL modules and mesh shaders still go through wgpu, and
with FXC instead of DXC there is no cache. Shader errors are reported
as before: wgpu skips its checks of a shader against the layout and the
targets for bytecode, so the engine makes them first and sends a pipeline
that fails them through wgpu.

Metal, OpenGL and browsers have no saved cache (`open_pipeline_cache`
says `Unsupported` and writes nothing); their drivers keep shader caches
of their own between launches. Shaders are WGSL translated at run time on
every backend.

Custom material hooks can call `punctual_light(s: Surface) -> vec3<f32>`.
It returns linear HDR diffuse plus specular using the surface's world position,
normal, view direction, albedo, metallic and roughness. The built-in `shade`
already adds it; adding it to emissive adds the light a second time. For stylized
uses, copy the surface, change its BRDF fields, and evaluate that copy. The
lower-level `direct_light(s, direction_to_light, radiance)` evaluates the same
BRDF for one light. `sunlight(world, normal)` returns sun shadow visibility
(screen effects and compute passes can call it as well).
It includes light shadows for lights that cast them.

Two calls in `surface` change how the engine lights the pixel, so a
foliage or grass shader can leave the lighting to the engine (the sun,
its shadows and the clouds', the sky's light, bounced light, fog) instead
of computing its own and returning it as `emissive`:

- `ponko_set_translucency(through: vec3<f32>)`: the surface lets `through`
  of the light on its back side reach its front, per color (0 to 1), as a
  thin leaf, blade or sheet of paper does. With the sun behind it the
  shaded side glows (and more toward the viewer looking into the sun), and
  it takes the sky's light from behind it; a shadow on it stops the sun
  through it. Typically the albedo times a share,
  `ponko_set_translucency(out.albedo * 0.6)`. Point and spot lights shine
  through too. The built-in shader does this with
  `MaterialDesc::light_through`, which also holds here until `surface` sets
  its own.
- `ponko_set_specular_occlusion(visible: f32)`: how much of the reflected
  sky and environment reaches the eye, 0 to 1, apart from `occlusion`,
  which darkens the ambient light and the reflection alike. The inside of
  a tree's crown reflects little sky though its leaves still take some of
  its light.

Both count for that pixel only and start from "opaque" and 1 for every
pixel; an unlit surface ignores them.

### The shader contract

What a material shader can rely on, and what it can't change.

**One source, every pass.** The engine compiles the shader once as three
parts: its prelude (the bindings, `Vertex`, `Surface` and the helpers above),
the game's code, then its own entry points. A shader without `vertex` or
`surface` gets one that returns its input unchanged (and one without
`ponko_drawn_position` draws each vertex where it is). The hooks must have
exactly the signatures `fn vertex(v: Vertex) -> Vertex`,
`fn surface(s: Surface) -> Surface` and
`fn ponko_drawn_position(v: Vertex) -> vec3<f32>` (parameter names may differ, and a
trailing comma is allowed). Wrong signatures and engine-owned binding
declarations produce a diagnostic naming the hook, expected rule and fix
at the user's file and line. Hooks are ordinary functions: do not add
`@vertex`, `@fragment` or `@compute` entry-point attributes. The same code runs in every pass and variant: there
are no preprocessor defines. Code that must differ in the shadow maps asks
`drawing_shadows()`, and code that picks its own last-frame values in the
motion pass asks `drawing_last_frame()` (see "Motion of `vertex`" below).

**Bindings.** Every group belongs to the engine; a shader reads them by name
and declares none of its own (its own `@group`/`@binding` would clash).

| Group | What | Names |
|---|---|---|
| 0 | the frame | `frame` (the `Frame` uniform), the sun's and lights' shadow maps, the sky, the point and spot light lists; projected decals, global illumination and the terrain height map (`ponko_terrain_height`, `ponko_terrain_normal`) where the GPU has the texture slots (without one, a material shader that reads the map has it in group 1, in place of `custom_array0`) |
| 1 | the material | `material` (`color`, `emissive`, `params`, `maps`, `custom[0..4]`), `material_sampler`, `base_texture`, `normal_texture`, `orm_texture`, `emissive_texture`, `custom_texture0..1`, `custom_array0..2` |
| 2 | the scene behind | read through `scene_color`, `scene_position`, `scene_distance` (transparent materials only) |
| 3 | GPU buffer | `items: array<vec4<f32>>` for a mesh drawn from a GPU buffer (see [GPU buffers and particles](#gpu-buffers-and-particles)) |

<a id="names-the-engine-reserves"></a>**Names the engine reserves.** The
engine's code and the game's are one WGSL module, and WGSL has one
namespace for it: a function, variable, constant, struct or alias the
engine declares is a name the game's code can't declare as well ("redefinition
of"). So the engine reserves the prefix `ponko_`: every name it has added
to the scope of a game's shader since 0.2.0-rc.1, and every name it adds
from now on, starts with `ponko_` (`ponko_terrain_height`,
`ponko_instance_emissive`, the `ponko_drawn_position` hook...), and a
game's shader doesn't declare names that start with `ponko_` other than
the hooks documented under it. Names the engine already had in scope at
0.2.0-rc.1 (`frame`, `material`, `hash2`, `drawing_shadows`...) stay as they
are. A game's own helpers can use any other name, and a new engine
version won't take it. This holds for every kind of game shader:
material shaders, sprite shaders, sky shaders, screen and target effects
and compute passes, as the engine compiles them and as `ponko cook`
checks them. The one opt-in exception is a material shader whose first
line asks for more inputs (`// ponko: material inputs`), which also gets
the names that directive documents (`custom_extra`, `custom_globals`, and
with textures `custom_texture2`, `custom_texture3`, `custom_array3`).

**Inputs.** `vertex` gets each vertex in world space: `position`, `normal`,
`uv`, `uv1`, `color` (tint times vertex color), `origin` (read-only: changing
it has no effect) and `instance_index` (the element of `items`, for a GPU
buffer mesh). Skinned meshes arrive already posed. `surface` gets the
material's values with its textures applied, and the read-only `world`, `uv`,
`uv1`, `color`, `view`, `screen` and `origin`; the normal is already flipped
on the back of a double-sided surface. The engine clamps `roughness` to 0.03–1
and `metallic` to 0–1 after `surface`. Both hooks can call
`ponko_instance_custom()`, the instance's own `vec4<f32>` (zero unless the
game set one, see [Custom values for material shaders](3d-crowds.md#custom-values-for-material-shaders)),
and `ponko_instance_emissive()`.

**Which hook runs where.**

| Pass | `vertex` | `surface` | Notes |
|---|---|---|---|
| Depth prepass | yes | cut-outs only, for alpha | solid surfaces run no fragment shader there |
| Opaque | yes | yes | lit; decals applied after `surface` |
| Transparent | yes | yes | blended by `alpha`; may read the scene |
| Shadow maps | yes | cut-outs only, for alpha | `drawing_shadows()` is true; transparent surfaces cast none |
| Motion vectors (temporal antialiasing, temporal AO) | yes, twice | no | once as of this frame; once with last frame's transform, pose, `frame.time` and kept `items` |
| Global illumination probes | yes | yes | lit like the opaque pass |

Because the depth, shadow and lit passes all run the same `vertex`, moved
geometry casts shadows where it is drawn and the prepass agrees with it.

**Motion of `vertex`.** The motion-vector pass runs `vertex` twice, and the
difference is the pixel's motion: once as in the other passes, once as of the
last drawn frame. In that second run the model's last transform and pose come
in, `frame.time` reads the last frame's time (`frame.time.zw`, so
`frame.time.x` is the last frame's seconds), and `items[i]` reads element
`i` as it was, for a buffer that keeps its last frame
(`set_gpu_buffer_motion`, see [GPU buffers and
particles](#gpu-buffers-and-particles)). Wind, waves and particles therefore
write their own motion. The engine switches every direct `frame.time` and
`items[..]` read in the game's code, in `vertex` and in the functions it
calls, with the lines unchanged, so errors still point at them; through a
pointer (`&frame.time`) they stay this frame's. Other inputs (`material`
values, textures) are the same in both runs: a shader that animates with
them can ask `drawing_last_frame()`, true only in the second run, and pick
its own last-frame value (`material.custom` can carry both). On the first
frame, after `reset_temporal_history()` and on the frame TAA is turned on,
the last frame's time is this frame's: no motion. `reset_motion(entity)`
drops the model's transform and pose motion, not what its `vertex` adds.

**Variants.** Each shader is built as several pipeline sets, picked per draw;
none changes the shader's code, only how it is drawn:

| Variant | Chosen by | What changes |
|---|---|---|
| one-sided / double-sided | `MaterialDesc::double_sided` | back faces culled, or drawn with the flipped normal |
| plain instances | every ordinary or instanced model | — |
| crossfading instances | a model fading between [levels of detail](3d-quality.md#levels-of-detail) | every pass dithers its pixels |
| shared-instance draws | a mesh drawn from a [GPU buffer](#gpu-buffers-and-particles) | all instances read one model record (no crossfade) |
| mirrored | a scale with one or three negative components, the parents' counted in | triangles face the other way round, so the outside stays the front; built the first time one is drawn |

Inside each set, the blend picks the pipelines: `Blend::Opaque` writes depth
without the shader's fragment part (or with it on GPUs that skip the solid
prepass), `Blend::Cutout` runs `surface` in its depth and shadow passes and
uses alpha to coverage for soft edges, and `Blend::Transparent` draws last,
blended and without depth or shadows. Plain sets are built with the shader;
the others the first time a frame needs them, or all while loading with
`warm_pipelines`. There is no separate unlit or skinned variant: skinned
meshes are posed before drawing and use the same pipelines, and an unlit look
is explicitly selected by setting `s.unlit = true` in `surface`. It returns
`albedo + emissive`, without direct light, specular, ambient, GI or shadows
received. Textures, tint, alpha, decals, fog and tone mapping still apply.
The default is `false`; emissive alone does not disable specular lighting.
Copy the input (`var out = s`) to retain the other fields. Full positional
WGSL `Surface(...)` constructors must include the new boolean after
`emissive`; Rust and native material descriptors retain their layouts.

**Supported feature combinations.** All Cartesian combinations in the first
four rows are supported; lighting never changes alpha or pass selection.

| Feature | Supported values | Working sample |
|---|---|---|
| Alpha | opaque (ignores alpha), cutout (threshold / MSAA coverage), transparent (premultiplied blend) | `material_features` below |
| Faces | one-sided, double-sided (flipped back-face normal) | `material_features` |
| Lighting | lit (default), explicit unlit (`Surface.unlit`) | `material_unlit` |
| Geometry | ordinary entities, skinned entities, ordinary instanced entities, static persistent batches | `material_skin`, `material_instances` |
| LOD | plain or crossfading entities; persistent distance bands select one level | [Levels of detail](3d-quality.md#levels-of-detail) |
| GPU-buffer instances | shared model record, per-element `items` in `vertex`, on storage-capable devices; a shader reading `items` otherwise fails with a located fix, and unsupported setup panics with a fix to use CPU-backed batches/entities | [GPU buffers and particles](#gpu-buffers-and-particles) |
| Skinned + static persistent batch or GPU-buffer draw | unsupported: creation panics with a fix; use `Model` entities with `Skeleton` or `SkinOf` | animated poses require entities |
| Shared-instance + crossfade | shared wins; no crossfade by design | buffer-driven draws never crossfade |

A transparent surface deliberately has no depth, shadow, GI-capture or
velocity draw. Cutout alpha is **not** evaluated in velocity: vectors use
the depth left by the visible surface. Depth and shadow `surface` inputs
have the same interpolated world position, UVs, vertex tint, normal and
material values as color shading. `view` is
`normalize(frame.camera.xyz - world)` using that pass's frame uniform;
use `toward_viewer(world)` for a shadow-aware viewer direction. `screen`
is in that pass's target pixels. Do not read scene-behind helpers there; those
are only meaningful in transparent color shading. Vertex inputs are the
posed world-space values in every pass; in the motion pass's second run they
are the last frame's (see "Motion of `vertex`" above).

The renderer builds one pipeline set per material shader for each
combination of faces (one- or double-sided) and instancing (plain,
crossfading, GPU-buffer shared): six sets. A shader whose `vertex` reads
`frame.time`, `items` or `drawing_last_frame()` (directly or through its
own functions) gets one more pipeline in each set, to draw its models'
motion while they hold still; other shaders don't. Blend chooses a role inside the
set; skinned and unlit do not add sets. Shader identity, target formats,
sample counts and device features are separate parts of the pipeline cache.

These samples are compiled and run by `tests/material_contract.rs`; the GPU
suite tests all alpha × face × lighting combinations with ordinary,
skinned and persistent instanced geometry, with dark/light controls. Save
the WGSL block as `fixtures/shaders/material-unlit.wgsl` beside the Rust
source; `UNLIT` loads exactly that tested shader.

```rust
{{#include ../../tests/material_contract.rs:material_features}}
```

```wgsl
{{#include ../../tests/fixtures/shaders/material-unlit.wgsl:material_unlit}}
```

```rust
{{#include ../../tests/material_contract.rs:material_skin}}
```

```rust
{{#include ../../tests/material_contract.rs:material_instances}}
```

**Moved geometry and culling.** Models are culled (by the camera and by
occlusion culling) with their mesh's bounds at their transform, before
`vertex` runs. A shader that moves vertices further than the mesh's bounds
reach can see them culled while they would be in view. Grow the bounds over
where the shader can put them with `ctx.gfx.set_mesh_gpu_bounds(mesh, center,
radius)` (any mesh, not only GPU buffer ones), and turn occlusion culling off
for large displacements.

```rust
{{#include ../../tests/material_contract.rs:material_displacement}}
```

**C and C++.** `ponko_ctx_create_shader` / `ponko_ctx_load_shader` and C++
`ctx.create_shader` / `ctx.load_shader` accept the same WGSL hooks, including
`Surface.unlit`, with the same binding ownership, feature matrix and pass
limits. Set blend and double-sided in the existing native material descriptor;
no new ABI field is needed for shader-selected unlit. Failed creation is a
shader error (C status / C++ exception), and `shader_status` diagnostics carry
the same source location and fix. File loading with hot reload enabled can
instead return a stand-in handle with failed status until the file is fixed.
Use the existing mesh-bounds API for displacement from either language.
The variant key itself is internal in every language; tools can reason
from the same sides × instancing table. Persistent skinned batches are
unsupported in every language; use entities with evaluated poses.


### A custom shader in a glTF file

A glTF material can carry its custom shader and values itself, so a model
draws with them as it loads, with no code. They are in the material's
`extras`, where an exporter keeps custom properties:

```json
"extras": {
  "ponko:shader": "water.wgsl",
  "ponko:params": [
    { "name": "tint", "type": "color", "value": [0.1, 0.4, 0.8, 1.0] },
    { "name": "speed", "type": "float", "value": 2.0 }
  ]
}
```

The shader's name is relative to the glTF file. The values are those that the
shader [declares](#values-with-names), by name. A shader that declares none
reads them, at most four, as `material.custom[0]` to `[3]`, in their order: a
`float` is `x`, a `vec2` `xy`, a `vec3` `xyz`, a `vec4` or a `color` all four (a
colour without an alpha has 1), and the rest is 0. A shader that doesn't load, or extras that don't fit, are a warning in the
console and the material draws without them; other keys of the extras
stay the game's.

## Compute passes

A compute pass runs a shader on the GPU once per texel of a render
target, every frame, before anything is drawn (or, as a scene compute
pass, once the frame is lit: see [Custom passes](#custom-passes)): for things that live in a
texture and change over time, such as ripples, footprints and tyre tracks
in snow or mud, wet ground drying or spreading fire. ([Fog of war](fog.md)
needs none.) It defines one function:

- `fn compute(c: Cell) -> vec4<f32>` gives the texel's new value, from
  what it holds now (`c.value`, all 0 at first), where it is (`c.pixel`,
  `c.size`, and `c.uv` from 0 to 1) and its neighbours:
  `cell_at(pixel)` reads any texel as it was before this pass.

It also reads `frame` (`frame.time.y` is the frame's seconds) and the
values and textures of the material it's given, as screen effects do, so
the game steers it with `ctx.gfx.update_material`. Make one with
`ctx.gfx.create_compute` or `ctx.gfx.load_compute` (hot reloaded), and run it by
adding a `ComputePass` to `ctx.scene3d.passes.compute`. Passes run in that order;
the same pass twice steps the simulation twice a frame. Materials read the
target as a texture, in the same frame:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:compute}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:compute}}
```

</div>
</div>

`examples/compute.rs` rains on a pond with this, and bends the water's
normals by the heights. Values are 16-bit floats, four per texel. A pass
costs one GPU dispatch and one copy of its target: about 0.04 ms of GPU
time for 512 x 512 on an M4 Max. To get a few numbers of a
simulation back on the CPU, see [Reading compute results on the
CPU](#reading-compute-results-on-the-cpu).

### Compute passes on WebGL2

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Browsers without WebGPU (WebGL2) have no compute shaders. There a texture
compute pass runs as a fragment pass, with the same results: the engine
draws the same `compute` function over a scratch texture the size of the
target, one fragment per texel, reading the target as it was before the
pass, then draws the scratch texture back into the target. The game's code
doesn't change and needs no `cfg`: `examples/compute.rs` rains on its pond
on WebGL2 too. A pass that reads its own neighbours still sees the old
values, a later pass on the same target sees the new ones, mipmapped
targets get their levels, and reading the target back on the CPU works. It
costs one more full-screen draw per pass. A GPU test runs a diffusion both
ways and compares the texels with a CPU reference: the two paths agree
within four 16-bit steps at 1.0 (on an M4 Max, exactly).

For one shader to run on both, `compute` (and what it calls) computes its
one texel from `c`, `cell_at`, `frame`, `material` and the material's
textures, the scene at the scene stage, and plain WGSL. A fragment pass
can't do what only compute shaders do, and a compute shader can't do what
only fragments do, so these are out:

| Not portable | Instead |
|---|---|
| `workgroupBarrier`, `storageBarrier`, `textureBarrier`, `workgroupUniformLoad` | read neighbours with `cell_at`, which sees the target as it was |
| `var<workgroup>`, `var<storage>`, atomics, subgroup and quad operations | per-texel `var` locals, and state in the target |
| `textureStore` | return the texel's value |
| `dpdx`, `dpdy`, `fwidth` | differences of neighbours read with `cell_at` |
| `textureSample`, `textureSampleBias`, `textureSampleCompare` | `textureSampleLevel(t, s, uv, 0.0)`, `textureSampleCompareLevel`, `textureLoad` |
| `discard` | return `c.value` to keep the old value |
| entry points (`@compute`, ...) and bindings (`@group`, `@binding`) of its own | the engine's bindings: `material.custom`, `base_texture`, `custom_texture0..1`, ... |

On WebGL2, making a compute pass that uses one of these returns an
`ErrorKind::Shader` error that names it and points at the line (C and C++:
`ponko_ctx_create_compute` and `ponko_ctx_load_compute` return
`PONKO_INVALID_ARGUMENT`, with the message in `ponko_last_error` and
`PONKO_ERROR_SHADER` from `ponko_last_error_kind`). With compute shaders the pass runs, and the
engine warns once that it won't run on WebGL2. A pass writes one value,
four 16-bit floats per texel, into a render target, which is always
`rgba16float`: a format WebGL2 draws into.

Buffer compute passes (`fn update(i: u32)`) need storage buffers, which
WebGL2 doesn't have: making one there succeeds, so the same game runs,
with a warning that it is skipped; it does nothing, and the rest of the
frame draws as without it.

## Custom passes

A game adds its own GPU work to a 3D frame at a few named stages, each a
list in `Ctx`. There is no render graph to build and no plugin to
register: push an entry onto the stage's list, and it runs every frame,
in list order, until you take it off. A pass can be the only thing in the
3D scene. For example, a screen effect can fill the window without any
models, and a target camera clears its render target even when it sees
no geometry.

The frame runs the stages in this order:

| Stage | List | Runs | Its shader sees |
|---|---|---|---|
| compute | `ctx.scene3d.passes.compute` | before anything is drawn | no scene (`scene_color` is black) |
| target cameras | `ctx.scene3d.passes.target_cameras` | before the main view | the world, from its camera |
| scene compute | `ctx.scene3d.passes.scene_compute` | after the opaque and transparent models and temporal antialiasing | this frame's lit image and depth |
| target effects | `ctx.scene3d.passes.target_effects` | right after the scene compute passes | this frame's lit image and depth |
| screen effects | `ctx.scene3d.passes.effects` | last, before bloom and tone mapping | the frame so far |

A scene compute pass is a `ComputePass` like the ones above (one shader
for both stages; texture or GPU buffer), but it runs once the lit frame is
settled and its shader can call `scene_color(pixel)`, `scene_position(pixel)`
and `scene_distance(pixel)`, where `frame.screen.xy` is the frame's size in
pixels. Unlike a target effect, it keeps its target from frame to frame
(`c.value`) and can write a GPU buffer: a light meter of its own (the
built-in one is [Auto exposure](3d-picture.md#auto-exposure)), a map of what the
camera has seen, particles that bounce off the depth.
`examples/scene_compute.rs` measures the frame's light into a 1x1 target
and a screen effect evens the exposure out with it:

<div class="lang-pair">
<div>

```rust
# fn setup(ctx: &mut Ctx) -> Result<(), ponko::prelude::Error> {
// A running average of the frame's light, in one texel.
let meter = ctx.gfx.try_create_compute("meter", "
    fn compute(c: Cell) -> vec4<f32> {
        let now = dot(scene_color(frame.screen.xy * 0.5), vec3<f32>(0.2126, 0.7152, 0.0722));
        return vec4<f32>(mix(c.value.r, now, 0.05), 0.0, 0.0, 1.0);
    }")?;
let average = ctx.gfx.create_render_target(1, 1);
ctx.scene3d.passes.scene_compute.push(ponko::render::ComputePass::new(meter, average));
// Screen effects (and target effects) read this frame's value; materials
// and the compute stage read last frame's.
# Ok(()) }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:scene_compute}}
```

</div>
</div>

**Who sees what.** Within a frame, a pass that reads a target sees the
result of every pass before it, and last frame's result of the passes
after it (all 0 at first). So a screen effect sampling a scene compute
pass's target sees this frame's value; a material sampling it sees last
frame's, because the models are drawn before the scene stage.

**Resources.** Each entry declares what it writes (its render target or
GPU buffer) and what it reads (the textures of its material, plus the
scene at the later stages). The engine checks those declarations every
frame against the rules the renderer's own passes follow, and skips an
entry that would break one, printing once which entry (its list, its
index and its shader) and which render target:

- A pass can't sample the texture it renders to: a target effect whose
  material samples its own target is skipped.
- A target camera or a target effect replaces all of its target, so it
  can't come after another writer of that target in the same frame: the
  first result would be lost. The target effect is skipped (or, under a
  target camera, the compute pass). Compute passes update their target in
  place, so several of them on one target (in either compute stage, or a
  scene compute pass after a target camera) are a chain, not a hazard.

GPU buffers are always updated in place, in stage and list order.

**Feature gating.** Where the GPU has no compute shaders
(`GpuFeature::Compute` in [What this GPU can do](3d-quality.md#what-this-gpu-can-do);
WebGL2, or `PONKO_GPU_TIER=webgl2`), texture compute passes of both stages
run as fragment passes with the same results (see [Compute passes on
WebGL2](#compute-passes-on-webgl2)), buffer passes do nothing, and the rest
of the frame draws as without them. Target effects and screen effects run
everywhere.

**Cost.** A frame with all these lists empty records none of their steps
and skips the per-frame check, so the standard path pays nothing for
them. Each scene compute pass costs one dispatch (and, for a texture, one
copy of its target), and keeps the scene's depth stored after the opaque
pass, which a GPU that draws in tiles may otherwise skip.

**From C and C++.** `ponko_ctx_set_scene_compute_passes` and
`ponko_ctx_scene_compute_passes` (C++ `set_scene_compute_passes`,
`scene_compute_passes`) take the same `PonkoComputePass` as the compute
stage. `ponko_ctx_set_target_effects` and `ponko_ctx_target_effects` take
`PonkoTargetEffect` (an effect, the render target it writes and an optional
material); in C++, `ponko::target_effect_of(effect, target)` or
`target_effect_of(effect, target, material)` makes one for
`set_target_effects`. A list with a plain texture as a target, or an unknown
shader or material, is refused and leaves the stage as it was.

## Render targets

A render target is a texture a second camera draws the world into, each
frame, before the main view: for mirrors, water that reflects the hills,
a security camera's monitor, a portal. `ctx.gfx.create_render_target(w, h)`
makes one, and a `TargetCamera` in `ctx.scene3d.passes.target_cameras` draws into it.
It is a `RenderTarget`, a [handle kind of its own](handles.md#each-kind-is-its-own-type),
so an image can't be passed where a camera draws; materials read it as a
texture with `target.texture()`. It holds the lit scene with
its sky and fog, in the same HDR light as the frame before tone mapping
(so put it in `emissive`, not `albedo`, to show it as it is). Target
cameras use the main view's shadows and don't draw transparent models.
They do draw particles, trails, lines and 3D text, sorted and facing that
camera (so smoke and sparks show in a mirror or a lake), without
[softness](3d-effects.md#soft-particles), and, when the camera shows layer 0,
[debug drawing](debug-draw.md#in-every-camera)'s 3D lines and depth-tested
labels. A camera whose `particles` is off leaves them
out: `TargetCamera::new(camera, target).with_particles(false)` for a
monitor that should show the room but not the smoke. Its debug drawing has
a flag of its own, the camera's `debug_draw`: `with_debug_draw(true)` shows
it whatever `particles` says, `with_debug_draw(false)` hides it (left at
`None`, it follows `particles`). A target camera made from the main camera
copies its `particles` and `debug_draw` with the rest.

From C and C++ those are the `particles` and `debug_draw` fields of
`PonkoTargetCameraEx` (`ponko::target_camera_ex`, made from a
`PonkoTargetCamera` with `ponko_target_camera_ex_from`) and of
`PonkoCamera3DEx` for the main camera, which also has `occlusion_culling`. A list of them goes to
`ponko_ctx_set_target_cameras_ex`, as pointers so each descriptor can be of its
own version (`ctx.set_target_cameras_ex` in C++); `ponko_ctx_target_camera_ex`
reads one back. C++ also has `ctx.set_target_cameras`, which takes plain
cameras that draw particles and debug drawing as the main camera does.

```cpp
{{#include ../../examples/cpp/guide.cpp:monitor}}
```

`TargetCamera::reflection(camera, target, level)` is the camera for a
level mirror at height `level`: `camera` mirrored below it, drawing only
what's above it (its `clip_plane`, which tilts the camera's near plane
onto the mirror, so it costs nothing). Read it at the screen position
flipped upside down, and update it every frame as the camera moves:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:mirror}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:mirror}}
```

</div>
</div>

Each target camera draws its view again (a depth prepass and the lit
pass), so keep targets small: half the window is plenty for a rippled
lake. It clears and redraws its target every frame, even one with nothing
at all to draw (the target then holds the clear color or the sky, not the
last picture), and whatever the main camera sees. The water kit's planar reflection ([Water](water.md)) is one made
for you: `examples/terrain` fills its valleys with a water-kit lake that
mirrors the hills.

### What a target camera has of its own

A target camera can draw less than the main one, on another background,
with screen effects of its own (and, from Rust, a `cull_rect`: a
rectangle of its view that culling is cropped to, and the cheaper meshes
and shorter reach below):

- **A culling box.** `with_cull_box(min, max)` draws only models that
  reach into that box in the world: a mirror in a bathroom shows the
  bathroom, not the rooms behind its walls that its view also covers.
  Models, LOD groups and terrain tiles are tested one by one (their
  bounding spheres), instance batches by their cells, crowds as a whole;
  particles, lines and the sky are not culled by it. A model the box
  leaves out still casts the main view's shadows.
- **A background.** `with_clear(color)` clears its target to `color`
  instead of the frame's clear color and sky (no sky is drawn behind
  it). `Color::TRANSPARENT` leaves alpha 0 where nothing was drawn, for an
  item icon over a UI panel; the camera's screen effects keep that alpha.
- **Screen effects.** `with_effect(ScreenEffect::new(effect))` runs one
  of your [screen effects](3d-picture.md#screen-effects) over its picture once it is
  drawn, in the order they were added, as `passes.effects` does for the
  main view (with this camera's depth and sky in `Pixel`). The main
  view's effects don't reach target cameras, and a target camera's don't
  reach the main view. The engine's own screen-space and temporal passes
  (anti-aliasing, ambient occlusion, reflections) and the display ones
  (bloom, exposure, tone mapping) stay the main view's: a target holds
  the lit scene in HDR, which the material showing it goes on to light,
  fog and tone map. Your effects keep no history from frame to frame, so
  none is kept per target. An effect whose material reads the camera's
  own target is skipped with a warning: it can't read the picture it is
  writing. Each effect costs one full-screen draw at the target's size,
  plus one copy for an odd number of them.
- **Cheaper meshes (Rust, not in 0.2.0: on `main`, for 0.3.0).** `with_mesh_swaps([(fine, Some(coarse))])`
  (the field `mesh_swaps`) draws `coarse` wherever a model shows `fine`,
  and `(small_plant, None)` leaves those models out: a mirror can show a
  coarser level of each plant, or no small plants at all, while the main
  view draws them as they are. Each mesh is swapped once; models only
  (LOD groups, terrain, instance batches and crowds draw as they are).
  An empty list costs nothing.
- **A shorter reach per layer (Rust).** `with_layer_reach(layers,
  distance)` (the field `layer_reach`) leaves out the models on any of
  those [render layers](viewports.md#a-minimap-with-icons) (`RenderLayers`) whose bounds lie wholly further
  than `distance` from the camera, like per-layer cull distances in other
  engines: a mirror shows the trees near it and leaves the far ones to
  the sky and the fog. Models only, as with the mesh swaps; without it
  the far plane alone limits what the camera draws.
- **Kept ready while hidden (Rust).** The first frame a target camera
  draws collects its view from nothing, and one that draws again after a
  long pause looks at everything that streamed in meanwhile: in a world of
  tens of thousands of models that frame takes several times a normal
  one. Push the camera with `with_collect_only(true)` (the field
  `collect_only`) while it is hidden, for example a reflection whose
  water is out of view: its view is kept up to date with the world but
  not drawn, and the frame it shows costs about what the next one does.
  Pushing it every few frames is enough (its view carries on from what
  changed since); holding its camera still meanwhile saves culling again.

A render target made with `ctx.gfx.create_mipmapped_render_target(w, h)`
has mip levels, each half the one above, so a material showing it small
or far away (a monitor across the room, a reflection on rippled water)
reads smooth colours instead of shimmering. Its levels are made again on
the GPU every frame something writes it, one small pass per level.
Written by a target camera (its effects included), a compute pass or the
CPU, the levels are ready for the main view of the same frame; written
by a target effect or a UI panel, for the next frame's. It costs a third
more memory than a plain target.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:security_screen}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:security_screen}}
```

</div>
</div>

From C and C++ the culling box and background are fields of
`PonkoTargetCameraEx` version 3 (`has_cull_box`, `cull_box_min`,
`cull_box_max`, `has_clear`, `clear`); a version 2 descriptor has
neither. Effects go to `ponko_ctx_set_target_camera_effects` by the
camera's index (`ctx.set_target_camera_effects`), and setting the list of
target cameras again keeps them for a camera drawing into the same target
at the same index. `ponko_ctx_create_mipmapped_render_target` makes a
mipmapped target.

### Item icons

`ctx.gfx.render_icon(mesh, &Icon::new(size))` draws a model once into a
new render target of its own, for an inventory slot, a shop or a
crafting list. The model is framed to fill the icon, seen from
`Icon::from` (above and to the front right, by default) through a narrow
camera, and lit by the scene's sun and sky light. Nothing of the game's
world is in the picture and nothing is added to the world: the model is
drawn from a world of its own, without shadows, fog or other lights.
The picture is tone mapped as the main view is, times `with_exposure`,
on `with_background` (transparent by default, so the UI panel behind it
shows around the model). `with_color` and `with_materials` give it the
colour and part materials a `Model` would have. `with_part` (not in 0.2.0: on `main`, for 0.3.0) (an
`IconPart`: a mesh and where it sits in the main mesh's space) draws
more meshes with it, framed together: `Icon::parts` holds them, Rust
only for now. To print words on a part, `ctx.gfx.text_image(text, font,
px, color)` draws them into an RGBA image for `create_texture`.

The next frame draws the icon before the main view and the UI. A material
on an instance batch or a UI image can show it in that frame, including
the first frame if the icon was made in setup. The target keeps the
picture until you free it (`ctx.free(icon)`). Make icons when a screen
opens or an item is first picked up, not every frame: each one is a
small target camera for that one frame. Without a GPU (headless) the
target is made and stays empty.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:item_icons}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:item_icons}}
```

</div>
</div>

From C and C++ the settings are a versioned `PonkoIcon` (filled by
`ponko_icon_defaults`, `ponko::icon_of` in C++), and the part materials
are arguments of `ponko_ctx_render_icon` (`ctx.render_icon`).

## GPU buffers and particles

A `GpuBuffer` holds a fixed-length array of `vec4<f32>` elements on the GPU.
Create it with a nonzero length and either no initial data (zeroed) or one
value per element. `write_gpu_buffer` replaces a checked range before the next
frame; it is useful for setup and occasional input, without per-particle CPU work.

A buffer compute shader defines `fn update(i: u32)`, reading and writing
`items[i]`. The engine dispatches one invocation per element in workgroups of
64, checking the last group's bounds. `frame` and `material` have the same
uniforms as texture compute, including `frame.time.y` (delta seconds).
`ComputePass::for_buffer` and texture passes share one ordered list; each
finishes before the next begins, before drawing. Invocations within a pass
have no ordering: avoid reading values other invocations write.

<div class="lang-pair">

```rust,no_run
{{#include ../../tests/three.rs:gpu_buffers}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:gpu_buffers}}
```

</div>

`set_mesh_gpu_buffer` binds the same storage as read-only `items` in the mesh's
material shader and draws `count` instances. Read `items[v.instance_index]`
in `vertex`. Every instance is drawn at its entity's transform and tint, like a
normal model: `v.position` arrives already placed there (`v.origin` is the
entity's position), and the shader moves it by what it reads from `items`, in
world axes. A particle emitter therefore follows its entity. The engine
uploads one instance record per entity, shared by all `count` instances, and
draws once per entity, so use one entity per emitter.

The entity is culled by the mesh's bounds, which don't know where the shader
puts the instances. `set_mesh_gpu_bounds(mesh, center, radius)` grows them to
also hold a sphere around the entity (in the entity's space) that covers the
whole simulation; call it again to replace the sphere. Disable occlusion
culling for shader-displaced geometry. Depth and shadow passes use the same
vertex shader. With temporal antialiasing or temporal AO, a moving entity
also writes its motion vector, so the whole effect reprojects with it instead
of trailing. Each element's own motion is tracked once the buffer keeps its
last frame: `set_gpu_buffer_motion(buffer, true)` doubles its memory (the
copy lives after its elements, starting equal to them, so turning it on adds
no motion) and copies the elements there once a frame, after drawing, while
TAA or temporal AO is on. The motion pass then reads each element as of the
last frame. A `write_gpu_buffer` counts as motion from where the last frame
drew the elements; to place them somewhere new without it, write them before
turning the copy on, or reset the temporal history.
`set_gpu_buffer_motion(buffer, false)` frees the copy. Buffers cost no CPU
work per frame.

`free_gpu_buffer` releases a buffer's GPU memory, for effects that come and
go. Its compute passes are removed from the context's list and meshes drawing
from it draw nothing until bound to another buffer. The next buffer made takes
its id, so drop the handle (see [Handles](handles.md)).

On devices without vertex storage buffers (including WebGL2), creating a
material shader that reads `items` returns a located error with a fix, and
`set_mesh_gpu_buffer` panics with the device requirement and CPU-backed
alternatives. Use persistent instance batches or ordinary model entities
instead. Buffer compute passes still skip unsupported devices. Headless
games retain handles and validate writes, so setup code can be tested
without a GPU.

## Reading compute results on the CPU

Compute passes keep their state on the GPU, where shaders read it. When a
game rule needs a few numbers from it ("a house is burning", "62% of the
forest was saved"), ask for them with `ctx.gfx.read_gpu_buffer(buffer,
0..4)` or `ctx.gfx.read_render_target(target, at, size)`. Each returns a
`Readback` at once; the values come later. Each frame,
`ctx.gfx.readback(pending)` gives `None` while the GPU is still working
on it (always on the frame it was asked for), then `Some(Ok(values))`:
one `Vec4` per buffer element, or per texel of the rectangle (row by row
from the top, linear RGBA in half-float precision). The answer stays for
the rest of that frame; on a later frame the handle is used up.

It is asynchronous only, the same on every backend: the engine copies what
was asked for after the frame's passes, and the CPU picks the copy up
without waiting, typically one to three frames later. A read that waited
for the GPU would stall the pipeline on native and can't happen at all in a
browser, so there is no blocking variant. The values are therefore a few
frames old; keep showing the last numbers until the next ones arrive.

**Read a few values, not the whole simulation.** The copy and the staging
memory cost about what is read, so don't read back a 512 x 512 grid each
frame. Reduce it on the GPU first: a second compute pass, after the
simulation's, adds up the grid into a handful of texels (or buffer
elements), and only those are read. Here a 64 x 64 fire grid becomes 16
regions' counts:

<div class="lang-pair">

```rust,no_run
{{#include ../../tests/three.rs:readback}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:readback}}
```

</div>

Staging buffers are kept and reused, so a game reading the same few values
every frame makes no new GPU buffers and no allocations once running.

**Read every result you ask for.** A finished result stays in memory until
the game reads it with `ctx.gfx.readback(pending)`, and reading it is the
only way to free it: there is no `free` for a `Readback`, so the API has one
way to get a result. A game that asks every frame and never reads would
grow without bound. When more than 64 finished results are waiting to be
read, the engine logs one warning per run (to stderr, or the browser's
console) that names `readback` and says to read each result; it never drops
a result silently.

**Not for deterministic simulation.** GPU floating point differs between
adapters and drivers, and the frame an answer arrives on varies, so
readback values must never feed a `sim_system`, a replay, rollback or
lockstep networking (see STABILITY.md, "Determinism"). Use them for
presentation, audio, UI and single-player rules. When the CPU needs the
state for its simulation, run that simulation on the CPU and upload its
texture each frame with `update_texture`; that works everywhere and is
deterministic.

Where nothing runs compute passes, a read fails with
`ErrorKind::Unsupported` on the next frame instead of returning the CPU's
data: in headless runs and builds without a window (so headless tests see
the failure path), and for a `GpuBuffer` on WebGL2, which has no storage
buffers and keeps no GPU copy of the buffer. Render targets (half-float
RGBA) read back on WebGL2 too: the release's browser check reads one back
in Chromium on WebGL2, and a browser whose GPU can't read it gets
`ErrorKind::Unsupported` with a message saying so, never wrong values. A freed or foreign handle, an empty range or one past the end
panics with the fix.
