# Grass and flowers

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/grass.rs`,
> `grass_render_test.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: offscreen render tests, run
> only where a GPU is found. Missing: a reference game that uses it, and the
> same in C and C++.

![A meadow with daisies and a path, in the evening](images/grass.jpg)

One component makes grass grow on a terrain (the `3d` feature). It sways in
the wind, bends round whoever walks through it, and thins out with distance
until only the color of the ground is left, so nobody sees where it ends:

```rust
# use ponko::prelude::*;
# use ponko::terrain::{Grass, PushesGrass, TerrainFile};
# fn f(ctx: &mut Ctx, player: Entity) -> Result<(), ponko::error::Error> {
let ground = TerrainFile::spawn(ctx, "terrain/meadow.json", vec3(-64.0, 0.0, -64.0))?;
ctx.world.insert(ground, Grass::default());
ctx.world.insert(player, PushesGrass::default());
# Ok(()) }
```

It grows where the terrain shows its layer with "grass" in its picture's name,
`grass.png` say. A beach, or a path painted on the terrain with another layer,
stays free, also when the game or the [editor](new-editor.md) paints it later.
`on_layer("meadow")` picks another layer. On a terrain without such a layer, and
with `on_layer("*")`, grass grows everywhere that isn't too steep.

It also stays away from what lies on the ground and is solid: the floor of a
house, a bridge's boards, a rock. Anything with a collider that stands still
counts, by itself, also when it is moved or taken away later.

In a level file it is a component like any other, and in the editor you add it
to the terrain with **Add component**:

```json
{ "Transform3D": { "position": [-64, 0, -64] },
  "TerrainFile": { "path": "terrain/meadow.json" },
  "Grass": { "height": 0.4 } }
```

On an entity that isn't a terrain it covers a flat `patch` round it: a lawn on
a floor made of boxes.

## How it looks

| Field | What it does |
|---|---|
| `width`, `height` | The size of a blade in metres |
| `root`, `tip` | Its color below and above |
| `match_ground` | How much of the ground's color it takes near the camera. From 0.1 on it ends in that color far away; 0 keeps its own to the end, which shows |
| `variation` | How different the blades are in length and color |
| `density` | How many there are: 1 is a full meadow |
| `distance` | How far away it is drawn |
| `max_slope` | Steeper ground stays bare |
| `sway` | How far the wind bends it |
| `picture` | A picture with a transparent background instead of a blade: flowers, ferns |
| `shadows` | Whether it casts shadows (off; it always takes them) |

