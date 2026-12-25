# Particles, trails, decals and text

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/effects.rs`,
> `tests/effect_files.rs`, `tests/held_effects.rs` and the particle, ribbon,
> decal and text render tests. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: offscreen render
> tests, required on Windows (DirectX 12 on the WARP software adapter) and run
> on Linux and macOS only where a GPU is found.

Smoke and sparks, trails behind things, marks on walls and floors, and words
that stand in the world.

| To | Read |
|---|---|
| smoke, fire, magic | [Particles](#particles) |
| sparks and debris | [Sparks, debris and single particles](#sparks-debris-and-single-particles) |
| dust in the air, moved by wind | [Ambient effects](#ambient-effects-directions-turbulence-and-live-changes) |
| rain and snow | [Rain and snow](3d-sky.md#rain-and-snow) |
| trails, ropes, laser beams | [Ribbons and lines](#ribbons-and-lines) |
| bullet holes, tyre marks | [Decals](#decals) |
| a name over a head, a sign | [Text in the world](#text-in-the-world-sdf) |

## Particles

Add a `d3::ParticleEmitter` and `d3::Transform` to an entity. Each emitter owns a
preallocated CPU pool; frame systems run before particles advance. Rate emission
and queued bursts share the hard `max_particles` cap. Excess emission is discarded.
The same seed and frame steps reproduce an emitter's simulation independently of
other emitters. This is a visual frame simulation, not a fixed-tick lockstep effect.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/particles.rs:particles}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:particles}}
```

</div>
</div>

