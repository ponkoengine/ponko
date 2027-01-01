# Drawing

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS). Tests: the 2D render tests
> (`draw_order_render_test.rs`, `views2d_render_test.rs`,
> `atlas_render_test.rs`, ...). Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: the packaged games
> run in a window on Linux (software Vulkan under Xvfb), macOS and Windows
> (DirectX 12, WARP when there is no GPU); Coin Dash also runs in headless
> Chromium and WebKit on WebGL2; offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

There are two ways to put things on screen. Both end up in the same batched
renderer.

## Sprites as components

Give an entity a `d2::Transform` and a `Sprite`, and the built-in
`draw_sprites` system draws it every frame:

<div class="lang-pair">
<div>

```rust
let crab = ctx.gfx.load_texture("crab.png");
ctx.world.spawn((
    ponko::d2::Transform::at(vec2(400.0, 300.0)).rotated(0.3).scaled(2.0),
    ponko::d2::Sprite::new(crab).with_color(Color::RED).with_z(1.0),
));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprites}}
```

</div>
</div>

- `d2::Transform`: `position`, `rotation` (radians, clockwise on screen),
  `scale` (negative flips).
- `Sprite`: `texture`, `color` (tint), `z` (higher is on top), `pivot`
  (`(0.5, 0.5)` is the center), `region`, and `flip_x` / `flip_y`, which
  mirror the picture in place. To turn a character around, set
  `sprite.flip_x` rather than a negative scale: a negative scale also
  mirrors what is attached to the entity and its offsets.

<div class="lang-pair">
<div>

```rust
# let crab = ctx.gfx.load_texture("crab.png");
# let hero = ctx.world.spawn((ponko::d2::Transform::at(vec2(400.0, 300.0)), ponko::d2::Sprite::new(crab)));
if let Some(sprite) = ctx.world.get_mut::<ponko::d2::Sprite>(hero) {
    sprite.flip_x = true; // face left, in place
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprite_flip}}
```

</div>
</div>

C programs call `ponko_sprite_set_flip` and `ponko_sprite_flip`: the
`PonkoSprite` struct has a fixed layout and carries no flips, so writing one
back with `ponko_set` keeps the flips the entity's sprite already has, and a
new sprite starts unflipped.

### What covers what

A higher `z` is drawn on top. At the same `z`, tile maps come first, then
sprites in the order of their entities, then what you draw with `ctx.gfx`. That
order doesn't change when other sprites are despawned or when a sprite gets
another component. A new sprite can take the place of a despawned one, so give
what must be on top a higher `z`. Thousands of glowing bullets among thousands of
plain ones draw much faster on a `z` of their own: the GPU then switches between
the two looks once and not for each.

In a game seen from above, what stands lower on the screen should cover what
is further up. One line does that for everything at a depth:

<div class="lang-pair">
<div>

```rust
ctx.gfx.set_y_sort(0.0, true);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:y_sort}}
```

</div>
</div>

- A sprite stands on the lower edge of its picture. If there is empty space or
  a shadow below the feet, put its `pivot` there: a pivot that isn't in the
  middle of the height is where the sprite stands.
