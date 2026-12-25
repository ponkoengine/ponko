# Models and materials

> **Maturity: [tested](maturity.md).** Game: Shard Grove, played headless by
> `tests/shard_grove.rs`. Tests: `tests/three.rs`, `tests/gltf_scenes.rs`,
> `tests/gltf_extensions.rs`, `tests/mesh_sweep.rs`, `tests/mesh_update.rs`
> and the material render tests. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: offscreen render
> tests, required on Windows (DirectX 12 on the WARP software adapter) and run
> on Linux and macOS only where a GPU is found.

What stands in a 3D scene: models from files, shapes made in code, and what
their surfaces look like. It needs the feature `3d` ([the first scene](3d.md)).

| To | Read |
|---|---|
| load a model or make one in code | [Meshes and materials](#meshes-and-materials) |
| build a mesh while the game runs, a road for instance | [Change a mesh made in code](#change-a-mesh-made-in-code), [Sweep a road over terrain](#sweep-a-road-over-terrain) |
| know what is read from a glTF file | [glTF extensions, lights and cameras](#gltf-extensions-lights-and-cameras) |
| tint a model, or give it several materials | [One mesh, several materials](#one-mesh-several-materials), [Vertex colours](#vertex-colours-and-a-colour-per-model-on-part-of-a-mesh) |
| give a surface bumps, wear or a glow | [Normal maps, ORM maps and glow](#normal-maps-orm-maps-and-glow) |
| car paint, cloth, glass | [Material layers](#material-layers), [Glass and diffuse transmission](#glass-and-diffuse-transmission) |
| keep a material in a file | [Materials as files](materials.md) |

## Meshes and materials

A **material** says how a surface looks: its `color` (and an optional
`texture`), how rough it is (0 is a mirror, 1 is chalk), how `metallic`
(0 for most things, 1 for bare metal) and the light it gives off
(`emissive`). Lighting is physically based, as in glTF, so models made in
Blender look the same here. It can be a [file of its own](materials.md) that
levels name, or made in code.

A **mesh** is triangles with materials. There are three ways to get one:

- **Shapes**: `MeshData::cube(size)`, `cuboid(size)`, `plane(size)`,
  `sphere(radius, segments)`, `capsule(height, radius)`,
  `cylinder(height, radius)`, `cone(height, radius)` and
  `torus(radius, tube)`. They stand around the origin and take the measures
  the colliders take, so picture and body match. In one color each is one
  line, `ctx.gfx.shape(MeshData::capsule(1.8, 0.35), Color::hex(0xF29A4A))`, which
  gives the `Model` to spawn; with a material of your own,
  `ctx.gfx.create_mesh(&data, material)`.
- **Your own triangles**: fill a `MeshData` with positions, indices (three
  per triangle, counter-clockwise from the front) and optionally normals,
  texture coordinates and `colors` (one per corner, multiplying the
  material's color). Normals you leave out are computed. A second set of
  texture coordinates, `uvs1` (glTF's `TEXCOORD_1`), is there for your own
  shaders to read as `v.uv1` and `s.uv1`: texture layers, masks,
  lightmaps. [Baked lighting](3d-bake.md#baked-lighting) reads its lightmaps there;
  `MeshData::generate_lightmap_uvs` makes them for a mesh without them.
  `create_mesh` checks that the data fits together.
- **glTF files**: `ctx.gfx.load_mesh("models/house.glb")` loads a `.glb` (or a
  `.gltf` with its files) from `assets/`, with every mesh in its scene,
  its materials with all their maps (base color, normal, occlusion,
  roughness and metalness, emissive), vertex colors, transparency and
  double-sidedness. Loading the same file again returns the same mesh.
  `load_mesh("models/kit.glb#Wall")` loads one object of a file with many. A
  model in centimeters, one that lies on its back and one long clip to cut are
  put right in a file beside it: see [Import settings](import.md).
  To spawn a file's objects as entities of their own, with colliders,
  lights and components from their custom properties, spawn it as a
  prefab, `ctx.spawn_prefab("levels/yard.glb", vec3(0.0, 0.0, 0.0))`
  ([From Blender to the game](blender.md)).

Meshes and materials are cheap handles: make each one once, at startup,
and spawn as many models of it as you like. A `Model` tint
(`Model::new(mesh).with_color(c)`) multiplies the mesh's colors, so a
thousand cubes can come in a thousand colors from one mesh.

### Models while the game runs

With [hot reload](drawing.md#hot-reload) on (the default in debug builds),
exporting over a model's file changes it in the running game, under the
handles the game already has:

- **`load_mesh` and `load_mesh_levels`**: every `Model`, `LodGroup` and
  instance batch that shows the mesh draws the new one. The file's
  materials are matched by name, so what they look like comes from the
  file again; a shader the game gave one with `update_material` stays.
- **Pictures**, inside the file or next to it: painting over a picture a
  model uses is enough, without exporting the model again.
- **Skeletons and clips** (`load_skeleton`, `load_clips`): a character
  keeps its pose and goes on playing, and the clip it plays is the new one.
  Things attached to a joint stay on the joint of that name.
- **Collision meshes** read from the file (`load_collision_mesh`): every
  collider that uses one gets the new shape.

A level spawned from a glTF file updates by the same export
([From Blender to the game](blender.md#export-again-while-the-game-runs)).

A file that can't be read (half written, or broken) leaves everything as
it was and prints why; the next good export is taken. What the game made
out of a file is its own and stays: a clip changed with a `with_` method
or retargeted to another skeleton, geometry read into a `MeshData`. A clip
that is gone from the file goes on playing as it was, with a line that
names the closest new one, and a `LodGroup` doesn't gain levels the file
didn't have when it was loaded.

### Change a mesh made in code

> **Not in 0.2.x.** On `main`, for 0.3.0.

Geometry that changes as the player works (a road or wall being dragged
out, a selection outline, a preview of what is about to be built, ground
being dug) keeps one mesh and replaces its triangles with
`ctx.gfx.update_mesh(mesh, &data)`. The handle stays valid: every model,
LOD group, shadow mesh and instance batch that shows it draws the new
geometry from the next frame, with shadows, bounds and culling following.

```rust
# use ponko::prelude::*;
use ponko::render::{Mesh, MeshData, SweepOptions};
// Each frame of the drag: sweep the road to the cursor, same mesh.
fn drag(ctx: &mut Ctx, preview: Mesh, from: Vec3, to: Vec3) {
    let profile = [vec2(-2.0, 0.0), vec2(2.0, 0.0)];
    if let Ok(road) = MeshData::sweep(&[from, to], &profile, &SweepOptions::default()) {
        ctx.gfx.update_mesh(preview, &road);
    }
}
```

The new geometry goes where the old was in the shared mesh storage when it
fits and moves when it doesn't, freeing the old place, so updating every
frame uses no new handles and doesn't grow the storage; a new mesh in every
frame of the drag, never freed, does. A frame costs
about what making a new mesh, pointing the model at it and freeing the old
one costs (on an Apple M4 Max, release build: 0.006 ms for the call with
1k triangles, 0.05 ms with 10k, 0.5 ms with 100k, plus the upload in the
next frame), without the bookkeeping. Instance batches that show the mesh
are built again around its new bounds and uploaded whole, at a cost that
grows with their instances, so keep a mesh you change every frame out of
large batches. `try_update_mesh` returns an `Error` instead of panicking:
for data that doesn't fit together, a freed mesh, and meshes that can't
change in place (skinned or morphing meshes, meshes of several materials,
and [resident](streaming.md) ones, which load from their file again after
an eviction).

#### Show it through trees and houses

What the player is placing should not vanish behind a wood or a hill. A
material with `in_front` shows through whatever stands before it:

```rust
# use ponko::prelude::*;
use ponko::render::{InFront, MaterialDesc};
let preview = MaterialDesc::color(Color::hex(0x40D060).with_alpha(0.6))
    .with_unlit(true)
    // A third of its strength where something hides it.
    .with_in_front(InFront::Faint(0.35));
let preview = ctx.gfx.create_material(preview);
```

`InFront::Always` draws it whole everywhere; `InFront::Faint(share)` shows
which part is covered, for a second draw. In C and C++ it is the number
`in_front` of `PonkoMaterialDescEx`: 0 is off, 1 draws it whole, and 0.35 is
`Faint(0.35)`. Such a material is drawn after
everything solid and see-through and before the UI, far to near among its
like, in split screen and through each camera's layers as any other, and in
instance batches too: a row of ghosts while a wall is dragged out. It blends by its
alpha whatever its `blend` says, throws no shadow, and doesn't show in water
or in reflections. A crowd and the view model draw it as an ordinary see-through one, and
[cameras that draw into a texture](3d-shaders.md#render-targets) leave it out, as they
do all see-through surfaces. Occlusion culling rests while the game has such a
material, since it would leave out what is hidden: free the material when
nothing is being placed, if you use both.

### Sweep a road over terrain

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

For roads the player draws, with crossings, bridges and vehicles that find
their way, use a [road network](roads.md).

Use `MeshData::sweep` for solid roads, walls and cables. Give it a path and
a cross-section in local units. For a road, list the profile from left to
right. Set `smooth_path` to round the path through the supplied points, or
leave it off for mitered corners. Smaller sample spacing follows changes
in ground height more closely.

```rust
use ponko::prelude::*;
use ponko::render::{MeshData, SweepOptions};
use ponko::terrain::Heightfield;

let ground = Heightfield::new(&[1., 1., 3., 1., 2., 4., 1., 2., 3.], 32.0);
let sample = |x, z| ground.height_at(x, z);
let options = SweepOptions::default()
    .with_smooth_path(true)
    .with_max_segment_length(0.5)
    .with_uv_scale(0.25) // repeat the road texture every four world units
    .with_height(&sample)
    .with_height_offset(0.03);
let road = MeshData::sweep(
    &[vec3(7., 0., 4.), vec3(9., 0., 15.), vec3(18., 0., 25.)],
    &[vec2(-1.5, 0.), vec2(1.5, 0.)],
    &options,
)?;
# assert!(!road.indices.is_empty());
# Ok::<(), ponko::error::Error>(())
```

`SweepOptions` starts from `Default` and grows with new fields in later
releases, so build it with the `with_*` methods as above. Upload the result
with `ctx.gfx.create_mesh(&road, material)`. The callback
uses the terrain tile's coordinates. For translated tiles, convert XZ to
tile-local coordinates and add the tile's Y translation to the returned
height. Draping samples both edges of the road and its centerline, which
sets the V distance. A missing height returns an error. Add intermediate
profile points to follow cross-slopes between the edges.

U runs across the profile and V follows centerline distance. For a tube,
set `closed_profile` and supply each point once. Use `cap_ends` to seal its
ends, or set `closed_path` to sweep a loop. `hard_edges` keeps the faces of a
polygonal cross-section distinct for lighting. `MeshData::sweep_chunks`
(Rust-only) gives long paths shared normals and continuous UVs at streaming
boundaries. C and C++ build a sweep with `ponko_mesh_data_sweep` and
`ponko::mesh_data::sweep`. In C, `PonkoSweepOptions` is a versioned
descriptor: set `struct_size` and `version` (`PONKO_SWEEP_OPTIONS_VERSION`),
call `ponko_mesh_sweep_defaults`, then change what you need; C++'s
`ponko::sweep_options` does that for you. A native height callback returns
NaN for missing terrain.

#### Colours, banking, tapering and several profiles

> **Not in 0.2.x.** On `main`, for 0.3.0.

A few more `SweepOptions` turn one sweep into a finished road, river bank
or wall:

- `colors`: one vertex colour per profile point (multiplying the
  material's colour), so a grey road with white edge lines is one sweep.
  `path_colors` gives one per path point, blended along the path and
  multiplied with them.
- `roll`: radians per path point, added to `bank`, for a road that banks
  into its curves; `scale` (one `Vec2` per path point) widens or narrows
  the profile (X) and raises or lowers it (Y), for tapering. Both blend
  between the points.

For a path the game has already worked out exactly (transition curves,
superelevation) and that must not be smoothed again, give the frames
yourself: a `SweepFrame` is a position with the directions profile X
(`right`) and Y (`up`) point there, and `MeshData::sweep_along` sweeps
through them as they are. `right.cross(up)` points the way the path goes,
as with the sweep's own frames. Several profiles over one path (a road and
its kerbs, a deck and two parapets) are several `sweep_along` calls over the
same frames, joined with `MeshData::append`. `SweepFrame::along(path,
&options)` samples a path into the frames `sweep` would use, so pieces
swept separately line up exactly, and `sweep_along_chunks` cuts every
piece at the same frames.

A bend of radius 40 m, banked into the curve, with white edge lines and a
kerb along its inner edge:

```rust
{{#include ../../tests/mesh_sweep.rs:banked_road}}
```

The new options, `SweepFrame`, `sweep_along` and `append` are Rust-only for
now; the C and C++ sweep has the options listed above.

### glTF extensions, lights and cameras

Exporters add to core glTF with extensions. These are the ones the loader
reads:

| Extension | What you get |
|---|---|
| `KHR_lights_punctual` | Point, spot and directional lights, from `ctx.gfx.load_lights(path)` |
| `KHR_texture_transform` | Moved, turned and scaled textures (`MaterialDesc::texture_transform`, applied as the model is drawn), and the choice of texture coordinate set |
| `KHR_materials_emissive_strength` | Glow brighter than the emissive color alone |
| `KHR_mesh_quantization` | Positions, normals, texture coordinates and morph targets stored as small integers |
| `EXT_meshopt_compression`, `KHR_meshopt_compression` | Compressed geometry (as gltfpack writes it), with the `gltf-meshopt` feature |
| `KHR_draco_mesh_compression` | Compressed geometry (as Blender's exporter writes it), with the `gltf-draco` feature |
| `KHR_materials_transmission` | [Glass and other transmitting materials](#glass-and-diffuse-transmission) with screen-space refraction and reflections |
| `KHR_materials_dispersion` | Three-channel dispersion in a volume |
| `KHR_materials_diffuse_transmission` | Backlit foliage, thin ceramics and similar surfaces |
| `KHR_materials_volume_scatter`, `KHR_materials_scatter` | Draft scatter extensions drawn with approximate surface lighting |
| `KHR_texture_basisu` | KTX2 textures, with the `compressed-textures` feature: kept as GPU blocks when the GPU has their format (BC7, BC5 and BC4 from [`ponko cook`](packaging.md#cooking-assets-ponko-cook)), else decoded to RGBA8; UASTC with `basis-universal` too (ETC1S files fail with a message saying so) |
| `EXT_texture_webp` | WebP textures, with the `image-webp` feature |
| `MSFT_texture_dds` | DDS textures of BCn blocks, with the `compressed-textures` feature, uploaded as KTX2 ones are |
| `MSFT_lod` | A node's cheaper versions, read as [levels of detail](3d-quality.md#models-of-several-parts) by `load_mesh_levels` (not in files with skins or clips) |
| `EXT_mesh_gpu_instancing` | A node drawn once per instance, each with its own translation, rotation and scale (each instance is a copy of the mesh in the model) |
| `KHR_materials_pbrSpecularGlossiness` | The retired specular-glossiness materials, approximated: the diffuse color and texture as the base color, the glossiness as roughness (a warning says so) |
| `KHR_materials_unlit` | Materials drawn in their own color, without lighting (`MaterialDesc::unlit`) |
| `KHR_materials_clearcoat`, `_sheen`, `_specular`, `_ior`, `_anisotropy`, `_iridescence` | [Material layers](#material-layers): clear coat with its own normal map, cloth sheen, specular strength and color, index of refraction, stretched highlights and thin-film colors, with their maps |
| `KHR_node_visibility` | Hidden nodes: a node marked invisible is left out with everything under it, meshes and lights. One whose visibility an animation keys loads hidden and shows when the clip says ([Animated visibility and materials](3d-animation.md#animated-visibility-and-materials)) |
| `KHR_animation_pointer` | Animations of node visibility, material values and texture transforms, and node translation, rotation and scale through a pointer: see [Animated visibility and materials](3d-animation.md#animated-visibility-and-materials) |
| `KHR_materials_volume` | Thickness and distance-dependent absorption in a transmitting material |

Cameras are core glTF: `ctx.gfx.load_cameras(path)` returns them.
Triangles, triangle strips and triangle fans are drawn; points and lines
aren't. How well-known sample files load and look is in
[Well-known content](known-content.md).

A file that *requires* an extension the loader doesn't read fails to load
with an error naming the extension, or the cargo feature to turn on. One it only
*uses* loads without it, and a warning names it and what is lost. A
meshopt file or a texture with a KTX2 or WebP image still
loads without its feature when the file carries uncompressed fallback data
or images.

The renderer samples all of a material's maps with one set of texture
coordinates, so a texture transform is applied to the coordinates as the
file loads (`load_mesh_data` gives them moved). When a material's
textures ask for different transforms, all of them follow the first
(base color first) and a warning says so. `gltf-meshopt` builds
meshoptimizer's C++ decoder, so it needs a C++ compiler, and the web build
leaves it out: there a meshopt file loads only from its fallback data.
`gltf-draco` is written in Rust and works on the web as well. Draco rounds
positions, normals and texture coordinates a little, to the bits chosen in the
exporter.

Lights and cameras come relative to the model, as the file places them.
For a glTF preview, `scene3d.light_gltf` places the file's lights, chooses
the hue-preserving tone curve, and supplies a procedural neutral studio
when there is no scene environment. A preview can load its own panorama
or cubemap first. It can keep a flat background by turning off the
atmosphere.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) -> Result<(), Error> {
use ponko::render::Model;
let at = ponko::d3::Transform::at(vec3(0.0, 0.0, -10.0));
let path = "models/house.glb";
ctx.world.spawn((at, Model::new(ctx.gfx.try_load_mesh(path)?)));
ctx.scene3d.sky.atmosphere = false;
// Choose EV100 for the photographed lighting. glTF stores no camera exposure.
let lights = ctx.gfx.try_load_lights(path)?;
let _spawned = ctx.scene3d.light_gltf(&mut ctx.world, &lights, &at, 8.0);
if let Some(shot) = ctx.gfx.try_load_cameras(path)?.first() {
    shot.apply(&mut ctx.scene3d.camera, &at);
}
# Ok(()) }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:gltf_preview}}
```

</div>
</div>

A directional light uses lux. Points and spots use candela, inverse-square
falloff in metres and a fade at their range. `ModelLight::place_exposed`
converts both kinds of units with `1 / (1.2 × 2^EV100)` before shading,
so a 4 lux sun and a 1 candela lamp half a metre away give the same
illuminance on a surface facing them. The file's directional light becomes
the scene sun. For example, EV100 9 maps a 512 lux sun to about 0.83 in
engine units. Each additional stop halves the incoming light. The preview
exposure is applied at placement and affects the file's punctual lights.
Use `Post::exposure` to adjust the whole HDR picture, including emission
and the environment. `Tonemap::HuePreserving` rolls off bright emission
while retaining its channel ratios.

For game-authored lighting, `Lighting::sun_intensity` keeps its engine units.
`ModelLight::spawn` keeps the original point and spot behavior with
candela divided by 683 and softened falloff inside one world unit.
`load_lights` gives a practical cutoff for a local light with no authored
range; `place_exposed` moves it out to where the exposed light has faded,
so a low EV100 doesn't cut the light short. Point and spot lights from files cast no shadows until you turn
`shadows` on. Loading meshes by itself does not change scene lighting.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let at = ponko::d3::Transform::at(vec3(0.0, 0.0, -10.0));
if let Some(shot) = ctx.gfx.load_cameras("models/house.glb").first() {
    shot.apply(&mut ctx.scene3d.camera, &at);
}
for light in ctx.gfx.load_lights("models/house.glb") {
    light.spawn(&mut ctx.world, &at); // `None` for a sun: that is the scene's lighting
}
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:model_cameras}}
```

</div>
</div>

In C: `ponko_ctx_load_lights`, `ponko_ctx_load_cameras`,
`ponko_ctx_spawn_light` and `ponko_model_camera_apply`. The same tone curve
is `PonkoPost.tonemap = 4`; `ponko_ctx_light_gltf` (`ctx::light_gltf`) takes
the file's path and returns the point and spot lights it placed, and
`ponko_ctx_place_light_exposed` (`ctx::place_light_exposed`) places one
`PonkoModelLight` with the same EV100 conversion.

### One mesh, several materials

To draw a mesh with another material altogether, add a `ModelMaterial`:
`(d3::Transform::default(), Model::new(rock), ModelMaterial(wet))` draws the
rock's triangles with `wet` instead of the materials it was made or loaded
with, without a second copy of the mesh. Models that share a mesh and a
material are still drawn together. It works on every kind of model: plain
ones, skinned ones (on the entity with the `Skeleton`, or on a model that
borrows one with `SkinOf`), morphing ones, the renderers of a `LodGroup`
and the levels of a `TerrainTile`. A separate `ShadowMesh` keeps its own
materials.

A mesh from a file often has several parts, each with its material (the
walls and the roof of a house). `ModelMaterials::new(&[("roof", rust)])`
changes only the parts it lists, by the names their materials have in the
file, so the next export keeps it; the other parts keep the `ModelMaterial`,
or without one their own. `ctx.gfx.mesh_parts(mesh)` lists the names. A part
without one goes by its number, `&[(1, rust)]`, from 0 in the order the
file's nodes use the materials: a node, then its children, top to bottom. A part listed twice takes the
last, and a part the mesh doesn't have is ignored.

For a mesh whose look always comes from its models,
`ctx.gfx.create_plain_mesh(&data)` makes one with no material of its own: it
is `create_mesh` with `ctx.gfx.default_material()`, plain white.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:model_material}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:model_material}}
```

</div>
</div>

In C++ (and C: `ponko_ctx_set_model_material`,
`ponko_ctx_set_model_part_materials`) they are calls on the context, as the
components aren't plain data; `clear_model_material(e)` and an empty part
list take them off, `model_material(e)` and `model_part_materials(e)` read
them back. Parts go by their numbers there; `mesh_part(mesh, "roof")` finds
one.

Scene files name a [material file](materials.md), an image to cover the
model with, or a material of a model file by its name in it (or its number,
when the name is empty or used twice):

```json
"ModelMaterial": { "file": "materials/stone.json" },
"ModelMaterials": { "parts": [
  { "part": "walls", "texture": "bricks.png" },
  { "part": "roof", "mesh": "models/house.glb", "material": "walls" }
] }
```

Loading the scene loads the named files first. A material made in code
(`create_material`) has no file to name, like a mesh made in code: such an
override is left out of the file, and the game adds it again after loading.

### Vertex colours, and a colour per model on part of a mesh

A mesh's vertex colours (`MeshData::colors`, glTF's `COLOR_0`) multiply its
material's colour, corner by corner. They are kept as half floats, so red,
green and blue may go above 1 (up to 65504): an imported mesh that lights
a strip or a panel with colours of 2 or 3 keeps that brightness instead of
stopping at white. Alpha stays from 0 to 1. A corner on the GPU takes 48
bytes; drawing millions of corners a frame measured no slower than with
8-bit colours (44 bytes), the extra cost is the memory.

To colour only part of a mesh, model by model (the shirts of a crowd, the
paint of cars, the team colour on a uniform), mark that part in the
vertex colours' alpha, 1 where the colour goes and 0 where it doesn't, and
give the material `with_masked_tint(true)`. The model's colour
(`Model::with_color`) then tints only as far as that alpha says, and one
mesh and one material serve every colour, so the models still draw
together. With a masked tint the vertex colour's alpha is that mask, not
opacity: the model colour's alpha still fades the whole model, and the
vertex colours' red, green and blue still multiply everywhere. To swap a
whole part's material instead, use `ModelMaterials` (above).

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:masked_tint}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:masked_tint}}
```

</div>
</div>

From C and C++ the flag is `masked_tint` in `PonkoMaterialDescEx`
version 2 (`ponko_ctx_create_material_ex`, `ctx.create_material` with a
`material_desc_ex`).

### Stencil

A material can test and change the stencil, an 8-bit value per pixel, with
`MaterialDesc::stencil`: masks, portals, outlines, or see-through surfaces
that blend only once where they overlap. `Stencil::mark(r)` writes `r`
wherever the material draws, `Stencil::inside(r)` and `Stencil::outside(r)`
draw only where the stencil holds `r` or doesn't, and `Stencil::once(r)`
draws each pixel at most once. For anything else, set the compare and the
fail, depth-fail and pass operations of each face (`front`, `back`), the
reference and the read and write masks yourself.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:stencil}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:stencil}}
```

</div>
</div>

The stencil starts at 0 every frame, and the test runs where the material
draws its color, for the main camera, target cameras and first-person
[held items](3d-camera.md#held-items-in-first-person); shadow maps and global
illumination's views ignore it. Drawing order matters to a stencil:

- solid stencil materials skip the depth prepass and draw after every solid
  material without one, lowest `order` first, writing their own depth, so a
  pixel failing their test shows what is behind it. Screen-space ambient
  occlusion, reflections and motion vectors read the prepass's depth and
  don't see them; instance batches draw them in their own order;
- cut-out ones keep their prepass, so a pixel failing their test shows the
  background;
- transparent ones draw far to near with the other transparent surfaces.
  They write the stencil too while a transparent material that reads the
  scene behind it is on screen, at the cost of one copy of the scene depth
  in those frames (on WebGL2 and OpenGL ES that pass tests the stencil
  without writing it).

A scene with no stencil material draws exactly as before: the depth target
gets its stencil bits only when the first one is made, and keeps them. From C,
`ponko_ctx_create_material_with_stencil` and
`ponko_ctx_update_material_with_stencil` take a `PonkoStencil` (start from
`ponko_stencil_once`, `_mark`, `_inside` or `_outside`); in C++,
`ctx.create_material(desc, stencil)`. The `stencil` example shows both
effects.

## Normal maps, ORM maps and glow

Besides `texture`, a `MaterialDesc` takes the maps that glTF models come
with:

- `normal_map`: surface detail (bumps, grooves, bricks) as tangent-space
  normals, as glTF has them (OpenGL style, green up): red leans the surface
  toward where the texture coordinate u grows, green up the image (toward
  smaller v), blue out of the surface. The shader works the directions out
  from the texture coordinates, so models need no tangents (a file's
  `TANGENT` attribute isn't read) and mirrored or turned coordinates work.
  `normal_strength` scales it.
- `orm_map`: ambient occlusion in red, roughness in green and metallic in
  blue, multiplying `roughness` and `metallic`.
- `emissive_map`: multiplies `emissive`.

A texture gets mipmaps (smaller copies of itself) the first time a
material uses it, so it stays smooth far away and at a slant instead of
shimmering. Sprites drawing the same texture still use it at full size.

Material textures take a quarter of the video memory or less as
[compressed textures](drawing.md#compressed-textures): `.ktx2` files that
`ponko textures` makes from your images, with their mipmaps made ahead of
time. Mark normal maps `normal` and ORM maps `linear` in its
`textures.json` for the best quality (unmarked ones draw right too); a BC5
normal map keeps X and Y, and the shader rebuilds Z.

Materials are solid by default (`Blend::Opaque`), whatever their alpha.
`blend: Blend::Cutout` cuts out the pixels whose alpha is below 0.5
(leaves, fences, grass cards), in their shadows too. The edge of the cut
is smoothed with the multisampling (alpha to coverage): the alpha is
sharpened to a ramp about a pixel wide around 0.5, and each pixel keeps as
many of its samples as that says, so leaves and wire fences don't stair-step
or shimmer. Shadows keep the hard cut. It costs more, as the
material's shader then also runs for hidden pixels and shadows, so keep it
for materials with holes. `blend: Blend::Transparent` makes a material
see-through by its alpha (glass, water); `Blend::Additive` adds the material's
light to what is behind it instead (flames, flashes, glows: black adds
nothing, alpha scales it). Both are drawn after everything solid and
cast no shadows. They are sorted far to near by each model's distance, and
the particles go in the same order: a particle behind a pane of glass is
drawn before the pane and takes its tint, one in front is drawn over it
(additive particles too: an additive emitter goes in whole, at its
centre's depth). Ribbons, lines (`Trail` and `Line`) and the instances of
see-through [instance batches](3d-crowds.md#gpu-driven-instances) go in the same order,
each by its own depth (see [One far-to-near list](#one-far-to-near-list)
below). Crowds and GPU-driven see-through batches, which have no order the
CPU knows, follow the last see-through model, and 3D text comes last. A
model's own triangles keep their order. So two see-through models that cross each other, or the
halves of one model (crossed cards, multi-pane glass), can show in the
wrong order (see below). `double_sided: true` draws the back of each triangle too
(leaves, cloth). `ctx.gfx.update_material(material, desc)` changes a material
while the game runs.

### Texture transforms

`MaterialDesc::texture_transform` sets the shared scale, rotation, and
offset for all maps. A built-in material can override it for an individual
`TextureMap`. A map can also select the mesh's secondary coordinates
through `texture_transform_overrides.set_uv1`.

```rust
# use ponko::prelude::*;
use ponko::render::{MaterialDesc, TextureMap, TextureTransform};

let desc = MaterialDesc::default().with_map_texture_transform(
    TextureMap::Emissive,
    TextureTransform::IDENTITY.with_offset(vec2(0.5, 0.0)),
);
# let _ = desc;
```

glTF imports each supported texture's `KHR_texture_transform` and
`KHR_animation_pointer` keys its offset, rotation, or scale independently.
The renderer packs up to four distinct transforms and uses the first for
any further distinct transform. The loader names the maps that fall back.
Mixed coordinate sets use the mesh's primary set and `TEXCOORD_1`.
When every texture uses the same set, glTF imports that set as primary.

C and C++ use `PonkoMaterialDescEx` version 5. After initializing defaults
with `ponko_material_desc_ex_defaults` or `ponko::material_desc_ex_of`,
set `texture_transform` for the shared value. For an emissive override,
fill `texture_transform_overrides.transforms[PONKO_TEXTURE_MAP_EMISSIVE]`
and set the corresponding bit in `transform_mask`. The same bit in
`uv1_mask` selects secondary coordinates.

### Material layers

`MaterialDesc::layers` adds layers over the surface, as glTF's material
extensions describe them (a glTF file's materials get them as they load):

- **clear coat** (`with_clearcoat(amount, roughness)`): a clear varnish
  with its own highlight over the base (car paint, lacquered wood), with an
  optional normal map of its own;
- **sheen** (`with_sheen(color, roughness)`): the soft glow of cloth and
  velvet at grazing angles;
- **specular** (`with_specular(strength, color)`, `with_ior(ior)`): how
  strongly a non-metal reflects, and in which tint;
- **anisotropy** (`with_anisotropy(strength, rotation)`): highlights
  stretched along a direction (brushed metal, hair, vinyl records);
- **iridescence** (`with_iridescence(amount, ior, thickness)`): the colors
  of a thin film (soap bubbles, oil, beetles).

```rust
# use ponko::prelude::*;
use ponko::render::{MaterialDesc, MaterialLayers};
# fn f(ctx: &mut Ctx) {
let paint = ctx.gfx.create_material(
    MaterialDesc::color(Color::rgb(0.6, 0.05, 0.05)).with_layers(MaterialLayers::NONE.with_clearcoat(1.0, 0.05)),
);
let velvet = ctx.gfx.create_material(
    MaterialDesc::color(Color::rgb(0.2, 0.0, 0.1))
        .with_layers(MaterialLayers::NONE.with_sheen(Color::rgb(1.0, 0.6, 0.8), 0.4)),
);
# let _ = (paint, velvet);
# }
```

Each layer has maps, read in glTF's channels; a material reads at most two
distinct images for its layers (one image can hold several maps), and a
glTF material with more keeps the first two with a warning. Layers cost
nothing when unused: a material with any layer on draws with a build of the
built-in shader that has them, and every other material keeps the plain
build. They need the built-in shader, so a material with a custom shader
and layers is refused. `MaterialDesc::unlit` draws a material in its color
and glow alone, without light or shadow.

### Glass and diffuse transmission

Use `MaterialLayers::with_transmission` on a built-in material. Clear
transmission keeps the surface's reflection and highlights. Alpha still
controls coverage through `Blend`. A zero thickness describes a thin wall.
A nonzero thickness bends the view ray using the layer's IOR and tints
transmitted light using the distance it travels in the medium.

```rust
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MaterialLayers, Transmission};

let glass = MaterialDesc::color(Color::WHITE)
    .with_roughness(0.12)
    .with_layers(MaterialLayers::NONE.with_ior(1.45).with_transmission(
        Transmission::new(1.0).with_volume(0.15, 3.0, Color::rgb(0.7, 0.9, 0.8)),
    ));
```

A material with a transmission factor is drawn with the see-through
surfaces, whatever its `Blend`; its alpha still decides coverage. When
such a material is in the camera's draw list, the renderer copies the
opaque HDR image once before drawing see-through surfaces, with a mip
chain that rough glass reads blurred. Without glass in view there is no
copy and no mip pass. Static batches and crowds culled on the GPU ask
for the copy whenever they may draw glass, before culling decides.

The copy holds opaque geometry and the sky. Glass doesn't see other
see-through surfaces through it, however they are sorted. A ray that
leaves the picture, and glass in a render-target camera or a reflection
capture, read the scene's environment and probes instead. On WebGL2 the copy has a single level, so rough glass is not
blurred.

A volume's thickness (scaled by the green channel of its thickness map)
is in mesh units and follows the model's scale; scaling that differs
along the axes is approximated along the surface normal. glTF files
loaded as one mesh have the node's scale applied. Dispersion samples
three nearby indices of refraction, one per color channel.

Diffuse transmission adds light from behind the surface (the sun, local
lights and the environment) and needs no copy. The glTF scatter drafts
add a broad surface lobe for scattered light; a draft volume with a
scatter tint and no finite attenuation distance gives the lobe half of
the transmitted light. The renderer shades the surface and samples the
opaque picture: it doesn't follow light inside the medium, between
nearby points or into the medium's own shadow.

From C and C++, glass is the `transmission` field of
`PonkoMaterialDescEx` version 4 (`ponko::material_desc_ex`, with
`material_transmission` for the field's type). It holds the factor, the
volume (`thickness`, `attenuation_distance`, `attenuation_color`),
`dispersion`, diffuse transmission (`diffuse`, `diffuse_color`), scatter
(`scatter`, `scatter_color`, `scatter_anisotropy`) and the six maps with
their `has_*` flags, in the channels the Rust docs describe. A descriptor
starts from `ponko_material_desc_ex_defaults` (`material_desc_ex_of` in
C++), which sets transmission off with a clear medium. The maps count
towards the material's two distinct layer images, and a value out of range
is refused with `PONKO_INVALID_ARGUMENT` (a `ponko::error` in C++).
Imported glTF materials keep their transmission whichever way they load.

<div class="lang-pair">
<div>

```c
{{#include ../../examples/cpp/guide.c:glass_c}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:glass}}
```

</div>
</div>

### One far-to-near list

Everything see-through the camera draws is one list, far to near by view
depth: the models, the instances of see-through batches that are sorted
on the CPU, ribbons, lines and particles. Each kind keeps its own order
(a batch's instances far to near, the particles of all emitters far to
near), and wherever one is farther than the next model it is drawn
first. At equal depth models come first, then batch instances, ribbons
and lines, then particles. So a ribbon or a particle between two panes of
glass, whether the panes are models or instances of one batch, is tinted
by the far pane and dimmed by the near one.

Strict far-to-near order would switch material and mesh at almost every
model when several see-through meshes are mixed. Order only matters where
two draws cover the same pixels, so the list draws a model early, right
after an earlier model of the same mesh, when its screen rectangle
overlaps none of the draws it moves past; the two then share one
instanced draw. A model's rectangle is where its mesh's box, turned and
placed by the model, and its bounding sphere both land on screen, a
couple of pixels wider: a thin bar or a flat pane gets a rectangle around
itself instead of around a ball as wide as it is long. A particle's is
around its quad, a ribbon's or line's around its corners.

Particles, ribbons and lines move the same way: the next particle (or
ribbon, or line) joins the draw before it when it overlaps none of what
it moves past. Additive ones (`ParticleBlend::Additive`) move past each
other even where they overlap, because light adds up the same in either
order; an additive glow still never passes a see-through model it
overlaps, since the model would dim it. The list looks up to 32 entries
ahead, never moves anything past a batch or across the last model or
batch (the batches and crowds with no order of their own are drawn
there), and leaves some models where they are: skinned ones, ones drawn
from a GPU buffer, ones whose shader has a `vertex` function (it can move
their corners anywhere), and meshes with more than one see-through part.
The picture is the same as strictly far to near, to the byte (additive
draws: up to the rounding of their sums): two draws that share no pixel
blend the same in either order.

C and C++ games get all of this without calling anything: the list is
the renderer's.

**What sorting can't do.** Models that cross each other, and crossed cards or
panes in one mesh, show the wrong half in front from some side. Build panes
of glass that cross as separate models, cut where they cross, and draw leaves
with `Blend::Cutout`, which needs no order. Two other ways were measured and
turned down: [order-independent
transparency](#order-independent-transparency-measured-not-shipped) and
[sorting a model's own
triangles](#a-models-own-triangles-measured-not-shipped).

## Details

Measurements, and what was tried and turned down. No game needs them.

### What the far-to-near list saves

The frame statistics count it: `render_inspector.counts.state_changes` is
every pipeline, bind group, vertex and index buffer the 3D passes set
(now including the particles, ribbons, lines and text), and
`counts.see_through_changes` the part the see-through list set, with its
draws. In the benchmark's `alpha-heavy` scene (4,000 see-through panes,
boxes and spheres of 8 meshes in a dense cluster, drawn at 96 x 64)
grouping cuts the list's draws from 3,480 to 2,480 a frame and its bind
groups from 3,481 to 2,481 (one pipeline either way); in a grid of small
models that don't overlap, 36 draws become 5. The turned boxes take the
`alpha-heavy` scene further, to 2,150 draws and 2,151 bind groups (from
2,480 and 2,481 with the bounding spheres), and 42 thin bars at the
edges of the view from 15 draws to 4. It is a little faster too: at
1280 x 720 on an idle Apple M4 Max (2026-11-22, revision `9235ea05`, three
runs of three rounds, the ways taking turns in each), a frame took
17.0 ms grouped by the turned boxes, 17.5 ms grouped by spheres and
18.8 ms strictly far to near (medians of the nine rounds), and grouping
won in every round. On a busy machine before, the rounds' spread (19.5
to 42.8 ms) hid any difference. The test
`alpha_heavy_see_through_frame_time` (ignored; run it in release) measures
it again. Particles,
ribbons, lines and text also set a pipeline or image only when it changes
from the draw before.

### Order-independent transparency: measured, not shipped

Weighted blended order-independent transparency (OIT, McGuire and Bavoil
2013) was measured against this sorting and turned down. The comparison
is an offscreen test (`src/render/oit_render_test.rs`): three scenes drawn
sorted as the engine does (with the particles among the see-through
models, and after all of them as the engine drew them before), with
weighted blending and with depth peeling,
each against an exact picture (depth peeling until a layer comes back
empty). Error is in 8-bit sRGB levels over the pixels the scene covers, on
an Apple M4 Max (Metal), 192x192:

| Scene (layers deep) | Sorted (as drawn) | Sorted, particles after the models (before) | Weighted OIT | Depth peeling, 4 layers |
|---|---|---|---|---|
| Three crossing glass panes, one behind, one in front (5) | mean 8.6; 35% of pixels off by more than 8, 29% by more than 24 | same | mean 7.1; 65% off by more than 8, 7% by more than 24 | mean 0.2; 0% |
| 300 fire puffs in front of, behind and through a tilted pane (10) | 1.3; 8%, 3% | 4.7; 25%, 12% | 4.6; 35%, 5% | 0.5; 3%, 1% |
| 30 bushes of two crossed leaf cards, alpha 0.85 to 0.97 (8) | 4.6; 18%, 15% | same | 6.9; 54%, 5% | 0.0; 0% |

Weighted blending doesn't fix sorting's errors, it trades them: where
sorting puts a surface in the wrong order it has fewer badly wrong pixels,
but every scene ends up with more pixels off in tint, and near-opaque
surfaces turn see-through (a leaf in front no longer hides the leaf behind
it), which is a larger error than sorting's on foliage. On particles it is
a wash against particles drawn after the see-through models; drawing them
in the same far-to-near list, as the engine does now, cuts that error to
a quarter. Foliage is better drawn as `Blend::Cutout`, which needs no
order at all.

Drawing the particles among the models costs draws, not pixels: four
panes of one mesh with 300 particles in front of, between and behind them
took one instanced draw of the panes and one of the particles; now they
take four and five (each stretch of particles binds its camera and image,
and the frame again for the model after it: 12 more bind groups). The GPU
time of the pass that draws them, at 1920x1080 with 2,000 particles, went
from 0.13 ms to 0.14 ms (medians of 40 frames, nine rounds in three runs
on an idle machine, 2026-11-22, slower in every round by 0.01 to 0.02 ms
but for one round where the old way took 0.32 ms; on a busy machine it had
measured 0.19 and 0.23 ms;
`particles_among_glass_gpu_cost` in `src/render/transparency_render_test.rs`).

The cost at 1920x1080 with one sample, timed with the engine's GPU pass
timer (median of about 45 frames, median of three runs on a machine that
was busy with other builds, so treat small differences as noise; bigger
versions of the scenes: 2,000 puffs, 200 bushes):

| Scene | Sorted | Weighted OIT | Depth peeling, 4 layers | 8 layers |
|---|---|---|---|---|
| Glass panes | 0.12 ms | 0.25 ms | 0.83 ms | 1.53 ms |
| 2,000 puffs and a pane | 0.67 ms | 0.86 ms | 3.5 ms | 5.4 ms |
| 200 bushes | 1.24 ms | 1.49 ms | 2.1 ms | 5.6 ms |

Weighted blending also needs two more full-screen targets (a 16-bit float
colour target and a 16-bit float weight target: 10 bytes a pixel, 21 MB at
1920x1080, 83 MB with the 3D pass's 4x multisampling), a full-screen
resolve pass, and a second output for every see-through material shader.
It would run on WebGL2: it needs two colour targets, both with one blend
state (WebGL2 can't blend each target its own way, wgpu's
`DownlevelFlags::INDEPENDENT_BLEND`), and blending into 16-bit float
targets (`EXT_color_buffer_float`), which the engine's HDR target already
needs; the test runs it on a device with WebGL2's limits. Depth peeling is
exact and runs on WebGL2 too, but costs a geometry pass per layer, and four
layers still miss the deepest particle pixels. Per-pixel linked lists, the
other exact method, need storage buffers and atomics in fragment shaders,
which WebGL2 doesn't have (`max_storage_buffers_per_shader_stage` is 0
there), and memory that grows with the depth of the scene; they weren't
tried. There is no OIT setting, so there is nothing for the C and C++
bindings to cover.

### A model's own triangles: measured, not shipped

A see-through model's triangles are drawn in index order, so crossed
cards or panes of glass built into one mesh show the wrong half in front
from some side. Two ways of ordering them were measured in the same test,
on the three crossing panes built as one model and on the crossed-card
bushes (mean error in 8-bit levels; share of pixels off by more than 8,
by more than 24):

| Scene | As built (drawn now) | Triangles sorted by centroid every frame | Split where they cross at build time, BSP tree walked every frame |
|---|---|---|---|
| Three crossing panes in one model, one pane behind, one in front | 10.3; 46%, 35% | 6.4; 27%, 21% | 0.02; 0%, 0% |
| 30 bushes of two crossed leaf cards | 4.6; 18%, 15% | 2.8; 11%, 9% | 0.45; 1.5%, 1.1% |

Splitting is exact within a model, sorting by centroid only halves the
error (a triangle that crosses another is still drawn wholly before or
after it). Neither helps models that cross each other: the three panes as
separate models stay at 8.6. On these small scenes both cost the GPU the
same as drawing the mesh as built (within 0.01 ms at 1920x1080). The cost
is on the CPU and in what splitting makes, measured on 50 clusters of 250
crossed card pairs each (50,000 triangles, a forest edge of card trees),
thread CPU time, median of 31 frames, release build, on a busy machine,
twice (`triangle_order_cpu_cost_benchmark` in
`src/render/oit_render_test.rs`):

| Per frame | CPU |
|---|---|
| Writing the index lists as built (the floor) | 0.006 ms |
| Sorting each model's triangles by centroid | 0.58 ms (11.6 ns a triangle) |
| Walking each model's BSP tree | 5.7 ms, for 1.84 million triangles: splitting made 37 times as many (213 ms to build) |

Neither clearly wins, so neither is shipped. Splitting is exact, but cards
that cross many others (any dense crown of leaf cards) are cut into dozens
of pieces each, which multiplies both what the GPU draws and the walk.
(The tree here splits by the first triangle's plane; a better choice of
plane cuts fewer, not dozens of times fewer.) Sorting by centroid costs
about 12 ns a triangle every frame for half the error. In the engine
either would also cost draws: an instanced draw shares one index order
between all its instances, so every marked model would need its own order
written each frame, uploaded, and drawn on its own. What to do instead:
build panes of glass that cross as separate models (the engine sorts
models), and draw foliage cards with `Blend::Cutout`, which needs no
order. There is no setting for it, so there is nothing for the C and C++
bindings to cover.
