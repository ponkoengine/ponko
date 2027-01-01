# Camera, text and UI

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS) (Ember Hop's following camera, both
> games' text). Tests: `tests/camera_rigs.rs`, `tests/ui.rs`,
> `text_shaping_render_test.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: the packaged games
> run in a window on Linux (software Vulkan under Xvfb), macOS and Windows
> (DirectX 12, WARP when there is no GPU); Coin Dash also runs in headless
> Chromium and WebKit on WebGL2; offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

Big worlds need a camera, and games need words on screen. Everything here is
drawn with sprites, so it batches with the rest of the frame.

## World space and screen space

There are two kinds of coordinates:

- **World units**: sprites, `ctx.gfx.draw`, and the shapes below. They go
  through the camera.
- **Window pixels**: UI and text, drawn on top of the world. `(0, 0)` is the
  window's top-left. Use `DrawParams::default().with_space(DrawSpace::Screen)` to draw a sprite
  in window pixels (an icon in a HUD); see [Coordinate spaces](drawing.md#coordinate-spaces).

The default camera shows world point `(0, 0)` at the top-left at zoom 1, so
until you move it, world units are window pixels.

## The camera

`ctx.camera` is a [`d2::Camera`](https://docs.rs/ponko/latest/ponko/d2/struct.Camera.html) (C++:
`ctx.camera()` / `ctx.set_camera(c)` with the same two fields):
`position` (the world point at the window's top-left) and `zoom` (window
pixels per world unit). Its methods do the usual jobs:

| Want to | Call |
|---|---|
| follow something | `ctx.camera.look_at(hero)` every frame, or a [rig](#camera-rigs) |
| zoom toward the mouse | `ctx.camera.zoom_at(ctx.input.mouse_pos(), 1.1)` |
| know what the mouse points at | `ctx.mouse_world()` |
| keep a name over a unit | [`pin_to`](ui.md#names-and-bars-over-things) |
| skip work for things off screen | `ctx.camera.visible_rect().contains(p)` |

The size of a level is no reason to spawn less of it: sprites, 2D skeletons,
particles and tiles that neither this camera nor one of `ctx.views2d` sees
are left out before they are sorted or sent to the GPU. (What you draw
yourself with `ctx.gfx.draw` is always drawn.) The built-in systems that
draw them run in `Phase::Draw`, so move the camera before that phase: after
it, a jump to another place shows that frame without what is new there.

For looking around a big world, add the ready-made system:

<div class="lang-pair">
<div>

```rust
Game::new("Colony", 1280, 720)
    .system(ponko::camera::camera_controls) // right/middle drag pans, wheel zooms
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:camera_controls}}
```

</div>
</div>

The ants example starts zoomed out to fit every colony:

<div class="lang-pair">
<div>

```rust
# let bounds = vec2(3200.0, 1800.0);
let fit = ctx.window_size() / bounds;
ctx.camera.zoom = fit.x.min(fit.y);
ctx.camera.look_at(bounds / 2.0);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:camera_fit}}
```

</div>
</div>

## Camera rigs

Most games want more than `look_at(hero)`: a camera that eases after the
hero, lets it move a little without scrolling, shows more of where it is
heading and stops at the level's edges. The rigs do that. Each is a plain
struct that holds the camera's state. Keep it as a resource and put a
[`CameraTarget`](https://docs.rs/ponko/latest/ponko/camera/struct.CameraTarget.html)
on the entity it follows, and the engine updates it every frame, after
everything moved: no camera code. Or keep it anywhere and update it
yourself. They move the camera the same way at 30, 60 and 144 frames a
second: their smoothing is solved exactly, not stepped. Leave them out and
nothing changes.

| Rig | For |
|---|---|
| [`d2::FollowCamera`](https://docs.rs/ponko/latest/ponko/d2/struct.FollowCamera.html) | following a hero: dead zone, look-ahead, offset, level bounds |
| [`d2::MapCamera`](https://docs.rs/ponko/latest/ponko/d2/struct.MapCamera.html) | a map larger than the window, [steered by the player](#steering-over-a-map); `d3::MapCamera` is the same in 3D |
| [`d2::PixelPerfect`](https://docs.rs/ponko/latest/ponko/d2/struct.PixelPerfect.html) | pixel art: a whole-number zoom, a camera on the pixel grid |
| [`camera::CameraShake`](https://docs.rs/ponko/latest/ponko/camera/struct.CameraShake.html) | shake that grows with "trauma", in 2D and 3D |
| `d3::OrbitCamera`, `d3::FirstPersonCamera`, `d3::ThirdPersonCamera` | 3D: see [Camera rigs in 3D](3d-camera.md#camera-rigs) |

### Steering over a map

Strategy games, tower defence, city builders and tactics have a map the player
moves over. One resource does it, and the engine runs it:

```rust
use ponko::d2::MapCamera;
let level = Rect::new(0.0, 0.0, 4000.0, 3000.0);
ctx.world.insert_resource(MapCamera::new(vec2(500.0, 400.0)).with_bounds(level));
```

In 3D it is `d3::MapCamera`, with hills if you say how high the ground is:

```rust
{{#include ../../examples/strategy.rs:map_camera}}
```

| The player | uses |
|---|---|
| moves | WASD, the arrow keys, the edges of the screen, a drag with the middle button or one finger |
| zooms | the wheel, a trackpad, two fingers; what is under the pointer stays there |
| turns (3D) | Q and E, two fingers |

The map is crossed in the same time far out and close in. The camera goes on
while the game is paused, and leaves the keys and the mouse to an open menu. An
action called `map_move`, `map_turn` or `map_zoom` takes the place of its keys, so
the player can choose their own. `go_to(point, seconds)` flies to a place,
`ground_under(ctx.input.mouse_pos())` is the spot to send units to in 3D, and
`edge = 0.0` turns the screen's edges off. The speeds, limits and tilt are fields.
The [strategy example](https://github.com/ponkoengine/ponko/blob/main/examples/strategy.rs)
has 200 units on hills. C and C++ don't have this camera yet.

### Following something

<div class="lang-pair">
<div>

```rust
use ponko::d2::FollowCamera;
# let hero = ctx.world.spawn((d2::Transform::at(vec2(400.0, 300.0)),));

// Once, in setup: the rig as a resource...
let follow = FollowCamera::default()
    .with_dead_zone(vec2(32.0, 48.0)) // move this much without scrolling
    .with_look_ahead(vec2(48.0, 0.0)) // show more of where it's heading
    .with_bounds(Rect::new(0.0, 0.0, 4000.0, 720.0)); // never past the level
ctx.world.insert_resource(follow);
// ...and the entity it follows.
ctx.world.insert(hero, CameraTarget);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:camera_target}}
```

</div>
</div>

The engine's `update_camera_rigs` (at the end of `Phase::Animate`, after the
frame systems and the animation moved things, before `Phase::Late`) reads
the target's `Transform` and moves `ctx.camera`. The first frame with a
target, and whenever another entity becomes the target (a respawn, a new
level), the camera cuts to it. With no target (a title screen) the rig
leaves the camera alone, so the game can move it. The same works in 3D with
the [3D rigs](3d-camera.md#camera-rigs).

From C, `ponko_ctx_set_follow_camera2d_rig(ctx, &rig)` keeps the rig in
the world (`NULL` takes it away; `ponko_ctx_follow_camera2d_rig` reads its
state back) and `ponko_ctx_set_camera_target(ctx, entity, true)` marks the
entity (`false` unmarks it, `ponko_ctx_camera_target` finds it); the 3D
rigs have the same pair (`_orbit_camera_rig`, `_first_person_camera_rig`,
`_third_person_camera_rig`). C++ wraps them as the rig's `keep(ctx)`,
`kept(ctx)` and `remove_kept(ctx)`, and `ctx.set_camera_target`.

### Rooms

For a house to walk into, a dungeon, or one-screen rooms joined by doors, place
a camera area in each room: in the editor *Add > Camera Area*, whose edges you
drag, or in the level file.

```json
{ "EntityName": "Shop", "Transform2D": { "position": [2624, 0] }, "CameraArea2D": { "size": [320, 180] } }
```

While the target is in the area, the camera shows nothing outside of it. When it
comes into another one, through a door, after a load or because the game put it
there, the camera cuts to that; with `"glide": 0.4` it takes so many seconds to
come over, for rooms side by side. (A target that is put farther away than the
view is wide is always cut to.) Of areas inside each other the smallest counts,
and one smaller than the view is shown in its middle. Outside of all areas the
camera has the rig's own bounds, or the level's. In code it is a
[`d2::CameraArea`](https://docs.rs/ponko/latest/ponko/d2/struct.CameraArea.html);
in C `ponko_ctx_set_camera_area`, in C++ `ctx.set_camera_area`.

### A rig of your own

A rig you keep yourself (a second camera, a split screen) you update
yourself, once a frame, after the thing it follows moved:

<div class="lang-pair">
<div>

```rust
use ponko::d2::FollowCamera;
# let hero = vec2(400.0, 300.0);
# let mut follow = FollowCamera::default();

