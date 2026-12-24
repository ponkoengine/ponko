# The look of a level

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/level_looks.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not covered by an
> image test of its own.
> Missing: a reference game that uses it.

The mood of a level is its light: noon on the beach, blue in the cave. A level
keeps its own sun, sky, fog, weather, picture and start camera, and loading
it shows them, without a line of code:

```json
{ "format": "ponko-world", "version": 1,
  "resources": {
    "LevelLook": {
{{#include ../../tests/level_looks.rs:look}}
    }
  },
  "entities": [ .. ] }
```

Say only what matters: what a look leaves out is as in the look it is based
on, or as the game has it.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/level_looks.rs:load}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:level_look}}
```

</div>
</div>

- **The next level takes this one's look away**, whether it has one itself or
  not: no fog of the cave on the beach. The game is then as it was before the
  first level with a look.
- **Code has the last word.** What it sets after the load counts, also in the
  middle of a fade: a day and night cycle moves the sun, and a level's sun is
  only where it begins.
- `LevelLook::fade(1.5)` goes over to the new light, fog and colours in 1.5
  seconds; the camera, and a sky of another kind, change at once.
  `LevelLook::keep()` leaves everything as it looks.
- `ctx.show_look(look, 20.0)` changes the look with the same level: a storm
  comes up.

A [saved game](storage.md) has the look of its level in it too, but not the
camera's place. How sharp shadows are and how far they reach isn't in a look:
that is up to the player's
[quality settings](3d.md#graphics-quality), whichever level it is.

## Ready-made looks, and your own

A picture of a place needs a dozen settings that fit each other: an evening
has a low sun, more light from the sky, a longer exposure and haze. The looks
that come with the engine have those, one line each. A new 3D project starts
with the sunny day.

| | |
|---|---|
| ![A sunny day](images/look-sunny-day.jpg)<br>`ctx.show_look(Look::SunnyDay, 0.0);` | ![A morning](images/look-morning.jpg)<br>`ctx.show_look(Look::Morning, 0.0);` |
| ![An evening](images/look-evening.jpg)<br>`ctx.show_look(Look::Evening, 0.0);` | ![A night](images/look-night.jpg)<br>`ctx.show_look(Look::Night, 0.0);` |
| ![An overcast day](images/look-overcast.jpg)<br>`ctx.show_look(Look::Overcast, 0.0);` | ![Indoors, with a lamp](images/look-indoors.jpg)<br>`ctx.show_look(Look::Indoors, 0.0);`, and a `PointLight` |
| ![A studio](images/look-studio.jpg)<br>`ctx.show_look(Look::Studio, 0.0);` | ![Flat](images/look-flat.jpg)<br>`ctx.show_look(Look::Flat, 0.0);` |

`Flat` is for 3D things in a 2D game: every colour as it was chosen. In C++
they are `ctx.show_look(ponko::look::evening)`; a level names them
`look:sunny_day`, `look:morning`, `look:evening`, `look:night`,
`look:overcast`, `look:indoors`, `look:studio` and `look:flat`:

```json
"LevelLook": { "based_on": "look:evening", "sun": { "turn": 250 } }
```

Give `sky.land` the colour of your ground, and the ground seems to go on to
the horizon.

A [day and night cycle](3d.md#the-sky-kit) goes through
the night, the morning, the day and the evening by itself, exposure and all.
`DayNight::looks` turns that off.

Several levels share a look by a file of their own, which is a look like that
in a level:

```json
{ "format": "ponko-look", "version": 1,
  "based_on": "look:overcast",
  "fog": { "density": 0.02 },
  "weather": { "kind": "rain", "strength": 0.8 } }
```

Levels name it with `"LevelLook": { "based_on": "looks/storm.json" }`, and say
what is different there. A change of the file changes all of them, with
[hot reload](drawing.md#hot-reload) while the game runs. If it is missing or a
part of it is wrong, that is logged, `ctx.look_problems()` lists it, and the
rest counts.

## What is in it

[`ponko schema`](cli.md#ponko-schema) lists every key with its help and range,
under the resource `LevelLook`. Angles are in degrees, colours are
`"#rrggbb"`.

| Part | Keys |
|---|---|
| `sun` | `height` above the horizon (below 0 it is night) and `turn` (0 is -Z, 90 is +X), `color`, `strength`, `shadows`, `softness_degrees` (of the shadows' edges) |
| `sky` | `kind`: `"clear"`, `"clouds"` or `"flat"`; `light`, `light_tint`, `haze`, `sun_size_degrees`, `stars`, `night_light`, `land`. With clouds: `clouds`, `cloud_height`, `cloud_wind`, `moon`. Flat: `above`, `around`, `below` |
| `fog` | On the ground: `density`, `height`, `falloff`. In the distance: `start`, `end`. `color` (under a flat sky), `sun_glow`, `beams` |
| `weather` | `kind`: `"dry"`, `"rain"` or `"snow"`; `strength`; `wind` and `gusts`, which bend the [grass](grass.md) in dry weather too |
| `picture` | `exposure`, `auto_exposure`, `curve`, `glow`, `contrast`, `saturation`, `temperature`, `tint`, `vignette`, `grain`, `colors` (a [LUT](3d.md#post-processing)) |
| `style` | A [drawn or retro style](styles.md): `light_steps` and `rim`, `outline` and `outline_color`, `pixel_lines`, `pixel_colors`, `dither` and `wobble` |
| `baked`, `baked_on` | The level's [baked light](3d.md#bake-a-level), and the best graphics quality that shows it |
| `camera` | `position`, `look_at`, `view` (the angle from top to bottom) |
| `background` | The colour behind everything, in 2D and under a flat sky |
| `light_2d` | The [light that is everywhere](drawing.md#2d-lights-and-shadows) in 2D |
| `camera_2d` | `center`, `zoom`, `bounds`: the edges of the level, which a [`FollowCamera`](camera-ui.md) without bounds of its own never shows past |

A 2D level uses the last three:

```json
"LevelLook": {
  "background": "#87ceeb",
  "camera_2d": { "bounds": { "min": [0, 0], "max": [3200, 720] } }
}
```

A tool that shows looks lists the ready ones with `LevelLook::ready()`, and
`ctx.fill_look(&look)` says what each key a look leaves out comes to.

What else the engine can do with light and sky, code does:
[Sky, fog and light shafts](3d.md#sky-and-fog).