Run the example with `cargo run --features 3d --example particles`.
A 2D game has its own emitter with the same settings, drawn with the sprites:
see [Particles](drawing.md#particles).
`d3::ParticleShape` supports point, sphere, cone (along local +Y), and box emission.
`ParticleCurve` and `ParticleGradient` use ordered keys at normalized ages 0–1,
linearly interpolate, and clamp at their endpoints. Most settings are fixed once the
emitter is made: replace the component to change them or reset its seed. The ones a
game's weather and time of day drive change on a live emitter (see
[Ambient effects](#ambient-effects-directions-turbulence-and-live-changes)).

Set `looping: false` and `duration` to stop continuous emission after that many
seconds. `burst` is an initial burst, which comes again only with
`burst_every`; set `rate: 0.0` for a pure
one-shot. Queue another burst at any time with
`ctx.world.get_mut::<d3::ParticleEmitter>(entity).unwrap().burst(20)`
(C++: `ctx.particle_burst(entity, 20)`).
For an effect that plays once and cleans up after itself, call `ctx.play_effect(&settings, at)`:
see [Effects that play once](drawing.md#effects-that-play-once).
Expired particles release pool slots without reallocating. Bursts and rate
particles spawn at the end of the current frame; existing particles advance first.

World-space particles keep their spawn transform. With `ponko::particles::ParticleSpace::Local`,
existing particles follow the entity, gravity uses its coordinates, and the largest
absolute scale component scales their square billboards. World-space speed uses
rotation without scale. Supply `texture: Some(texture)` for sprites; `sheet: (columns,
rows)` animates a row-major sprite sheet over each particle's lifetime. Without a
texture, particles are white quads tinted by their gradient;
`ctx.gfx.load_texture("shape:glow")` is a soft round dot, and there is
`shape:smoke`, `shape:flame`, `shape:spark`, `shape:star` and `shape:ring`.

Particles draw after opaque surfaces, depth tested without depth writes. The
particles of all alpha emitters are sorted far to near together, by their
distance along the camera's view, so two emitters' smoke mixes correctly
where it overlaps; an additive emitter is drawn whole at its centre's depth
among them (added light comes out the same in any order). They are drawn
among the see-through models in that order, so smoke behind a window is
tinted by the glass; each stretch of particles between two see-through
models costs one more draw, and models of one mesh on either side of a
stretch are drawn apart instead of in one instanced draw. Particles of one
image and blend that end up next to each other share an instanced draw, so
emitters that don't overlap still cost one draw each. These unlit billboards
pass through HDR post processing. Target cameras draw particles too, sorted
for themselves (see [Render targets](3d-shaders.md#render-targets)); a camera whose
`particles` is off draws none. `run_headless` skips the visual frame phase,
so emitters remain idle without GPU work.

### Sparks, debris and single particles

`with_stretch(seconds)` draws particles long along their way, by how far they get
in that time. `with_mesh` draws each as a model, lit and with a shadow: debris,
leaves, shells. Models are tinted by the emitter's colors, start turned any way,
and tumble with `with_spin`; stretched ones point their +Y along their way.
`with_speed_over_life` changes the speed over each particle's life, `with_colors`
gives each one of several colors, and `emitter.emit` adds one particle with its
own place, speed, size and color:

```rust
{{#include ../../examples/particles.rs:particle_kinds}}
```

All particles that show one model are drawn as one [instance
batch](3d-crowds.md#gpu-driven-instances), which is filled again each frame. Models with a
skeleton can't be particles.

### Soft particles

A billboard that cuts into a wall or the ground shows a straight, hard
edge there. `softness` (world units, default 0: off) fades each particle
out over that distance in front of whatever is behind it, so smoke, dust
and fog sit on the ground and lean on walls without one:

<div class="lang-pair">
<div>

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let smoke = ponko::d3::ParticleSettings::default()
    .with_rate(20.0)
    .with_softness(1.5);
ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::ParticleEmitter::new(smoke)));
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:soft_particles}}
```

</div>
</div>

From C, `softness` is a field of `PonkoParticleSettings3DEx`, given to
`ponko_ctx_set_particle_emitter3d_ex`; C++'s `particle_settings` has `softness`
and `ctx.set_particle_emitter3d` passes it on.

Soft particles read the scene's depth, so a frame with one draws its
see-through surfaces and particles in a pass of their own after the opaque
one (the same pass a material that reads `scene_color` gets), which costs a
copy of the frame. Target cameras draw them without softness.

### Ambient effects: directions, turbulence and live changes

> **Not in 0.2.0.** On `main`, for 0.3.0. With 0.2.0 from crates.io,
> [depend on `main`](getting-started.md#your-first-game) to use it now.

Dust, insects and snow start anywhere in a volume and drift, rather than
shooting off along +Y from a shape. Three settings make them:

- `direction` says which way particles start, whatever the shape:
  `ParticleDirection::Shape` (the default: each shape's own, as before),
  `Axis(v)` (every particle along `v`, say `Vec3::NEG_Y` for snow), `Random`
  (any way, every way equally likely) or `Outward` (away from the entity's
  origin through the spot the particle spawned at; a point or cone, which
  spawn at the origin, keep their own direction). Directions are in the
  entity's coordinates, like the shape.
- `turbulence` bends the paths: a smooth noise field, fixed in space, moves
  each particle sideways as it passes through, so particles that start
  together drift apart and none fly dead straight.
  `ParticleTurbulence::new(strength, frequency)` is the fastest the field
  moves a particle in units per second along each axis, and how finely it
  varies, in features per unit (1 changes over about a unit, 0.1 over about
  ten). `with_scroll(v)` drifts the pattern through space at `v` units per
  second, like wind carrying it. The emitter's seed picks the field, so equal
  seeds give equal particles. A strength of 0, the default, is off: no cost,
  and the particles move exactly as before. Where it is on it costs about 23
  ns a particle (a hundred thousand particles took 2.3 ms on one core of an
  Apple M4 Max, against 0.22 ms without).
- A live emitter keeps its settings but can change the ones weather drives:
  `set_rate`, `set_gravity`, `set_color_over_life` and `set_turbulence` on
  the `ParticleEmitter` component. The particles alive stay and the emission
  goes on from where it was: no burst when the rate rises, no gap when it
  falls, nothing reallocated. A negative or non-finite number counts as 0.

<div class="lang-pair">
<div>

```rust,no_run
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
use ponko::d3::{ParticleDirection, ParticleEmitter, ParticleSettings, ParticleShape, ParticleTurbulence};
use ponko::particles::ParticleGradient;
let dust = ParticleSettings::default()
    .with_rate(30.0)
    .with_shape(ParticleShape::Box { size: Vec3::new(16.0, 6.0, 16.0) })
    .with_direction(ParticleDirection::Random)
    .with_speed(0.05, 0.2)
    .with_lifetime(4.0, 8.0)
    .with_gravity(Vec3::ZERO)
    .with_turbulence(ParticleTurbulence::new(0.3, 0.4).with_scroll(Vec3::new(0.2, 0.0, 0.0)))
    .with_max_particles(400);
let motes = ctx
    .world
    .spawn((ponko::d3::Transform::at(Vec3::new(0.0, 2.0, 0.0)), ParticleEmitter::new(dust)));
// Later, as the weather changes: the particles stay, no burst, no gap.
if let Some(emitter) = ctx.world.get_mut::<ParticleEmitter>(motes) {
    emitter.set_rate(120.0);
    emitter.set_gravity(Vec3::new(0.0, -0.4, 0.0));
    emitter.set_color_over_life(ParticleGradient::new(vec![
        (0.0, Color::rgba(1.0, 1.0, 1.0, 0.0)),
        (0.2, Color::rgba(1.0, 1.0, 1.0, 0.6)),
        (1.0, Color::rgba(1.0, 1.0, 1.0, 0.0)),
    ]));
    emitter.set_turbulence(ParticleTurbulence::new(0.8, 0.4).with_scroll(Vec3::X)); // a gust
}
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ambient_particles}}
```

</div>
</div>

From C, `direction`, `direction_axis` and the `turbulence_*` fields are version 2
of `PonkoParticleSettings3DEx` (a version 1 program gets the shape's direction
and no turbulence), and `ponko_ctx_particle_set_rate`, `_set_gravity`,
`_set_color_keys` and `_set_turbulence` change a live emitter. C++'s
`particle_settings` has `direction`, `direction_along` and `turbulence`, and the
`ctx` has `particle_set_rate`, `particle_set_gravity`,
`particle_set_color_over_life` and `particle_set_turbulence`.

## Ribbons and lines

Two more components draw camera-facing strips in the same pass as particles,
with the same blending (alpha or additive) and textures:

- `d3::Trail` leaves a ribbon behind a moving entity: tracers, sword swings,
  streaks behind cars or projectiles. Give an entity a `d3::Transform` and a
  trail; the engine records where it went and draws the ribbon through those
  points, so the ribbon stays where the entity was.
- `d3::Line` draws a line through points: beams, cables, ropes, paths.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ribbons.rs:trail}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:trail}}
```