For single tufts, bushes and trees that stand by rules, or that somebody paints
one by one, use a [scatter file](terrain.md#forests-rocks-and-grass).

An entity has one kind of grass. For flowers in it, or a second kind, hang
another entity off the terrain. This is how the `meadow` example makes a
natural and a drawn look:

```rust
# use ponko::prelude::*;
# use ponko::terrain::Grass;
{{#include ../../examples/meadow.rs:grass}}
```

![The same meadow with large, bright blades](images/grass-drawn.jpg)

Run it with `cargo run --release --example meadow --features 3d`: 1 and 2 switch
the look, T the time of day, G the wind, and W A S D walk.

## Wind

The wind belongs to the level: `wind` and `gusts` under `weather` in its
[look](looks.md), which is Light and Sky in the editor. There is a light
breeze if the level says nothing. A game changes it while it runs:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
ctx.scene3d.wind = ponko::render::Wind::new(vec2(13.0, 5.0)).with_gusts(0.9); // a storm
# }
```

Rain and snow of a level fall with the same wind. Rain makes grass and terrain
darker, and snow buries the grass until only the tips look out.

## Who bends it

`PushesGrass` on an entity presses the grass flat within its `radius` as it
moves, and the grass stands up again in about nine seconds. Its `reach` says how
high above the ground the entity's middle may be: who jumps higher leaves no
trail. Any number of entities can have it. Only what is within some 15 metres of
the main camera bends.

## What it costs

The player's [graphics quality](3d-quality.md#graphics-quality) decides how many blades stand on
a square metre. GPU time that grass and flowers add to the `meadow` example, in a
picture of 1280 × 720 pixels on an Apple M4 Max:

| Quality | Blades on a square metre | Time a frame |
|---|---|---|
| Minimal | 24 | 0.35 ms |
| Low | 40 | 0.4 ms |
| Medium | 70 | 0.7 ms |
| High | 110 | 1.2 ms |
| Ultra | 160 | 2.4 ms |

Draw calls hardly rise: everything of one kind takes one for each of three
distances. The cells round the camera are filled as it moves, a few per frame.
If it is too much, lower `density` or `distance` before anything else.

## Ground of your own

A `GrassField` is the same grass for ground that isn't a terrain file, such as a
[large terrain](terrain.md#large-terrain) or a planet's flat map. It asks a function what the ground
is like:

```rust
# use ponko::prelude::*;
use ponko::terrain::{Grass, GrassField, GrassPoint};

struct Meadow(GrassField);

fn grow(ctx: &mut Ctx) {
    let Some(mut meadow) = ctx.world.remove_resource::<Meadow>() else { return };
    meadow.0.update(ctx, |at| {
        let height = (at.x * 0.05).sin() * 3.0;
        // None is no ground: here everything under water.
        (height > 0.0).then(|| GrassPoint::at(height).with_color(Color::hex(0x4B6B2A)))
    });
    ctx.world.insert_resource(meadow);
}
# fn main() {}
```

Call `update` once a frame after the camera has moved, `refresh` for ground that
changed and `clear` when it goes. How much grows at a place (`with_density`) is
up to you, so a density painted by hand works too.

## What it doesn't do

- Grass stays away from floors, boards and rocks only if they have a collider
  that stands still. Under a carpet or a model without one it grows on: paint
  another layer there. With a `GrassField` of your own, leave out such places in
  what you tell it of the ground.
- Collisions and hiding in it are the game's: it is only seen.
- Cloth and particles don't take the wind by themselves yet; trees and bushes
  do, as the next part says.

## Trees and bushes

Trees, bushes and flowers bend in the same wind and the same gusts as the
grass, and their shadows with them. Say it of the models in the
[`import.json`](import.md#models) next to them:

```json
"files": {
  "trees/*.glb": { "sway": 1.0 },
  "fern.glb": { "sway": 2.0, "light_through": 0.7 }
}
```

It then holds wherever the model is used: placed in a level, in a prefab, or
[scattered](terrain.md#forests-rocks-and-grass) a thousand times. In the editor it
is *Moves in wind* in the model's settings, and scattering trees or plants turns
it on.

- `sway` is how far the wind moves it: 1 as a tree, 0 not at all, up to 4. The
  higher a point is above the model's origin, the more it bends, so the origin
  belongs at the foot of the trunk, and one file holds one tree: a whole grove in
  one model moves as one.
- `light_through` is how much light comes through the leaves, in their colour, so
  that a crown with the low sun or a lamp behind it glows. It counts for the
  materials of the file that are cut out or double-sided, and is 0.5 for what
  sways if nothing is said.

A [material](materials.md) has the same two settings, for models made in code:

```rust
# use ponko::prelude::*;
# use ponko::render::{MaterialDesc, Wind};
# fn f(ctx: &mut Ctx) {
let leaves = ctx.gfx.create_material(
    MaterialDesc::color(Color::hex(0x4F7A2C))
        .with_double_sided(true)
        .with_sway(1.0)
        .with_light_through(0.5),
);
ctx.scene3d.wind = Wind::new(vec2(9.0, 3.0));
# }
# fn main() {}
```

Give every material of a plant the same `sway`, or its crown comes off the trunk.
A [shader of your own](3d-shaders.md#custom-shaders) moves its vertices itself:
call `ponko_sway` in its `vertex`. Materials with layers, such as a clear coat,
stand still.

What sways is drawn into the shadow maps in every frame instead of being kept, so
a forest costs more with it than without: 2,500 trees of 500 triangles at
1280x720 took the GPU 2.1 ms standing still and 2.6 ms swaying, and 0.1 ms more
with light through them (Apple M4 Max). Models that don't sway cost what they did.
Only the picture moves: what bodies touch stays where it is.