let dt = ctx.time.frame_dt();
follow.update(&mut ctx.camera, hero, dt);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:follow_camera}}
```

</div>
</div>

The first update puts the camera on the target at once; so does `snap` (a
respawn, a new level). `smoothing` (0.126 s by default) is its
half-life, as in the 3D rigs: after that long, half of the way is left. 0
sticks to the target. The look-ahead turns the way
the target moves; a game that knows which way its hero faces can set
`facing` itself. [Ember Hop](ember-hop.md#camera-particles-and-sound)
follows its hero with the engine's rig and no camera code.

Give the rig a world position. An entity's `Transform` is already in the
world when it has a parent (see [the hierarchy](hierarchy.md)), so a rig can
follow a child, a rider's head or a turret, the same way.

### Pixel art

Say on the game what size the art is drawn for:

<div class="lang-pair">
<div>

```rust
Game::new("Crab Quest", 1280, 720)
    .pixel_art(320, 180) // the world is 320 x 180 art pixels, whatever the window
#   .run_headless(0);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:pixel_art}}
```

</div>
</div>

- **Textures are sharp**: files, sprite sheets, Aseprite files, tilesets, video
  and textures made in code, also after a hot reload. Write the exception:
  `ctx.gfx.set_texture_filter(portrait, TextureFilter::Linear)`.
- **All pixels are the same size.** The main 2D camera shows each art pixel as
  the largest whole number of the display's pixels that fits, never 2.5 of them,
  also on a display scaled by 1.5 and in a browser.
- **Nothing shimmers or shakes.** The world is drawn from whole pixels of the
  display while the camera moves smoothly, so the player it follows stands still
  on the screen; `ctx.camera.position` keeps where you put it. This works with a
  `FollowCamera` and with a camera of your own.
- **UI and text** are drawn at the display's own density and stay smooth.

A window that isn't an exact multiple of the picture has room left: at
1000 x 700 the art above is drawn 3 times as big and 333 x 233 pixels of the
world fit. Take one of two ways:

- **Show more of the world** (the default), for levels larger than the screen.
  Paint skies and backgrounds larger than the picture, up to twice its size.
- **Bars around exactly the picture**, for a game of rooms as large as the
  screen, or one that hides something just outside it:

<div class="lang-pair">
<div>

```rust
Game::new("Crab Quest", 1280, 720)
    .pixel_art(320, 180)
    .with_bars(Color::BLACK) // never more than the picture