</div>
</div>

A trail's `lifetime` is how long each point lasts. `width` is a
`ParticleCurve` and `color` a `ParticleGradient`, both over the ribbon's age:
0 at the newest end (the entity), 1 at the oldest. `d3::Trail::new(lifetime,
width)` narrows from `width` to 0 and fades to transparent. A new point is
kept only after the entity moved `min_distance` meters, up to `max_points`
(the oldest go first), though the ribbon always reaches the entity. Set
`emitting` to false and the ribbon fades out; `clear()` forgets every point
(C++: `ctx.clear_trail3d(entity)`), which you want after a teleport so no
ribbon spans the jump. With a `texture`, u runs along the ribbon (a point's
age over `lifetime`) and v across. `point_count()` says how many points it
keeps (C++: `ctx.trail3d_point_count(entity)`).

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ribbons.rs:line}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:line}}
```

</div>
</div>

A line's `points` are in its entity's space, so the entity moves, turns and
scales it (`width` is multiplied by the largest scale component). Change the
points any time: the strip is rebuilt every frame. `texture_length` is the
meters of line per repeat of the `texture`; 0 stretches it once over the
whole line. In C++ call `ctx.set_line3d(entity, line)` again to change a
line.

Like particles, trails and lines are only for show: `run_headless` skips the
visual frame phase, so trails record nothing there.

## Decals

There are two kinds. **Mesh decals** are built once on the CPU and drawn as a
mesh; **projected decals** are boxes the GPU paints onto whatever is inside
them each frame. The next section helps choose.

### Mesh decals

`MeshData::decal(projector, lift)` cuts the part of a mesh inside a box out as
a mesh of its own, with an image projected straight onto it: bullet holes,
scorch marks, splats, signs and tyre marks. `projector` places the box in the
mesh's space; it maps the unit cube (-0.5 to 0.5 on each axis) onto the box,
so its scale is the decal's size and depth. The image is projected along the
box's -Z (looking from +Z) with its top along +Y, and only faces turned
toward +Z get it. Every corner is lifted `lift` meters along its normal so
the decal sits on the surface without flickering; a few millimeters is
typical. The result is empty when the box misses the mesh.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/ribbons.rs:decal}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:decal}}
```

