# Materials as files

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/material_files.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: not covered by an
> image test of its own.
> Missing: a reference game that uses it.

What a surface looks like can live in a file of its own: the same wet stone
on the floor, the wall and the well is one file that all three name. Change
it, and all three change, while the game runs.

```json
{{#include ../../assets/materials/stone.json}}
```

A level or a prefab names it on anything with a `Model`:

```json
"Model": { "mesh": "shape:cube" },
"ModelMaterial": { "file": "materials/stone.json" }
```

and so does code:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/material_files.rs:guide}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:material_file}}
```

</div>
</div>

Things that share a material and a mesh are drawn together. For a different
colour on one of them, tint its `Model`; that doesn't take another material.

## What is in it

Say only what matters. What is left out is as in a new material: mid grey, not
metal, roughness 0.5. Files are named from the folder of the material.

| Key | Is |
|---|---|
| `base_color`, `base_color_texture` | The colour, `"#rrggbb"` or with the solidity `"#rrggbbaa"`, and an image it multiplies. |
| `roughness`, `roughness_texture` | 0 is a mirror, 1 is matte. The image is grey. |
| `metallic`, `metallic_texture` | 0 for most things, 1 for bare metal. |
| `occlusion_texture` | The shade in cracks and corners, grey. |
| `orm_texture` | Shade, roughness and metal in the red, green and blue of one image, instead of three. |
| `normal_texture`, `normal_strength` | The bumps. |
| `normal_directx` | `true` if the bumps look like dents: the image was made for DirectX. |
| `emissive`, `emissive_texture`, `emissive_strength` | What it glows in. A strength above 1 [glows into its surroundings](3d-picture.md#post-processing). |
| `tiling`, `offset`, `rotation` | How often the images repeat (`[2, 2]`), and how far they are moved and turned (radians). |
| `tile_size`, `tile_follows_model` | How large the images are in the world, in metres; see [Floors and walls of any size](#floors-and-walls-of-any-size). |
| `blend` | `"opaque"`, `"transparent"`, `"cutout"` (leaves, fences) or `"additive"` (flames); `alpha_cutoff` is where a cutout ends. |
| `double_sided`, `unlit`, `weathering` | Seen from behind too; drawn in its own colours; how much [rain and snow](3d-sky.md#rain-and-snow) show. |
| `sway`, `light_through` | How far [the wind](grass.md#trees-and-bushes) moves it, 1 as a tree; how much of the light behind it comes through, 0.5 for a leaf. |
| `clearcoat`, `clearcoat_roughness` | Varnish: car paint, a wet floor. |
| `sheen`, `sheen_roughness` | The soft edge of velvet and moss. |
| `transmission`, `ior` | Glass and water: how much light goes through, and how much it bends. |
| `shader`, `params`, `shader_textures` | [A shader of your own](3d-shaders.md#custom-shaders), its [values by name](3d-shaders.md#values-with-names), and its images in the order it declares them. |

Colour images are read as colour; bumps, roughness, metal and shade as
numbers. A downloaded set with roughness, metal and shade in three images can
be named as it is: the engine puts them together when it loads them.

A value of `params` has the name it has in the shader and is a number, `true`
or `false`, two to four numbers or a colour. What isn't listed is as the shader
says:

```json
"params": [{ "name": "edge", "value": "#ff8000" }, { "name": "speed", "value": 0.5 }]
```

[`ponko schema`](cli.md#ponko-schema) writes every key with its help and range
under `"files"`, for tools. To write a material from Rust, fill a
`ponko::assets::MaterialFile` and save its `to_json()`. `filled()` has the
defaults of what a file leaves out, and `ctx.reload_material(path)` shows a file
that a tool changed at once. The [editor](new-editor.md#materials) has a page for
all of it.

## Floors and walls of any size

An image lies on a box once per side, so on a long wall its stones are long
too. With `tile_size` one repeat is as many metres large, on every side of
every box, however the box is scaled, and boxes side by side go on with each
other's image:

```json
{ "format": "ponko-material", "version": 1,
  "base_color_texture": "stone.png", "normal_texture": "stone_n.png", "tile_size": 2.0 }
```

The image is laid on from the side each triangle faces most, so ramps and
pillars work too. It is measured from the middle of the world, along the
thing's own axes. For a door, a crate or a lift that would make the stones
swim as it moves: give those a material with `"tile_follows_model": true`,
which measures from the thing itself (a [variant](#variants) is enough). In
code: `MaterialDesc::with_tile_size` and `with_tile_follows_model` (in C and
C++ `tile_size` and `tile_follows_model` of `PonkoMaterialDescEx`).

## Variants

`based_on` names another material and changes what differs:

```json
{{#include ../../assets/materials/wet_stone.json}}
```

A change of `stone.json` changes the wet one too. `null` takes something away
(`"normal_texture": null`).

## Parts of a model

A model from Blender is made of parts, each with a material that the artist
gave a name. `ModelMaterials` gives some of them another one, by that name:

```json
"ModelMaterials": { "parts": [
  { "part": "roof", "file": "materials/wet_stone.json" }
] }
```

The model's file isn't touched, and the next export keeps it: the roof is
still called the roof. `ctx.gfx.mesh_parts(mesh)` lists the names. A part
without one goes by its number, from 0
([One mesh, several materials](3d-models.md#one-mesh-several-materials)).

## Sprites

A material file with a [sprite shader](drawing.md#blend-modes-and-sprite-shaders)
makes a sprite glow or dissolve. Of the other keys only `params` and
`shader_textures` count there:

```json
{ "format": "ponko-material", "version": 1,
  "shader": "../shaders/sprite_dissolve.wgsl",
  "shader_textures": ["noise.png"],
  "params": [{ "name": "burned", "value": 0.3 }, { "name": "glow", "value": "#ff8000" }] }
```

A level names it with `"SpriteMaterial": { "file": "materials/burning.json" }`,
code with `ctx.load_sprite_material("materials/burning.json")`.

## When something is missing

A missing image shows as squares, so you see where it is missing, and the rest
of the material counts. A key no material has or a value that doesn't fit is
left out. A level that names a missing material still loads, and still names
it when it is saved. Each of these is logged once, and
`ctx.material_problems("materials/stone.json")` lists them for a tool. With
[hot reload](drawing.md#hot-reload) on, the material changes as soon as the
file is there.

`ctx.load_material` itself returns an error only if the material's own file is
missing or isn't one.