#   .run_headless(0);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:pixel_art_bars}}
```

</div>
</div>

The bars cover the world and not the UI: screens and HUDs are laid out in the
picture, so a score in a corner is in the picture's corner. Drawing of your own
in window pixels finds it with `ctx.camera.screen_rect()`. Split screen divides
the picture. In a [project file](project.md) it is `"bars": "#000000"` beside
`"pixel_art"`, and `ctx.camera.bars` changes it while the game runs.

A game that isn't pixel art has the same choice. By default a larger window shows
more of the world; `.window_fit(WindowFit::Scale)` shows the game's own size
larger and a little more at two sides; `.with_bars(color)` shows exactly it.

The engine sets `ctx.camera.zoom` at the start and when the window changes. Look
closer with a whole multiple (`ctx.camera.zoom *= 2.0`).

A game with pixel art and cameras of its own can take the parts.
`.default_texture_filter(TextureFilter::Nearest)` (C++:
`.default_texture_filter(ponko::texture_filter::nearest)`) is the sharpness alone.
`d2::PixelPerfect` is the grid alone: apply it after whatever placed the camera,
or give it to the `FollowCamera` (`with_pixel_perfect`). It also says where
exactly the art's size is in the window:

<div class="lang-pair">
<div>

```rust
use ponko::d2::PixelPerfect;