</div>
</div>

Draw the decal with its own material (usually transparent or cut out) and the
same transform as the mesh it was cut from. To cut decals from a model, read
its triangles with `ctx.gfx.load_mesh_data(path)`, which loads a glTF file's mesh
(all its parts in one, placed as in the file) onto the CPU without making
anything on the GPU (`try_load_mesh_data` returns the error instead of
panicking). It loads the file on each call, so keep the result.
In C++ the projector is `std::array<float, 16>` (column after column).

### Projected decals

A `d3::Decal` is a box in the world whose image the renderer paints onto the
opaque surfaces inside it, every frame, with no mesh built. Footprints, blood,
tyre marks, bullet holes and dirt can number in the hundreds or thousands, and
they follow whatever is under them: a decal stays put while a model, a skinned
character or a door moves through its box, and a decal parented to a moving
model (see attachments) carries its mark along.

The entity's `d3::Transform` places the box (its scale multiplies `size`). As
with mesh decals the image is projected along the box's **-Z** (looking from
+Z), its top along +Y. In the example the box's +Z is turned to point up, so
the image lands on the ground below.

<div class="lang-pair">
<div>

```rust,no_run
# use ponko::prelude::*;
# fn tyre_marks(ctx: &mut Ctx) {
// One texture array holds every decal image and normal map. Make it with
// ponko::terrain::TextureKind::Data: decals decode the color layers from sRGB themselves.
let images = ctx.gfx.load_texture_array(&["tyre.png", "tyre_n.png"], ponko::terrain::TextureKind::Data);
ctx.gfx.set_decal_textures(Some(images));

let mark = ponko::d3::Decal {
    size: vec3(1.5, 3.0, 0.5), // width, length, depth
    image: 0,
    normal_image: 1,
    roughness: 0.9,
    max_distance: 40.0,
    ..Default::default()
};
// Looking down: the box's +Z turned to point up.
let down = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
ctx.world.spawn((ponko::d3::Transform::at(vec3(4.0, 0.1, 2.0)).rotated(down), mark));
// A character that no decal lands on:
ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::ReceivesDecals::NONE));
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:projected_decals}}
```

</div>
</div>

What a `d3::Decal` sets:

- **`image`, `normal_image`, `uv_min`, `uv_max`**: the layer of the decal
  texture array with the color image and the one with a tangent-space normal
  map (`d3::Decal::NO_IMAGE` for none; a decal without an image is a flat
  `color` rectangle), and the part of the layer to use, so a layer can be an
  atlas. Leave a few pixels of padding between atlas entries: mipmaps blend them.
- **`color`, `opacity`**: a tint on the image, and how much of it shows.
- **`roughness`, `metallic`**: the surface's values under the decal;
  negative leaves them. Wet blood is smooth, dust rough, dirt on metal not metallic.
- **`angle_fade_start`, `angle_fade_end`**: the decal fades out on surfaces
  turned away from its projection, so it doesn't stretch over a wall it
  grazes. Fully visible up to about 57°, gone at about 83° by default.
- **`depth_fade`**: how much of the box's depth the decal fades over at each
  end, so it doesn't end in a hard slice where the ground rises or falls.
- **`max_distance`**: past it the decal isn't drawn (it fades over the last
  quarter): the cheapest way to keep a level full of marks light.
- **`order`**: decals with a higher order draw over lower ones.
- **`layers`** and **`ReceivesDecals`**: a decal shows on a model when its
  `layers` and the model's `ReceivesDecals` share a bit (16 layers).
  Models without the component take every decal; `ReceivesDecals::NONE` opts
  a character or a first-person weapon out.

Projected decals are blended into the surface before lighting. They are lit
like the surface they land on, so they darken in shadow, take the sun, point
lights and reflections, and a normal map or lowered roughness catches the
light. Transparent materials, particles and the sky don't get decals.

