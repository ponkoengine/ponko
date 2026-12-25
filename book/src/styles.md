# Drawn and retro styles

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `style_render_test.rs`, `tests/level_looks.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics:
> offscreen render tests, run only where a GPU is found. Missing: a reference
> game that uses it, and the same in C and C++.

![A village as in a drawn film: light in two steps and dark lines round everything](images/style-drawn.jpg)

3D doesn't have to look real. Three settings turn the same scene into a drawn
film or into a game from an old console (the `3d` feature). Each is one line,
and they go together:

```rust
# use ponko::prelude::*;
use ponko::render::{Outline, Retro, Toon};
# fn f(ctx: &mut Ctx) {
ctx.scene3d.lighting.toon = Some(Toon::default()); // light in steps
ctx.scene3d.post.outline = Some(Outline::default()); // lines round things
ctx.scene3d.post.retro = Some(Retro::default()); // large pixels
# }
```

`None` switches one off again. In a level they are a part of its
[look](looks.md), so nobody has to write code: in the
[editor](new-editor.md) open **Light and Sky** and there **Style**.

```json
"LevelLook": {
  "based_on": "look:evening",
  "style": { "light_steps": 2, "outline": 2.5, "outline_color": "#2a1830" }
}
```

The example [styles](https://github.com/ponkoengine/ponko/blob/main/examples/styles.rs)
switches one village between them with the keys 1 to 5, and between morning,
noon, evening and night with T:

```rust
# use ponko::prelude::*;
# use ponko::render::{Outline, Retro, Toon};
{{#include ../../examples/styles.rs:styles}}
```

## Toon light

![The same village with light in three steps](images/style-toon.jpg)

Light falls off in a few even steps instead of a smooth gradient, and shadows
have one clear edge. That goes for the sun, lamps and spot lights, for
highlights, and for everything that takes light: characters, instances,
terrain, grass, see-through things and materials with a shader of their own.

| `Toon` | In a level | What it does |
|---|---|---|
| `steps` | `light_steps` | How many steps there are: 2 is light and shade as in most drawn films, 3 has one between them |
| `softness` | | How soft the edge between two steps is |
| `rim` | `rim` | A bright rim on the side away from the light, which sets characters off from what is behind them |

One material can have its own:

```rust
# use ponko::prelude::*;
# use ponko::render::{MaterialDesc, Toon};
# fn f(ctx: &mut Ctx) {
// Steps only on the characters: leave `lighting.toon` alone and give it to them.
let coat = MaterialDesc::color(Color::hex(0xC24B38)).with_toon(Some(Toon::steps(2)));
// Or everything in steps but this.
let pearl = MaterialDesc::color(Color::WHITE).with_toon(Some(Toon::OFF));
# }
```

Plain colors and textures without painted light suit it best. A roughness of 1
has no highlights at all.

## Outlines

![The same village with dark lines, and light as it is](images/style-outlines.jpg)

Lines go round everything solid and along its sharp edges. They follow what
the camera sees, so models need nothing for them: no second mesh, no smooth
normals. Glass, water and smoke in front cover them.

| `Outline` | In a level | What it does |
|---|---|---|
| `color` | `outline_color` | A dark one stays darker than what it is drawn on, also at night. Fog tints it |
| `width` | `outline` | In pixels of a window 1080 high; a larger window gets wider ones |
| `edges` | | How sharp a fold must be for a line, in degrees. 180 leaves only the lines round things |
| `distance` | | Where lines end, so that far away isn't all lines. They fade out from half of it on |

A material without them says so: `with_outlined(false)`, or `"outlined": false`
in a [material file](materials.md). Clouds, distant mountains and small leaves
often look better that way. [Grass](grass.md) never has any.

## Large pixels

![The same village in large pixels with few colors](images/style-retro.jpg)

The 3D picture is drawn in few, large pixels. Text, the UI and 2D drawing over
it stay as sharp as the window.

| `Retro` | In a level | What it does |
|---|---|---|
| `lines` | `pixel_lines` | About how many lines of pixels there are. Every pixel is a whole number of the window's, so all are the same size |
| `colors` | `pixel_colors` | How many shades of red, green and blue there are each: 32 as in the nineties, 256 for all |
| `dither` | `dither` | Whether a pattern of dots stands for the shades between them |
| `wobble` | `wobble` | Whether corners jump from pixel to pixel as things move, as they did then |

Upscaling, `render_scale` and antialiasing after the frame are off meanwhile.
Multisampling still smooths edges within the large pixels. For jagged ones
switch it off before anything is loaded:

```rust,no_run
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {}
Game::new("Old school", 1280, 720)
    .setup(|ctx| ctx.scene3d.post.msaa = 1)
    .setup(setup)
    .run();
```

Small textures (32 to 128 pixels) with
[`Filter::Nearest`](drawing.md) complete the look.

## What it costs

The village at 1920 x 1080 with 4x multisampling on an Apple M4 Max, a debug
build of the game's own code (the GPU does the work):

| Style | GPU, whole frame |
|---|---|
| As it is | 3.8 ms |
| Toon light | 3.8 ms |
| Outlines, 2 wide | 4.4 ms |
| Toon light and outlines, 2.5 wide | 4.7 ms |
| Large pixels, 240 lines | 1.0 ms |

## What it doesn't do

- Lines come from shapes, not from pictures: a window painted on a wall has
  none.
- See-through things have no lines of their own.
- What the player [holds](3d-camera.md#held-items-in-first-person) gets a line round it, but none along its inner
  edges.
- Cameras that draw into a texture (mirrors, screens in the world) have toon
  light but no lines and no large pixels. Split screens have all of it.