let pixels = PixelPerfect::new(320.0, 180.0); // the size the art is drawn for
pixels.apply(&mut ctx.camera);
let art = pixels.screen_rect(ctx.camera.viewport());
# let _ = art;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:pixel_perfect}}
```

</div>
</div>

### Shake

One call shakes the main camera, in 2D and 3D: 0.2 for a bump, 0.5 for a hit,
1 for an explosion. Hits add up, the shake wears off over a second, and the
camera shakes with its square, so small bumps barely move it. It follows smooth
noise, in window pixels in 2D and as small turns in 3D (a turning camera never
shakes into a wall). With reduced motion nothing shakes.

<div class="lang-pair">
<div>

```rust
# let hit = true;
if hit {
    ctx.shake_camera(0.5);
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:camera_shake}}
```

</div>
</div>

To shake further or longer, insert a `CameraShake` with other numbers as a
resource. A camera of your own, a second player's, has its own `CameraShake`:
`add_trauma`, `update` once a frame, then `apply_2d` or `apply_3d` after that
camera was placed.

For your own smoothing, the rigs' helpers are in `ponko::camera`:
`smooth_damp` (a critically damped spring that eases in and settles
without overshoot; keep its velocity between calls), `damp` (half of the
way left every half-life) and `damp_angle` (the short way round). All three
are exact for a target that holds still, so they don't depend on the frame
rate. C and C++: `ponko_smooth_damp`, `ponko_damp`, `ponko_damp_angle` (and
`_vec2`, `_vec3`; C++ overloads in `ponko::`).

## Screen and world

Every conversion between window pixels (the mouse, UI) and the world, for
both cameras. They take and give window pixels and follow the camera's part
of the window, its `rect` (the whole window unless you split it; see
[Several cameras](viewports.md)):

| Want to | 2D (`ctx.camera`) | 3D (`ctx.scene3d.camera`) |
|---|---|---|
| world point under a window point | `screen_to_world(p)` (`ctx.mouse_world()` for the mouse) | `screen_to_world(p, depth)`: `depth` units ahead |
| ray under a window point | | `screen_ray(p)`: start and unit direction |
| ground point under a window point | | `screen_to_ground(p, height)`: `None` if the ray points away |
| window point of a world point | `world_to_screen(w)` | `world_to_screen(w)`: `None` behind the camera |
| size of the camera's part of the window | `viewport()` | `viewport()` |
| the camera drawing at a window point | `d2::View::camera_at(&ctx.camera, &ctx.views2d, p)` | `ctx.scene3d.camera_at(p)` |

<div class="lang-pair">
<div>

```rust
# let (hero, player) = (vec2(10.0, 20.0), vec3(0.0, 0.0, 0.0));
let label = ctx.camera.world_to_screen(hero);
let clicked = ctx.camera.screen_to_world(ctx.input.mouse_pos());
let cam = &ctx.scene3d.camera;
let (from, dir) = cam.screen_ray(ctx.input.mouse_pos());
let ground = cam.screen_to_ground(ctx.input.mouse_pos(), 0.0);
let cursor = cam.screen_to_world(ctx.input.mouse_pos(), 4.0);
let name_tag = cam.world_to_screen(player + Vec3::Y * 2.0);
# let _ = (label, clicked, from, dir, ground, cursor, name_tag);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:screen_world}}
```

</div>
</div>

## Shapes

In world units, like sprites:

<div class="lang-pair">
<div>

```rust
# let (from, to, tower) = (vec2(0.0, 0.0), vec2(100.0, 50.0), vec2(300.0, 300.0));
ctx.gfx.draw_rect(Rect::new(0.0, 0.0, 200.0, 20.0), Color::hex(0x3a5a40));
ctx.gfx.draw_line(from, to, 2.0, Color::RED);
ctx.gfx.draw_circle(tower, 120.0, Color::BLUE.with_alpha(0.2));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:shapes}}
```

</div>
</div>

C++ rectangles are `{min, max}`; `ponko::rect_at(min, size)` makes one
from a corner and a size, like Rust's `Rect::new`.

## Text

<div class="lang-pair">
<div>

```rust
ctx.gfx.draw_text("Hello", vec2(20.0, 20.0), 24.0, Color::WHITE);
let size = ctx.gfx.measure_text("Paused", 32.0); // for centering
let title = ctx.gfx.load_font("fonts/Title.ttf"); // TrueType or OpenType
ctx.gfx.draw_text_ex("Colony", vec2(20.0, 60.0), TextParams::default().with_font(title).with_size(40.0));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:text}}
```

</div>
</div>

In C++, `draw_text(text, pos, params)` is `draw_text_ex`, with
`ponko::text_defaults()` to start from.

### Outlines and shadows

Text over a moving picture has to stand out from it. Plain text does so by
itself: it gets a **halo**, a thin soft edge that is dark around light letters
and light around dark ones. Over a plain dark or light background you don't see
it; over a bright sky it is what makes white text readable. Text with an outline
or a shadow of its own has no halo, and `with_halo(false)` turns it off.

<div class="lang-pair">
<div>

```rust
let hit = TextParams::default().with_size(28.0);
ctx.gfx.draw_text_ex("-25", vec2(200.0, 80.0), hit.with_outline(Color::BLACK, 2.0));
ctx.gfx.draw_text_ex("Level 2", vec2(200.0, 120.0), hit.with_shadow(vec2(2.0, 2.0), Color::BLACK.with_alpha(0.5)));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:text_edges}}
```

</div>
</div>

`with_shadow_blur` makes the shadow soft; with no offset and a bright color it
is a glow. Widths and offsets are window pixels. The text measures as without
them, whatever is drawn under it.

In the [retained UI](ui.md) labels and buttons take the same:
`.text_outline(color, width)`, `.text_shadow(offset, color)` and
`.text_halo(on)`, and `UiTheme::text_outline`, `text_shadow` and `text_halo` set
them for every text. There the halo is only drawn around text that stands
straight on the game's picture, not on a panel or a button.

- One more quad per letter for an outline, one for a shadow or the halo, at any
  width. A number that pops out of an enemy costs two quads per digit.
- The edges are made from the letters at the size they have on the screen, so
  they are sharp at any size and window scale. A pixel font drawn at its own size
  (or twice, three times that) gets a hard outline in whole pixels.
- Rich text takes one outline and shadow for the whole label.

### Sizes, fonts and the atlas

- `size` is the line height in window pixels; `\n` starts a new line.
- The built-in font is Ubuntu Light (Ubuntu Font Licence).
- Glyphs are rasterized at the screen's real pixel size the first time
  they're drawn and kept in an atlas texture, so text is sharp on Retina
  screens and costs only a lookup per glyph after that. The atlas adds
  1024 x 1024 pages (4 MiB each) as a frame needs them and gives them back once
  they are unused. It holds up to 16, about 4,500 different 64-pixel Chinese
  characters; past that, letters are left out and one warning says so.
- `measure_text` works headless too, so layout code can be tested.

### Other languages: fallback fonts, shaping and right-to-left text

A font covers some scripts and not others; the built-in one has Latin,
Greek and Cyrillic. Symbols come from two more fonts of the engine, so
`"♥ ".repeat(lives)` works in any font: ♥ ★ ☆ ● ■ ♦ ♪ ⚙ ☠ ⚔ and the arrows
← → ↑ ↓ ▶. (A build for the web has the arrows and plain shapes; the feature
`symbol-font` adds the rest, and 324 KB.) A character that no font has is drawn
as a box, and the log names it once.

Give a font a **fallback chain** and every character it lacks comes from the
first font in the chain that has it:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {
let arabic = ctx.gfx.try_load_font("fonts/NotoSansArabic-Subset.ttf").unwrap_or(Font::DEFAULT);
let japanese = ctx.gfx.try_load_font("fonts/NotoSansJP-Subset.otf").unwrap_or(Font::DEFAULT);
ctx.gfx.set_font_fallbacks(Font::DEFAULT, &[arabic, japanese]);
ctx.gfx.set_text_shaping(TextShaping::Auto); // the default
let size = ctx.gfx.measure_text("Level 3: مرحبا", 24.0);
// Installed fonts need the `system-fonts` feature.
if let Ok(system) = ctx.gfx.try_load_system_font("Noto Sans") {
    ctx.gfx.set_font_fallbacks(Font::DEFAULT, &[arabic, japanese, system]);
}
# let _ = size;
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:localized_text}}
```