**How it works and what it costs.** The renderer already sorts point and spot
lights into a grid of 16 x 9 screen cells with 24 slices of depth. Decals
share that grid: each frame the decals the camera sees (at most
`d3::Decal::MAX`, 4096; beyond that the nearest are kept) are listed per cell, and
a pixel blends the decals in its cell. A cell holds at most
`d3::Decal::MAX_PER_CLUSTER` (64), keeping the highest `order`s. Pixels outside
every decal pay one cell lookup. Collecting 4096 decals took 0.33 ms of CPU in
a release build, and an offscreen 1280 x 720 frame with 1000 to 4000 mostly
separate decals added roughly 1 to 3 ms (readback included) on a Metal GPU, so cost grows with
how many decals overlap each pixel, not with the geometry under them. Each
decal uses 128 bytes of GPU memory; the images are the texture array you set.

**WebGL2.** The mesh shader needs one more sampled texture for the decal images
than WebGL2 (and GPUs left at the default limit) allow. Native builds ask the
adapter for more; where that fails, `ctx.gfx.supports_decals()` is false and decals
are skipped cleanly: nothing else changes and no shader errors.

**Mesh decals or projected decals?** Use a projected decal for the many
small marks that appear and disappear while the game runs (footprints, blood,
bullet holes), for anything on moving or skinned models, on terrain, or on
geometry you can't cut (any model in the scene): nothing is built, so
spawning one is just spawning an entity. Use a mesh decal when the mark is
permanent and the GPU has no room for projected ones (WebGL2), when the decal
needs a material of its own (a glowing sign, an animated shader, glass), when
it must be transparent or sorted like a transparent surface, or when it
should follow one mesh exactly (a sign painted on a wall) and cost nothing
per pixel.

## Text in the world (SDF)

`d3::Text` draws signs, labels and name tags on an entity's `d3::Transform`.
Its glyph atlas uses signed distance fields (SDF), so one set of glyphs
serves different sizes and distances, with outlines and soft edges.
Screen-space text stays bitmap for pixel-exact drawing; SDF is for text
in the world. The atlas starts at 1024 x 1024 and doubles when the letters on
screen need it, up to 4096 x 4096 or the GPU's largest texture (about 2,600
different Chinese characters).

<div class="lang-pair">
<div>

```rust
use ponko::prelude::*;
Game::new("World text", 1, 1)
    .setup(|ctx| {
        let label = ponko::d3::Text {
            size: 0.3,
            outline: Color::BLACK,
            outline_width: 0.06,
            billboard: true,
            ..ponko::d3::Text::new("OPEN")
        };
        ctx.world.spawn((ponko::d3::Transform::at(vec3(0.0, 2.5, 0.0)), label));
    })
    .run_headless(0);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:text3d}}
```

</div>
</div>

Levels and prefabs save it as `Text3D`. If `text` is a key of the
[string tables](localization.md), the text of the current language is shown.

Line height (`size`) is in meters, multiplied by the transform's scale.
The block is centered on the entity in its XY plane, read from +Z;
`billboard` turns it toward the camera. Newlines start lines, which `align`
(a `text::TextAlign`, the same enum UI labels take) puts at the start of
the block, its center (default) or its end. Start and end follow each
line's writing direction: a line in Arabic or Hebrew set to `Start` lines
up along the right edge. In C these are `PONKO_TEXT_ALIGN3D_START`,
`_CENTER` and `_END`. `font` uses any loaded
font, with the built-in font as default. `outline_width` and `softness`
are fractions of a line, clamped to about 0.12. World text is transparent,
depth-tested against solid models, and casts no shadows. Every 3D camera
draws it, laid out for that camera (a billboard faces each one): the main
camera, each split-screen view, and each target camera that draws
particles.

In C++, read an optional owned copy with `ctx.text3d(e)`, replace it with
`ctx.set_text3d(e, label)`, or remove it with `ctx.remove_text3d(e)`.
The C equivalents use `PonkoText3D` settings initialized by
`ponko_text3d_default()`, a copied UTF-8 C string, and
`ponko_ctx_text3d_text` for a caller-owned output buffer. Query its byte
length with capacity zero, then allocate length plus one for the NUL.
Unknown fonts and alignment values are rejected before changing text.