- What is attached to something stands where that does: a hat stays on its head.
- Tiles take part too, each row standing on the lower edge of its cells. Give
  the map with the trees the `z` of the sprites, and one walks behind the trees
  and in front of them. In Tiled and LDtk, set the boolean layer property
  [`y_sort`](tiles.md#walking-behind-tall-tiles).

## Sprites of any size

A platform of any length, a speech bubble, a selection frame, a rope: add a
`SpriteSlice` and the sprite is as big as you say, whatever the size of its
picture. Its border cuts the picture into nine parts. The corners stay as
drawn; the edges and the middle fill what is between them, stretched, or
repeated with `repeat()`:

<div class="lang-pair">
<div>

```rust
# let (platform, rope) = (ctx.gfx.load_texture("platform.png"), ctx.gfx.load_texture("rope.png"));
// 480 by 32 pixels, with corners of 8 pixels.
ctx.world.spawn((
    ponko::d2::Transform::at(vec2(0.0, 300.0)),
    Sprite::new(platform),
    ponko::d2::SpriteSlice::new(vec2(480.0, 32.0)).border(8.0).repeat(),
));
// Without a border, the whole picture again and again.
ctx.world.spawn((
    ponko::d2::Transform::at(vec2(90.0, 0.0)),
    Sprite::new(rope).with_pivot(vec2(0.5, 0.0)),
    ponko::d2::SpriteSlice::new(vec2(8.0, 240.0)).repeat(),
));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprite_slices}}
```

</div>
</div>

Change `size` to make it longer. The transform's `scale` still scales all of
it, corners too, so pixel art drawn three times as large takes a scale of 3
and a size in its own pixels. `borders` gives each side a width of its own,
and with a `region` the sprite shows one tile of a sheet. The pivot, flips,
tint, [blend modes and materials](materials.md) work as for any sprite. Only the
repeats a camera sees are drawn.

If you mark the nine parts in Aseprite ("9-slices" in a slice's properties),
no number has to be typed:

```rust
# fn stone(ctx: &mut Ctx) -> Option<()> {
let tiles = ctx.gfx.load_aseprite("platforms.json", false);
let (sprite, slice) = tiles.nine_slice("Stone", 0, None)?;
ctx.world.spawn((
    ponko::d2::Transform::at(vec2(0.0, 300.0)),
    sprite,
    slice.with_size(vec2(480.0, 32.0)).repeat(),
));
# Some(()) }
```

LDtk's "Nine-slice" and "Repeat" pictures become slices too, and
[UI images](ui.md) have the same with `.texture(wood, 6.0).tiled()`.

## Backdrops

Hills behind a level, a skyline, clouds: with a `Backdrop` a sprite scrolls
slower than the camera, repeats, and leaves no gap in a window of any shape.

<div class="lang-pair">
<div>

```rust
# let (hills, clouds) = (ctx.gfx.load_texture("hills.png"), ctx.gfx.load_texture("clouds.png"));
let middle = vec2(160.0, 90.0); // of the first screen
ctx.world.spawn((
    ponko::d2::Transform::at(middle),
    Sprite::new(hills).with_z(-8.0),
    ponko::d2::Backdrop::new(0.35),
));
ctx.world.spawn((
    ponko::d2::Transform::at(middle),
    Sprite::new(clouds).with_z(-9.0),
    ponko::d2::Backdrop::new(0.1).drifting(vec2(-6.0, 0.0)),
));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:backdrops}}
```

</div>
</div>

Place it as if it were part of the level: where the camera is centered on it, it
is exactly there. From there it follows only `parallax` of the camera's
movement, sideways and up and down: 0 stays on the screen, 1 moves with the
level, 1.5 is a branch in front of it. It repeats sideways; `repeating(true,
true)` fills everything with stars. Where it doesn't repeat, the pixels at its
edge go on, so a sky ends in the color of its top row and hills stand on the
color of their bottom row (`extend: false` stops that).

In a level file, from the editor or by hand, it needs no code:

```json
"Transform2D": { "position": [160, 90] },
"Sprite": { "texture": "art/hills_far.png", "z": -8 },
"Backdrop": { "parallax": [0.15, 0.15], "repeat_x": true }
```

In the [editor](new-editor.md), drop the picture into the level and add
*Backdrop* in the inspector. The view shows it as the game does. While it is
selected it stands at its place, to be moved like anything else, and *Show >
Backdrops* hides them all while you place other things.

## Showing only part of a picture

A flashlight's circle, a portrait in a frame, water that is seen only inside
a pipe: give a sprite a `SpriteMask` and it is a mask. It isn't drawn itself,
and what is `MaskedBy` it shows only inside its picture:

<div class="lang-pair">
<div>

```rust
# let (circle, night) = (ctx.gfx.load_texture("circle.png"), ctx.gfx.load_texture("night.png"));
// Night everywhere but in a circle.
let middle = ponko::d2::Transform::at(vec2(400.0, 300.0));
let hole = ctx.world.spawn((middle, Sprite::new(circle), ponko::d2::SpriteMask::new()));
ctx.world.spawn((middle, Sprite::new(night), ponko::d2::MaskedBy::outside(hole)));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprite_masks}}
```

</div>
</div>

`MaskedBy::new(hole)` shows it inside instead. Move, turn, scale or animate
the mask like any sprite. It masks sprites with any look, tilemaps, particles
and skeletons, and everything attached to them, so a whole scene can be shown
through one mask by its parent. A soft edge of the picture stays soft;
`SpriteMask::new().hard(0.5)` cuts sharply where the picture is half
see-through, and `.shown()` draws the mask's own sprite too.

A mask can be `MaskedBy` another one: then both count, up to four in a row.
An entity with a mask of its own on something masked shows where both let it.
Masked sprites are lit in 2D, but without their normal map. A masked sprite
costs one more texture read for each mask, and those with the same mask are
drawn together; a game without masks pays nothing.

In the UI, `.mask(picture)` on any node does the same with the picture laid
over the node: a round portrait, a minimap in a frame. See
[User interface](ui.md).

## Texts in the world

A sign over a shop, a name over a player, a number that pops up: `d2::Text` is
drawn where its entity is, among the sprites by its `z`. It moves, turns and
scales with the `d2::Transform`, whose place is the text's middle:

<div class="lang-pair">
<div>

```rust
# let door = vec2(200.0, 120.0);
ctx.world.spawn((
    ponko::d2::Transform::at(door),
    ponko::d2::Text::new("Shop").with_size(32.0).with_color(Color::hex(0xFFE9A8)).with_z(5.0),
));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:text2d}}
```

</div>
</div>

`with_outline`, `with_shadow` and `with_font` work as for
[text on the screen](ui.md), and `align` says how lines of different lengths
stand. The letters stay sharp when the camera zooms, and a text that doesn't
change isn't laid out again. In level files, prefabs and the editor it is
`Text2D`, the font by its file:

```json
"Text2D": { "text": "Shop", "size": 32.0, "color": "#ffe9a8", "font": "fonts/sign.ttf", "z": 5.0 }
```

If `text` is a key of the [string tables](localization.md), it shows the text of
the current language.

## Immediate drawing

For UI, effects and quick prototypes, draw directly every frame:

<div class="lang-pair">
<div>

```rust
# let crab = ctx.gfx.load_texture("crab.png");
ctx.gfx.clear(Color::hex(0x203040));
ctx.gfx.draw(crab, vec2(100.0, 100.0));
let params = DrawParams::default()
    .with_rotation(0.5)
    .with_scale(vec2(2.0, 2.0))
    .with_color(Color::RED);
ctx.gfx.draw_ex(crab, vec2(200.0, 100.0), params);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:immediate}}
```

</div>
</div>

## Colors

A `Color` holds red, green, blue and alpha from 0 to 1, in sRGB: the values a
paint program shows. `Color::hex(0xFF8800)` takes `0xRRGGBB` and
`Color::hex_rgba(0xFF880080)` takes `0xRRGGBBAA`. Text parses too, as in a data
file or a pasted CSS value: `#rgb`, `#rrggbb` or `#rrggbbaa`, the `#` optional,
and a bad string is an error that says what is wrong. Writing a color with
`to_string()` (or `{}`) gives the text back, `#rrggbb`, or `#rrggbbaa` when it
is not opaque, for a save file or a debug overlay. `lerp` mixes two colors
(`t` from 0 to 1, clamped, alpha included), on the sRGB values, not in linear
light.

```rust
let orange: Color = "#ff8800".parse()?;
assert_eq!(orange, Color::hex(0xFF8800));
assert_eq!("#f80".parse::<Color>()?, orange); // each digit doubled
let half = Color::hex_rgba(0xFF880080); // alpha 128 of 255
assert_eq!(half.to_string(), "#ff880080");
// A health bar that goes from green to red as the health falls.
let bar = Color::RED.lerp(Color::GREEN, 0.25);
# Ok::<(), ponko::error::Error>(())
```

C++ has the same: `ponko::hex(0xFF8800)`, `hex_rgba(0xFF880080)`,
`lerp(a, b, t)`, `with_alpha(c, 0.5f)`, `parse_color("#ff8800")` (a
`ponko::result`) and `ponko::to_string(c)`. In C a `PonkoColor` is four floats.

## Coordinate spaces

Sprite positions use world units through the 2D camera by default. Before
moving or zooming the camera, these coincide with window pixels, with `(0, 0)`
at the top-left. For a HUD, use
`DrawParams::default().with_space(DrawSpace::Screen)`: positions are window
pixels, ignore the camera, and draw over the world. `DrawSpace::World` restores
the default.
The same `DrawSpace` type (`ponko::debug::DrawSpace` is the same type) picks
the space of [debug shapes](debug-draw.md) with `.space(..)`.

Immediate text (`draw_text` / `TextParams`) always uses window pixels; it has
no world-space selector. World-space 3D text uses the separate `Text3D` API.
See [Camera, text and UI](camera-ui.md) for camera controls.

`DrawParams` and `TextParams` start from `default()` and change what they need
with `with_*` methods, or as `DrawParams { rotation: 0.5, ..default() }`. In C they are versioned descriptors: set `struct_size` and
`version`, fill them with `ponko_draw_params_defaults` or
`ponko_text_params_defaults`, and set fields (`params.screen = true` for window
pixels). C++ starts from `ponko::draw_defaults()` and
`ponko::text_defaults()`, and has
`ponko::with_space(params, ponko::draw_space::screen)`.

## Textures

- `ctx.gfx.load_texture("path.png")` loads an image file. PNG and JPEG load
  in every default build, with no `3d` feature (see [Image formats](#image-formats)).
- `ctx.gfx.create_texture(w, h, &rgba)` makes one from pixels.

- `ctx.gfx.update_texture(tex, &rgba)` replaces a texture's pixels, for
  images that change while the game runs (a minimap, a heat map, a
  simulated field). The ants example draws its pheromone field this way
  every frame.

`Texture` is a small `Copy` handle; store it in components freely.

```cpp
{{#include ../../examples/cpp/guide.cpp:pixels}}
```

In C++, `Sprite` values are `ponko::sprite` (`sprite_of(texture, tint, z)`).
They can be spawned, read and set, but not used as query columns, because
the engine stores sprites in a Rust layout. `d2::Transform` can.

### Built-in shapes

Before you have art, load a shape the engine makes itself, by name like
any file: `shape:square`, `shape:circle`, `shape:triangle`
(`ponko::assets::BUILT_IN_TEXTURES`), white and 128 pixels a side, for the
sprite's color and scale to change. `shape:glow` (a round dot that fades out
towards its edge), `shape:smoke`, `shape:flame`, `shape:spark`, `shape:star` and
`shape:ring` are for [particles](#particles). With the `3d` feature,
`ctx.gfx.load_mesh` reads `shape:cube`, `shape:sphere`, `shape:plane`,
`shape:cylinder`, `shape:cone`, `shape:capsule` and `shape:torus` the same way. Saved
scenes name them, so they load again without a file.

## Sprites and animations from Aseprite

Ponko reads Aseprite's **JSON Array** sprite sheet export plus its PNG.
Aseprite handles compositing, linked cels and image modes during export,
so Ponko can use its existing JSON and PNG decoders. The engine repacks the
export at load into a single atlas, restoring trimmed cels to their original
canvas so their position and sprite pivot stay consistent.

```sh
aseprite -b --list-tags --list-slices hero.aseprite \
  --format json-array --data hero.json --sheet hero.png
```

Add `--split-layers --list-layers` before the source file and
`--filename-format '{frame}:{layer}'` to export individual layers. Use
unique layer names and export the full timeline with **Ignore Empty**
disabled. In Rust pass `true` for split layers, then select a layer with
`Some("Body")`. `atlas.layers()` gives their names in draw order when the
export includes layer metadata. Use separate sprites if you need to set
each layer's tint or draw order. A missing cel in one layer stays
transparent and shares the other layers' frame timing.

<div class="lang-pair">
<div>

```rust
# fn sprites(ctx: &mut Ctx) -> Result<(), Error> {
let atlas = ctx.gfx.try_load_aseprite("sprites/hero.json", false)?;
let hero = SpriteClips::aseprite(&atlas, None);
ctx.world.spawn((ponko::d2::Transform::at(vec2(120.0, 80.0)), SpriteAnimator::new(hero, "Idle")));
# Ok(())
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:aseprite_import}}
```

</div>
</div>

Tags are [clips](tiles.md#characters-named-clips) like those of a sheet:
`animator.play("Run")` changes between them. Each frame shows for as long as
it does in Aseprite. Forward, reverse and both ping-pong directions and repeat counts
are read from the export. Use an empty tag to loop the whole timeline.
`atlas.sprite(0, None)` selects a static frame. A named slice's bounds,
pivot and nine-slice center are available from `atlas.slice("Hitbox", frame)`
in source canvas coordinates; `atlas.nine_slice` makes a
[sprite of any size](#sprites-of-any-size) of one. The C API has
`ponko_ctx_aseprite_frame`, `ponko_ctx_aseprite_slice` and
`ponko_ctx_play_sprite`; the rest of a slice's metadata is there in Rust.

When [hot reload](#hot-reload) is on, edits to either disk file repack the
atlas and refresh existing playback. An invalid edit keeps the last good
atlas. The context owns the atlas texture. Re-select static sprites when an
edit changes their atlas layout.

Keep the JSON and sheet together in your assets or asset pack. If you want
to preserve exact pixel colors when running [`ponko cook`](packaging.md),
set the PNG to `"keep"` in `cook.json`. The cooker copies the JSON and may
compress the PNG according to its usual settings. A cooked KTX2 sheet uses
the engine's `compressed-textures` feature, just like other KTX2 images.

**No export step.** [`ponko cook`](packaging.md#cooking-assets-ponko-cook)
reads `.aseprite` files itself and writes the same export next to each:
`hero.aseprite` becomes `hero.json` and `hero.png`, with every frame on a
whole canvas, the tags (direction and repeats), slices and, with
`"layers": true` for the file in `cook.json`, each visible layer under
`{frame}:{layer}` names. The game can load `hero.json` as above. The example
`aseprite` (`cargo run --example aseprite`) does this with a fox: tags to run
and jump, a scarf that is a layer of its own, and a slice.

**Loading the `.aseprite` file directly.** While you develop, turn on
ponko's `aseprite-source` Cargo feature and load the source file itself:
no export, and with [hot reload](#hot-reload) on, saving the file in
Aseprite refreshes the atlas and every animation playing from it. An
edit that doesn't read keeps the last good atlas.

```toml
[dependencies]
ponko = { version = "0.2", features = ["aseprite-source"] }
```

```rust
# fn sprites(ctx: &mut Ctx) -> Result<(), Error> {
let atlas = ctx.gfx.try_load_aseprite("sprites/hero.aseprite", false)?;
let hero = SpriteClips::aseprite(&atlas, None);
# let _ = hero;
# Ok(())
# }
```

The same line works in a cooked build: there `sprites/hero.aseprite`
reads the `hero.json` and `hero.png` the cook wrote beside it, with or
without the feature, so shipped games carry no Aseprite decoder. Use the
same split-layer setting in the loader and in `cook.json`. A source name
with neither the loose file (and the feature) nor an export beside it is
a `NotFound` error that says which of the two to add.

Direct loading and the cook share one decoder, so both give the same
pixels. Groups are composited the way Aseprite 1.3 does when the file says
so (its header flag for group blending): the children first, then the
group's opacity and blend mode once, over what is below. Older files blend
each child directly, as their Aseprite did. Tilemap layers are drawn from
their tileset, with flipped and rotated tiles and linked cels.

**External tilesets.** A tileset that links to a tileset in another
Aseprite file instead of holding its tiles is read from that file, through
the same asset sources as everything else: a link to
`tiles/ground.aseprite` from `maps/town.aseprite` reads
`maps/tiles/ground.aseprite`, and `..` goes up a folder (but not above the
root; an absolute link is an error that says to make it relative). The
linked file may link on to another, up to 8 files deep. While you develop,
saving the tileset file reloads every loose `.aseprite` file that uses it,
like saving the file itself. In the cook, a file that only holds tilesets
(at least one tileset and no layer, so nothing to draw) and that another
file links to gets no sheet: the cook's report says it is left out, and the
files that link to it still read it. No `"skip"` rule is needed. The file
that links to it can be one a `"keep"` rule copies as it is: it still counts. A file
of only tilesets that nothing links to still gets a sheet (an empty one),
and a `"skip"` rule leaves out any file you don't load.

The cook caches each conversion by the file's bytes, the bytes of the
tileset files it links to and its split setting, so a cook that changed
nothing reads the sheet back instead of converting it again, and editing a
linked tileset converts the files that use it
([below](packaging.md#cooking-assets-ponko-cook)).

## Blend modes and sprite shaders

A sprite blends with what's behind it by its alpha. Add a `BlendMode` next to
its `Sprite` (or pass one with `DrawParams::with_blend`) to change that:

| `BlendMode` | What it does | For |
|---|---|---|
| `Alpha` (default) | covers what's behind by the pixel's alpha | most sprites |
| `Additive` | adds the color, weighted by alpha; never darkens | glows, fire, sparks, light |
| `Multiply` | multiplies what's behind by the color; white changes nothing | shadows, tinted glass |
| `Premultiplied` | like `Alpha`, for colors already multiplied by their alpha | premultiplied art and shaders |

For a look of your own, write a **sprite shader**: WGSL with one function,
`fn fragment(p: SpritePixel) -> vec4<f32>`, that returns each pixel's color.
A `SpriteMaterial` puts it together with its values and images; add it next to a `Sprite`, or pass it with
`DrawParams::with_material`. This one burns a sprite away with a glowing edge
(the `sprite_effects` example animates it, next to an additive glow and an
outline):

```wgsl
{{#include ../../assets/shaders/sprite_dissolve.wgsl}}
```

<div class="lang-pair">
<div>

```rust
# use ponko::render::{BlendMode, SpriteMaterialDesc};
let crab = ctx.gfx.load_texture("crab.png");
let noise = ctx.gfx.load_texture("noise.png"); // grey: where it burns first
// A glow that brightens what's behind it:
ctx.world.spawn((
    ponko::d2::Transform::at(vec2(400.0, 300.0)),
    ponko::d2::Sprite::new(crab),
    BlendMode::Additive,
));
// A sprite with a shader of its own:
let dissolve = ctx.gfx.load_sprite_shader("shaders/sprite_dissolve.wgsl");
let burn = ctx.gfx.create_sprite_material(SpriteMaterialDesc::new(dissolve));
ctx.gfx.set_shader_image(burn, "noise", Some(noise));
ctx.gfx.set_shader_value(burn, "glow", Color::rgb(0.5, 0.9, 1.0));
ctx.world.spawn((ponko::d2::Transform::at(vec2(200.0, 300.0)), ponko::d2::Sprite::new(crab), burn));
// Immediate draws take both too:
let glow = DrawParams::default().with_blend(BlendMode::Additive).with_material(burn);
ctx.gfx.draw_ex(crab, vec2(100.0, 100.0), glow);
// Each frame: burn a little further.
let burned = (ctx.time.elapsed() as f32 * 0.25).fract();
ctx.gfx.set_shader_value(burn, "burned", burned);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprite_materials}}
```

</div>
</div>

A [material file](materials.md#sprites) says the same without code, for levels
and prefabs.

What a sprite shader can use:

- `p.color`: what the built-in look would draw (texture × tint), and its
  parts `p.texture` and `p.tint`; `p.uv` (in the texture), `p.local` (0 to 1
  across the sprite) and `p.world` (world units).
- Values and images of its own, declared with a name, a range and a default:
  see [Values with names](3d-shaders.md#values-with-names). Without them,
  `material.params[0]` to `[3]` are the material's four `vec4<f32>`.
- `sprite_sample(uv)` and `sprite_texel()` (the size of one texel in uv, for
  outlines and blurs), and `material_sample0(uv)` and `material_sample1(uv)`
  for the extra textures (white when the material has none).

It returns a color with straight alpha (premultiplied for
`BlendMode::Premultiplied`) and may `discard`. Every binding is the
engine's, so a sprite shader declares no `@group`/`@binding` and no entry
points; it works with every blend mode. Names that start with `ponko_` are
the engine's (see [Names the engine reserves](3d-shaders.md#names-the-engine-reserves)):
give your own helpers any other name.

Loaded sprite shaders hot reload like textures. One that doesn't compile is
an error with the line in your file (`dissolve.wgsl:6:12: error: ...`), also
listed by `ctx.gfx.shader_status()` with kind `ShaderKind::Sprite` (see
[Shader errors and reloads](3d-shaders.md#shader-errors-and-reloads)). An edit that
doesn't compile keeps the last good version drawing. Shaders are checked against what every supported
GPU runs, WebGL2 included, so an error shows up on your machine rather than
in a player's browser.

Sprites are batched by texture, blend mode and material together, so many
sprites with one material cost one draw call, and sprites without a blend
mode or material draw as before. Each different material or blend mode in a
row is its own draw call.

## Full-screen looks

`ctx.gfx.post2d` changes the finished picture of the 2D world: a glow around
bright things, darker corners, other colors, an old television. Set a field
and the next frame has it:

<div class="lang-pair">

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, night: Texture) {
let look = &mut ctx.gfx.post2d;
look.bloom = 0.6;                     // bright things glow
look.vignette = 0.3;                  // dark corners
look.saturation = 0.0;                // gray, on death
look.lut = Some(night);               // a color table
look.crt = Some(d2::Crt::default());  // scanlines, a bulging screen
# }
```

```cpp
{{#include ../../examples/cpp/guide.cpp:post2d}}
```

</div>

The UI is drawn on top of it, sharp and in its own colors; `include_ui` puts
it under the look too. Each camera of a [split screen](viewports.md) gets
the look for its own part. A minimap inside another camera's picture belongs
to that picture, except for your own effects, which run in it with its own view
of the world. A frame without a look is drawn as if none of this
existed; one with a look draws the world into an image as large as the window
first and takes one full-screen pass over it, bloom about ten small ones more.
The `looks2d` example switches each of them on and off.

What glows is what is brighter than `bloom_threshold` (0.7). Sprites with
`BlendMode::Additive` add up past white, so sparks and lasers drawn with it glow
the most.

A color table is a strip of squares: `d2::Post::neutral_lut(16)` makes one that
changes nothing. Put it into a corner of a screenshot, grade the whole picture in
a paint program, cut the strip out again and load it as a texture.

### Effects of your own

An effect is WGSL with one function, called for every pixel:

```wgsl
{{#include ../../assets/shaders/shock.wgsl}}
```

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, at: Vec2, radius: f32) {
let shock = ctx.gfx.load_effect2d("shaders/shock.wgsl");
let mut wave = d2::ScreenEffect::new(shock);
wave.params = (ctx.gfx.shader_values(shock)).numbers(&[
    ("center", at.into()),
    ("radius", radius.into()),
    ("push", 12.0.into()),
]);
ctx.gfx.post2d.effects = vec![wave];
# }
```

`p.color` is the picture so far, `p.uv` goes from 0 to 1 over the camera's part
of the screen, `p.world` is the place in the world, `p.screen` and `p.size` count
pixels and `p.time` is in seconds. `screen_color(uv)` reads the picture anywhere,
`world_to_uv` and `uv_to_world` go between the two. Its values have
[names](3d-shaders.md#values-with-names); in an effect without them the four
`material.params` and `material_sample0(uv)` and `material_sample1(uv)` read what the
`d2::ScreenEffect` brings. Colors are linear, with 1 as white and more where it
will glow. Several effects run in the order of the list, before the looks above.
Like sprite shaders, an effect reloads when its file is saved, and an error says
the line.

## Particles

Dust, sparks, smoke and pickup flashes come from one component: a
`d2::ParticleEmitter` next to a `d2::Transform`. It spawns small sprites at a
`rate` per second or in bursts, moves them with `gravity` and `drag`, and
draws them with the sprites. Its settings use the same words as the 3D
emitter's ([Particles](3d-effects.md#particles)), in pixels: a lifetime, speed, size
and rotation range each, a spawn shape, a size curve (`ParticleCurve`) and a
color gradient (`ParticleGradient`) over each particle's life, an optional
image or sprite sheet, and world or local space. This campfire is three
emitters: smoke under a sprite, fire and sparks over it.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/particles2d.rs:particles2d}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:particles2d}}
```

</div>
</div>

The `particles2d` example (`cargo run --example particles2d`) adds a trail that
follows the mouse and confetti on click.

- **Where they start**: `ParticleShape::Point`, `Circle { radius }` (moving
  outward), `Cone { angle }` (up to `angle` radians from up) or
  `Rect { size }`. "Up" is toward the top of the screen (`-Y`), turned
  by the transform's rotation.
- **Which way**: as the shape says, or with `with_direction` along an axis
  (`ParticleDirection::Axis(Vec2::Y)` for rain), any way (`Random`) or away from
  the middle (`Outward`). `with_turbulence` bends the paths with swirls,
  `with_speed_over_life` slows particles down or speeds them up, `with_spin`
  turns them, and `with_stretch` draws them long along their way, like sparks
  and rain.
- **When**: a `rate`, a `burst`, a burst that comes again (`with_burst_every`),
  a `with_delay` before it begins (smoke after a flash). `with_prewarm(true)`
  starts a looping emitter as if it had run for a while.
- **One by one**: `emitter.emit(ParticleSpawn::at(place).with_velocity(v))` adds
  one particle with its own place, speed, size, turn and color.
- **Drawing order**: every particle of an emitter is a sprite at the
  emitter's `z`, so emitters sort with sprites and tilemaps by `z`
  (higher on top), and within an emitter the newest particles draw on top.
  The emitter's `blend` takes the sprite [blend modes](#blend-modes-and-sprite-shaders)
  (`Additive` for fire and sparks), and `material` a `SpriteMaterial`; each
  emitter is one batch.
- **Images**: without `texture`, particles are white squares tinted by the
  gradient. `ctx.gfx.load_texture("shape:glow")` is a soft round dot, and there
  is `shape:smoke`, `shape:flame`, `shape:spark`, `shape:star` and `shape:ring`.
  `with_colors` gives each particle one of several colors. `with_sheet(columns, rows)` plays a sprite sheet's frames over
  each particle's life. `size` is the width; the height follows the image's
  (or frame's) shape.
- **World or local**: in `ParticleSpace::World` (the default), a particle
  stays where it was born when the emitter moves; in `Local` it moves,
  turns and scales with the emitter.
- **When it runs**: the engine advances emitters at the end of the
  `Animate` phase (`Systems::UPDATE_PARTICLES`) and draws them after the
  sprites (`Systems::DRAW_PARTICLES`). `burst(n)` queues more at any time
  (C++: `ctx.particle_burst2d(e, n)`); `looping: false` with a `duration`
  stops the rate after that many seconds. Headless runs skip it unless
  `Game::headless_frames` is on; `emitter.update(dt, &transform)` steps one
  by hand. Equal seeds and frame steps give equal particles.
- **Cost**: each emitter's pool is allocated when it is made
  (`max_particles`, default 1,024), and expired particles free their slots
  without allocating. Emitters advance on all cores. On an Apple M4 Max, one
  frame of about 100,000 living particles (spawning, moving, expiring,
  drawn as sprites, ordered and batched; `cargo run --release -p ponko_bench
  -- particles2d`) took 0.84 ms of CPU from ten emitters and 0.83 ms from one;
  with the emitters at two different `z`, sorting the frame's sprites made it
  2.0 ms.

### Effects that play once

Dust on landing, sparks on a hit, a puff when an enemy goes. An effect is a
file, made in [the editor](new-editor.md#effects) or by hand:

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, feet: Vec2, wall: Vec2, normal: Vec2, torch: Entity) {
ctx.play_effect("effects/dust.json", feet);
ctx.play_effect("effects/sparks.json", wall).facing(normal); // up points along the normal
ctx.play_effect("effects/glow.json", Vec2::ZERO).attached_to(torch); // follows it, at this offset
# }
```

An effect file is an ordinary prefab whose entities have emitters: all of them
play, each where the prefab has it. So a level or another prefab can hold it
too, and `ctx.spawn_prefab` spawns one that goes on, like a fire. Only the
emitters of the file are played, not its sprites or lights. The file is read
the first time (`ctx.load_effect` reads it ahead), and again when it changes
while the game runs. If it is missing, the console says so once and nothing is
played.

The same with settings made in code:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, puff: &ponko::d2::ParticleSettings, feet: Vec2, wall: Vec2, normal: Vec2, torch: Entity) {
ctx.play_effect(puff, feet);
ctx.play_effect(puff, wall).facing(normal); // up points along the normal
ctx.play_effect(puff, Vec2::ZERO).attached_to(torch); // follows it, at this offset
# }
```

The effect's entity goes away by itself once the last particle is gone, and
its memory is used again for the next effects. Settings that loop play for one
`duration`. In 3D the call is the same with `d3::ParticleSettings` and a `Vec3`
or a `d3::Transform` (+Y points along the normal). If the entity an effect
follows goes away, the effect finishes where it was. In C++:
`ctx.play_effect(puff, feet)`, `ctx.play_effect(puff, wall, normal)` and
`ctx.play_effect_on(torch, puff)`, with the path of an effect file in place of
`puff` too. The newer settings (delay, spin, trails along the way, changing speed
and more) are only in effect files there, not in the settings structs.

An emitter you spawn yourself does the same with
`ParticleEmitter::new(settings).then_despawn()`; `stop()` ends its emission and
lets the living particles finish, and `is_finished()` says when they have.

The simulation counts the time until such an entity goes, by the longest
lifetime in the settings. So it goes in the same tick on every machine, on a
server and in headless runs too, which lockstep needs for an emitter you spawn
yourself. An effect of `play_effect` is output, a [derived
entity](ecs.md#derived-entities): one player may see it while others don't. It
isn't in saves, and one that began in ticks a rollback runs again starts
again.

Emitters are reflected as `"ParticleEmitter2D"`, so the inspector, the MCP
tools and scenes see and edit their settings; the image is saved by its file
name like a sprite's. Living particles aren't saved (a loaded emitter starts
empty), and emitters with a `SpriteMaterial` or an image made in code aren't
saved, as for sprites.

## 2D lights and shadows

Lights are components too. A `d2::PointLight` shines from its entity's
`d2::Transform`, a `d2::SpotLight` shines a cone along the transform's
rotation, and a `d2::DirectionalLight` (a sun or moon, no transform needed)
lights the whole view from one direction. A light makes its place brighter,
at most twice as bright as it is drawn. For a night or a cave, first make the
level dark: the ambient light (`ctx.gfx.set_ambient_light2d`, or `light_2d` in
the level's [look](looks.md)) is what places no light reaches get. It can go
with the [time of day](looks.md#days-and-seasons-in-2d), and so can lamps. With
`shadows: true`, a light is blocked by `d2::Occluder` shapes: a box, a
circle, a polygon, a thin line, or the outline of a tile map's walls.

<div class="lang-pair">
<div>

```rust
# use ponko::d2::*;
# use ponko::tilemap::TileMap;
# let tiles = ctx.gfx.create_texture(32, 16, &[200; 32 * 16 * 4]);
# let tile_normals = ctx.gfx.create_texture(32, 16, &[128; 32 * 16 * 4]);
# let crate_box = tiles;
# const WALL: u16 = 1;
# let mut map = TileMap::new(SpriteSheet::new(tiles, 16, 16), 20, 15);
# for y in 0..15 { for x in 0..20 {
#     map.set(x, y, Some(if x == 0 || y == 0 || x == 19 || y == 14 { WALL } else { 0 }));
# } }
// Dark blue where no light reaches; this turns 2D lighting on.
ctx.gfx.set_ambient_light2d(Some(Color::rgb(0.1, 0.11, 0.18)));
// A warm torch whose light the walls and the crate block.
ctx.world.spawn((
    Transform::at(vec2(160.0, 120.0)),
    PointLight {
        color: Color::rgb(1.0, 0.6, 0.3),
        range: 250.0,
        shadows: true,
        ..Default::default()
    },
));
// A lantern: a cone along its rotation (here, to the right).
ctx.world.spawn((
    Transform::at(vec2(60.0, 60.0)),
    SpotLight { outer_angle: 0.4, ..Default::default() },
));
// The walls (tile 1) of the map cast shadows; so does a crate.
ctx.world.spawn((Transform::at(Vec2::ZERO), map, TileShadows::of([WALL])));
ctx.world.spawn((
    Transform::at(vec2(220.0, 150.0)),
    Sprite::new(crate_box),
    Occluder::rect(vec2(16.0, 16.0)),
));
// Bumpy tiles: light shades their bevels.
ctx.gfx.set_normal_map(tiles, Some(tile_normals));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:lights2d}}
```

</div>
</div>

The `lights2d` example (`cargo run --example lights2d`) is a tile dungeon with
wandering coloured lights, a lantern at the mouse and normal-mapped walls and
crates; L adds a hundred lights and N turns the normal maps off.

- **What it lights**: the world: sprites, tile maps and particles. Lights
  add up; the result multiplies what was drawn, so a light at 1.0 shows
  sprites at their own color, and brighter lights (`intensity` above 1)
  brighten them up to twice. Screen-space UI and text are never lit.
- **Fading**: point and spot lights fade from full at the centre to nothing
  at `range` pixels; `falloff` shapes the curve (1 straight, 2 the default,
  higher stays bright longer). A spot light covers `outer_angle` radians to each
  side of its rotation, with the last `softness` of that fading out.
- **Shadows**: each light with `shadows: true` is blocked by the edges of the
  occluders within its range (a directional light: within the view). The
  occluder itself stays lit; only what is behind it goes dark. Occluders
  turn, scale and mirror with their transform. `TileShadows` merges a map's
  walls into one outline, so a wall of a hundred tiles is a few edges, and
  follows the map: a wall that breaks lets the light through. In a level from
  Tiled or LDtk, [name the walls once](tiles.md#walls-that-block-light).
  Shadows are hard-edged.
- **Normal maps**: `ctx.gfx.set_normal_map(texture, Some(normals))` gives every
  sprite and tile drawn from `texture` a normal map: an image of the same size
  in tangent space, green pointing up the image (the common "OpenGL" style).
  Light then shades the bumps from its direction, using its `height` above
  the world (and a directional light's `elevation`). Normals turn with the
  sprite and flip when it is mirrored. Sprites without a normal map are lit
  flat. Additive and multiply sprites and clipped (UI-masked) sprites skip
  normal mapping.
- **Cost**: nothing without lights. With no light component and no ambient
  light, a frame draws exactly as before, makes no GPU resources and spends
  only three empty component counts on the CPU. Lights without shadows are
  one instanced draw; each shadowed light adds its shadow volumes and one
  draw. On an Apple M4 Max (Metal, 1920x1080, 2,000 sprites; `cargo run
  --release -p ponko_bench -- lights2d`), a frame took 0.33 ms unlit,
  0.55 ms with 100 lights, about 1 ms with 100 shadowed lights and 200
  occluders (0.3 ms of it CPU, 0.16 ms gathering the shadow edges), and
  1.8 ms with normal maps on top.
- **WebGL2**: the same on WebGL2 as on WebGPU and native; the browser smoke
  test's `lights2d` fixture runs it on Chromium's WebGL2.
- **From C and C++**: the light components are plain structs
  (`ponko::point_light2d` and the others, from `point_light2d_default()`),
  and the context has `set_occluder2d_rect` (and `_circle`, `_polygon`,
  `_line`), `set_tile_shadows`, `set_ambient_light2d` and
  `set_normal_map`.

Lights are reflected as `"PointLight2D"`, `"SpotLight2D"`,
`"DirectionalLight2D"` and `"Occluder2D"`, so the inspector, the MCP tools and
scenes see and edit them.

## Hot reload

Save an image in your editor and the running game shows the new version
within a quarter of a second: textures loaded with `load_texture` are
reloaded when their file changes, under the same handle, so every sprite
using them updates by itself. Fonts (`load_font`) and sounds (`load_sound`)
reload the same way, and so do [data files](data-files.md),
[levels and prefabs](scenes.md#a-level-that-is-saved-while-the-game-runs),
[Tiled and LDtk maps](tiles.md), [UI files](ui-files.md), shaders,
materials and [3D models](3d-models.md#models-while-the-game-runs). A file that
can't be read or decoded mid-save keeps the old version. It's on by default
in debug builds and off in release builds; `Game::hot_reload(bool)` or
`PONKO_HOT_RELOAD=1`/`0` changes that.

If you computed something from an image (a level read from its pixels, a
collision mask), redo it when the texture shows up in `reloaded_textures`:

<div class="lang-pair">
<div>

```rust
# struct Level(Texture);
Game::new("Art test", 1280, 720)
    .hot_reload(true) // the default in debug builds
    .system(|ctx: &mut Ctx| {
        let level = ctx.world.resource::<Level>().0;
        if ctx.assets.reloaded_textures().contains(&level) {
            println!("level.png changed: rebuilding the map");
        }
    })
    .setup(|ctx| {
        let level = ctx.gfx.load_texture("level.png");
        ctx.world.insert_resource(Level(level));
    })
    .run();
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:hot_reload}}
```

</div>
</div>

An image can be saved at another size too. A sprite without a region, an
image in the UI and a 3D material show all of the new one; a region keeps
its place in pixels, so a sheet that gets another row or column shows the
frames it had, and the game reaches the new ones once it cuts the sheet
again. The handles a game holds keep the size they were loaded with
(`texture.width()`): `ctx.gfx.texture_size(texture)` is the size now, and
loading the file again returns the same handle with it:

<div class="lang-pair">
<div>

```rust
# use ponko::sheet::Animation;
# fn walk(ctx: &mut Ctx, hero: Entity) {
if ctx.assets.reloaded_files().iter().any(|name| name == "hero.png") {
    let sheet = SpriteSheet::new(ctx.gfx.load_texture("hero.png"), 32, 32);
    ctx.world.insert(hero, Animation::new(sheet, 0..sheet.len, 10.0));
}
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:hot_reload_sheet}}
```

</div>
</div>

A region outside an image that got smaller is cut off, and the console names
the file. It also says when an image and its normal map no longer have the
same size. A particle's `with_sheet(columns, rows)` always divides the whole
image, so change it along with the file.

A file caught halfway through saving fails to decode and is tried again on
the next save, and one past the [image limits](security.md#image-size-limits) is refused as it
is at loading; the old image stays. Checking costs one file `stat` per loaded
texture, four times a second.

## Screenshots

<div class="lang-pair">
<div>

```rust
if ctx.input.key_pressed(Key::F12) {
    ctx.gfx.save_screenshot("shot.png");
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:screenshot}}
```

</div>
</div>

### Image formats

The format of a file is read from its first bytes, so a JPEG saved as
`background.png` still loads. PNG is always built in. The rest are cargo
features, none of them tied to `3d`:

| Feature | Format | On by default |
|---|---|---|
| (always) | PNG | yes |
| `image-jpeg` | JPEG | yes |
| `image-webp` | WebP | |
| `image-bmp` | BMP | |
| `image-tga` | TGA (found from the `.tga` extension) | |
| `image-gif` | GIF (first frame) | |
| `image-tiff` | TIFF | |
| `image-ico` | ICO | |
| `image-qoi` | QOI | |
| `image-pnm` | PNM | |
| `image-dds` | DDS (uncompressed) | |
| `image-hdr`, `image-exr` | Radiance HDR, OpenEXR (read as 8-bit color) | |
| `image-formats` | all of the above | |

```toml
# Cargo.toml: WebP too, and no JPEG decoder in the build
ponko = { version = "0.2", default-features = false, features = ["window", "audio", "image-webp"] }
```

A file in a format the build leaves out fails with an `Unsupported` error
(a panic from `load_texture`) that names the feature to turn on, for
example: `"tile.webp" is a WebP image, but this build of ponko doesn't read
WebP: turn on its `image-webp` cargo feature`. Builds without the default
features, such as a headless server, carry no JPEG decoder. The `3d` feature
turns on `image-jpeg` and `image-hdr` for glTF textures and environment maps;
for skies in `.exr` files, turn on `image-exr` too. The C library builds with
the engine's defaults and has `image-exr` as a feature; choosing the other
image formats from C is not exposed yet.

`save_screenshot` saves the next frame as a PNG once it
has been drawn, even while the window is hidden. Headless runs have no
frames, so it does nothing there.

## Compressed textures

Images in PNG or JPEG are unpacked to 4 bytes a pixel on the GPU, however
small the file. Block-compressed textures stay compressed in video memory:
a color texture in BC7 takes a quarter of that, a normal map in BC5 a
quarter and a one-channel mask in BC4 an eighth, and they load faster, as
their mipmaps are made ahead of time instead of at load. Turn on the
`compressed-textures` feature and load `.ktx2` (or `.dds`) files like any
other texture:

```toml
# Cargo.toml
ponko = { version = "0.2", features = ["3d", "compressed-textures"] }
```

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let bricks = ctx.gfx.load_texture("bricks.ktx2");
# let _ = bricks;
# }
```

`ponko textures` makes them from your images, once, at build time. It
converts every PNG and JPEG under a folder (default `assets`) into a
`.ktx2` file next to it, with its mipmaps, and skips those already up to
date (to keep loading `bricks.png` and ship it compressed instead, let
[`ponko cook`](packaging.md#cooking-assets-ponko-cook) or `ponko package`
cook it under its own name):

```sh
ponko textures assets
ponko textures assets --check   # in CI: fail if a .ktx2 is missing or stale
```

Encoding takes every core: each image being encoded gets a Basis Universal
encoder with a thread per core, and `ponko cook` encodes one image per core
at once. The encoders are made once and reused until the command exits,
because dropping one could hang on a busy machine (its job pool's shutdown
can miss waking a worker); the memory they keep is what encoding the images
took at the peak anyway.

A `textures.json` in that folder says what each image is, by path or
pattern (`*` within a folder name, `**` across folders, so `**/*.png` is
every PNG, at the top too; an exact path wins
over patterns, and a longer pattern over a shorter one):

```json
{
  "default": "color",
  "textures": {
    "**_normal.png": "normal",
    "**_orm.png": "linear",
    "**_mask.png": "mask",
    "ui/**": "ui",
    "hero.png": { "kind": "color", "basis": true }
  }
}
```

| Kind | For | Becomes |
|---|---|---|
| `color` (the default) | colors, read as sRGB | BC7 sRGB |
| `linear` | data that isn't a color: ORM, flow maps | BC7 |
| `normal` | normal maps, of 3D materials, terrain, decals and [2D lights](#2d-lights-and-shadows) | BC5: X and Y; the engine's shaders rebuild Z (in your own: [`ponko_normal_from_map`](3d-shaders.md#custom-shaders)) |
| `mask` | one channel, in red | BC4 |
| `ui` | UI and pixel art, which must stay sharp | RGBA8, no mipmaps |
| `skip` | images the game reads as pixels | not converted |

BC formats are what desktop GPUs sample (Windows, macOS, Linux, and
browsers on desktops). A GPU without them, such as most phones, still
loads the files: the engine decodes them to RGBA8 at load, as it does for
textures whose width or height isn't a multiple of 4. They then take as
much memory as a PNG.

For a game that also runs on phones, `"basis": true` keeps a texture as
Basis Universal UASTC instead, and the engine transcodes it at load to
what the GPU samples: BC7 or BC5 on desktops, ASTC or ETC2 on phones
(EAC RG11 for normal maps), RGBA8 where there is none. That needs the `basis-universal` feature (the
Basis Universal transcoder, C++ built with your C++ compiler) and costs
time at load: in the measurement below, transcoding made loading slower
than the PNGs. **Web builds have no Basis Universal transcoder**: there a
UASTC file fails with an `Unsupported` error, so give the web BCn files.

Compressed textures work wherever textures do: in materials (a BC5 normal
map is read as one), texture arrays (every layer a `.ktx2` of the same
size and format; mixed with image files, every layer is decoded to RGBA8),
[streaming](streaming.md), where a budget keeps a smaller mip level of the
file resident, and hot reload, where a `.png` may even be replaced by its
`.ktx2`. The asset inventory and residency budgets count their compressed
bytes. `update_texture` on one turns it into an RGBA8 texture. Without the
feature, loading a `.ktx2` fails with an `Unsupported` error naming it.
Cube maps, 3D textures and Basis ETC1S files aren't read yet. The KTX2
textures of glTF files (`KHR_texture_basisu`, which `ponko cook` writes) are
kept as blocks too, when the GPU has their format (UASTC needs
`basis-universal`); a model's occlusion merged into its metallic-roughness
texture must come merged, as the cook writes it, or it is decoded to RGBA8
to merge. The C library has the
same features (`cargo build -p ponko_ffi --features compressed-textures`);
its released builds leave them out.

Measured on an Apple M4 Max (Metal) with a busy machine, a release build,
reading, decoding and uploading 18 material textures of 1024 x 1024 (six
color, six normal and six mask) with their mip chains, the median of three
runs (`src/render/compressed_bench.rs` says how to repeat it):

| Files | GPU memory | On disk | Load |
|---|---|---|---|
| PNG, mipmaps made on the GPU | 96.0 MiB | 32.2 MiB | 575 ms |
| KTX2, BC7/BC5/BC4 | 20.0 MiB | 18.0 MiB | 69 ms |
| KTX2, UASTC transcoded at load | 24.0 MiB | 22.5 MiB | 1582 ms (PNG in the same run: 1333 ms) |

The web wasn't measured: there is no headless browser GPU to measure it
on.