</div>
</div>

That is enough for scripts whose letters stand alone: Japanese, Chinese,
Korean. Arabic letters join and change shape with their neighbours,
Devanagari reorders vowel signs and stacks consonants, and Arabic and
Hebrew run right to left. Those need the **`text-shaping`** cargo feature
(on by default in the C library):

```toml
ponko = { version = "0.2", features = ["text-shaping"] }
```

With it, every string that isn't plain ASCII goes through
[harfrust](https://crates.io/crates/harfrust), the HarfBuzz project's
shaper in Rust:

- **Shaping**: the font's own substitutions and positioning (OpenType
  `GSUB` and `GPOS`): Arabic joining forms, Indic conjuncts and reordered
  vowel signs, marks placed on their letters, ligatures and kerning pairs.
- **Bidirectional text**: each line is ordered with the Unicode
  bidirectional algorithm, so "Level 3: مرحبا!" keeps "Level 3:" on the
  left and draws the Arabic word right to left after it. Its direction
  comes from its first strong letter; the lines a paragraph wraps onto keep
  the paragraph's, also one that begins with a Latin name.
- **Fallback per run**: a line is split into runs of one script and one
  font (walking the chain), and each run is shaped with its font. A letter
  and its marks always come from one font, if any has them all.
- **Language**: the fonts are told the language of the current string table
  ([Localization](localization.md)), so one that draws a character
  differently in Japanese and in Chinese picks the right form.
- **Line breaks**: wrapped UI text breaks where Unicode's line-breaking
  rules allow (UAX #14): at spaces, between Japanese and Chinese
  characters, and between the words of Thai, Lao, Khmer and Burmese, which
  a dictionary finds. A word too long for its line is broken between
  letters, never between a letter and its marks.

It reaches every text path: `draw_text` and `measure_text`, the retained
UI's labels and buttons (a paragraph that reads right to left starts at
the right with `text::TextAlign::Start`), the immediate widgets, text fields
(the caret and the selection follow the visual order, so a selection that
crosses a change of direction shows as two pieces; arrow keys move through
the letters in reading order, each with its marks) and 3D text.

**Cost.** ASCII strings keep the per-character path: the feature leaves
their layout cost as it was (the `text/layout-ascii-400` benchmark).
`TextShaping::Always` shapes them too, for ligatures and the font's
OpenType kerning in Latin text. A shaped string is cached in font units,
so drawing it again each frame costs a hash and a lookup per glyph; a new
string is shaped once. The feature adds 23 crates and about 2.4 MB to a
window-only release build, 1.1 MB of it the dictionaries for line breaks; a
build with the default features already links the shaper for its inspector
and grows by 20 crates and about 1.6 MB. Each loaded font's file also stays in
memory for the shaper.

**System fonts.** The `system-fonts` feature (desktop only) adds
`load_system_font("Family")` and `set_system_font_fallback(true)`, which
searches the computer's fonts for a character no loaded font has (useful
for text the game can't know, such as player names) and appends the font
it finds to the chain. Without the feature, and on the web, they report
`ErrorKind::Unsupported`. A shipped game should bring its own fonts.

**Not covered yet.** Color emoji: glyphs are rasterized as coverage masks,
so an emoji font's color layers or bitmaps are not drawn (outline emoji
fonts draw in one color). Vertical text is not laid out.
Fonts' variation axes stay at their defaults.

## UI

A few immediate-mode widgets, in the same units as the retained tree's layout
(window pixels at the default scale), for debug overlays and
quick prototypes; a game's menus and HUD belong in the [retained UI](ui.md).
Call them every frame:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ui.rs:hud}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:hud}}
```

</div>
</div>

`ctx.immediate_ui()` hands out the widgets: it borrows their state
(`ctx.ui.immediate`), the graphics service to draw and the input service to
read the mouse, so each call takes only what to draw (C++:
`ctx.ui_panel(rect)`, `ctx.ui_label(pos, text)`, `ctx.ui_button(rect, label)`).
Keep it in a variable for several widgets (`let mut ui = ctx.immediate_ui();`)
and let it go before using `ctx.gfx` or `ctx.input` again.

- `panel(rect)`: a background.
- `label(pos, text)`: text in the style's size and color; returns the space
  it took, so you can stack lines.
- `button(rect, label)`: `true` on the frame it's clicked.
- `ctx.ui.immediate.style` sets colors, text size and padding (C++: `ui_style()`,
  `set_ui_style(s)`). It follows the screen UI's theme: `ctx.ui.set_theme(..)`
  styles the retained tree and these widgets together, and keeps the fields
  set here by hand ([Retained game UI](ui.md)).
- One scale and one theme for both styles: `ctx.ui.set_scale(2.0)` and
  `ctx.ui.set_theme(..)` set the look of the retained tree and of these
  widgets together (see below).
- `ctx.ui.wants_pointer()` says whether the mouse is over UI, so a click on a
  button doesn't also act on the world behind it. `camera_controls` checks
  it before zooming.

### One look for both styles

The immediate widgets read the same scale and theme as the screen's retained
tree, so a debug overlay next to a menu looks like part of it, on a
high-density display too. Positions and sizes you pass are in UI units, the
units of the tree's layout, and the screen's scale multiplies them (text,
the padding in the style, a button's border): `label` returns the size it
took in UI units, so stacking lines needs no change. The mouse and
`covers` stay in window pixels.

```rust
# use ponko::ui::UiTheme;
# fn setup(ctx: &mut Ctx) {
ctx.ui.set_scale(2.0); // the tree and the immediate widgets, together
ctx.ui.set_theme(UiTheme {
    accent: Color::hex(0x2e8b57),
    text_size: 20.0,
    ..Default::default()
});
// An immediate button now has the theme's accent and text size, twice as
// large as the 1x layout says: the tree's buttons look the same.
# }
```

| Retained theme / tree | Immediate widgets |
|---|---|
| `Ui::set_scale` | geometry, text and hit testing, at the same scale |
| `UiTheme` colors (`panel`, `control`, `hover`, `pressed`, `accent`, `text`) | `style` (`panel`, `button`, `button_hovered`, `button_pressed`, `accent`, `text`) |
| `UiTheme::text_size` | `style.text_size` |
| `UiTheme::font` | `ctx.ui.immediate.font` |
| `UiTheme::border_width` | `ctx.ui.immediate.border_width` (a button's border) |

A theme field left at its default keeps the immediate widgets' own default
(their panels are see-through, for overlays; their text is 16 units, not
18), so a game that sets no theme sees no change. A field set by hand, such
as `ctx.ui.immediate.style.text_size = 14.0`, stays through a later
`set_theme`. The retained theme has no spacing besides `border_width`: the
immediate `style.padding` is its own, and scales with the screen. From C,
`ponko_ctx_ui_set_scale` and `ponko_ctx_ui_set_theme_ex` do the same; C++:
`ctx.ui_retained().set_scale(..)` and `.set_theme(..)`. The snippet is
written in Rust; the C and C++ calls above do the same. The immediate
widgets' own font, border and scale read back and change on their own too:
`ponko_ctx_ui_immediate_font`, `ponko_ctx_set_ui_immediate_font`,
`ponko_ctx_ui_immediate_border_width`,
`ponko_ctx_set_ui_immediate_border_width` and
`ponko_ctx_ui_immediate_scale` in C; `ui_immediate_font()`,
`set_ui_immediate_font(f)`, `ui_immediate_border_width()`,
`set_ui_immediate_border_width(w)` and `ui_immediate_scale()` on the C++
`ctx`. The scale is read-only: it follows `set_scale`.

The whole scene from `cargo run --release --example ui`:

```rust
{{#include ../../examples/ui.rs:scene}}
```

## For agents

The control endpoint has `camera.get` and `camera.set`, and `ponko-mcp`
has a `set_camera` tool. Combined with `screenshot`, an agent can look at
any part of a running world.
