# Sprite sheets, animation and tilemaps

> **Maturity: [tested](maturity.md).** Game: Ember Hop's Tiled levels,
> autotiled ground and tile colliders, packaged and played by the list of checks (recorded
> on macOS). Tests: `tests/tilemaps.rs`, `tests/tiles.rs`,
> `tests/tilemap_physics.rs`. Platforms: Linux, macOS and Windows, headless
> (the workspace tests in the list of checks). Graphics: the packaged games
> run in a window on Linux (software Vulkan under Xvfb), macOS and Windows
> (DirectX 12, WARP when there is no GPU); Coin Dash also runs in headless
> Chromium and WebKit on WebGL2.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release (#500, #528); the level is tested until it lands (#474).

## Sprite sheets

A sprite sheet is one texture holding many frames of the same size: an
animation strip, a tileset, a set of icons. Frames are numbered left to
right, top to bottom.

<div class="lang-pair">
<div>

```rust
# let pos = vec2(100.0, 100.0);
let tex = ctx.gfx.load_texture("units.png");
let sheet = SpriteSheet::new(tex, 32, 32);   // 32 × 32 frames
ctx.world.spawn((ponko::d2::Transform::at(pos), sheet.sprite(5))); // frame 5
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sheet}}
```

</div>
</div>

Under the hood a sprite has a `region`, the part of its texture to show in
texture pixels. `sheet.sprite(i)` is `Sprite::new(tex).with_region(sheet.frame(i))`,
and `ctx.gfx.draw_ex` takes the same `region` in `DrawParams`.
A sprite never takes color from the frames around its own, at any zoom, so
a sheet needs no border between frames.

For pixel art, turn smoothing off for the whole game with
[`Game::pixel_art`](camera-ui.md#pixel-art), for some images in [a file beside
them](import.md#images), or for one texture:

<div class="lang-pair">
<div>

```rust
# let tex = ctx.gfx.load_texture("units.png");
ctx.gfx.set_texture_filter(tex, TextureFilter::Nearest);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nearest}}
```

</div>
</div>

## Animation

Add an `Animation` next to the `Sprite`; the built-in `animate_sprites`
system (on by default, all cores) advances it every frame:

<div class="lang-pair">
<div>

```rust
# use ponko::sheet::Animation;
# let pos = vec2(100.0, 100.0);
# let sheet = SpriteSheet::new(ctx.gfx.load_texture("units.png"), 32, 32);
ctx.world.spawn((
    ponko::d2::Transform::at(pos),
    sheet.sprite(0),
    Animation::new(sheet, 0..8, 12.0), // frames 0-7 at 12 fps, looping
));
let boom = Animation::new(sheet, 8..16, 24.0).once(); // stops on the last frame
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:animation}}
```

</div>
</div>

`animation.finished()` tells you when a `once()` animation is done, so you
can despawn the explosion. In C++, `ponko::animation` is a plain struct, so
an `each` can take `ponko::animation&` like `ponko::transform2d&`.

Animations are [reflected](reflection.md) as `"Animation"`, so prefabs and
scenes can give a sprite one, and world saves keep how far each one got
(its frame). In a file it names the sheet's image and frame size like a
sprite names its image; the rest has defaults (the frames from `first` to
the end of the sheet, looping, from the start):

```json
"Sprite": { "texture": "units.png", "region": { "min": [0, 0], "max": [32, 32] } },
"Animation": { "texture": "units.png", "frame_size": [32, 32], "first": 0, "frames": 8, "fps": 12 }
```

A prefab with both spawns animating. Saves also write the sheet's grid
(`columns`, `len`), `looping` and `time`; an animation whose image was
made in code has no file to name and isn't saved, like its sprite.

## Characters: named clips

What stands, runs and jumps has a `SpriteAnimator`. Say in every tick what it
does; the animation changes only when that does:

<div class="lang-pair">
<div>

```rust
# fn spawn(ctx: &mut Ctx) {
let sheet = SpriteSheet::new(ctx.gfx.load_texture("hero.png"), 16, 16);
let hero = SpriteClips::new(sheet)
    .clip("idle", 0..2, 3.0)
    .clip("run", 2..6, 10.0)
    .once("jump", 6..8, 8.0)
    .event("run", 3, "step"); // when its fourth frame shows
ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), SpriteAnimator::new(hero, "idle")));
# }
# fn pose(animator: &mut SpriteAnimator, grounded: bool, moving: bool) {

animator.play(if !grounded { "jump" } else if moving { "run" } else { "idle" });
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprite_clips}}
```

</div>
</div>

`restart("jump")` begins a clip again, and `play_then("attack", "idle")` plays
one to its end and goes on with the other. A name that isn't there is said
once in the log, with the one you may have meant, and what plays goes on.

An event reaches your systems like any other, once each time its frame is
passed:

```rust
# fn footsteps(ctx: &mut Ctx, step: Sound) {
for event in ctx.events.read::<SpriteEvent>() {
    if event.is("step") {
        ctx.audio.play(step);
    }
}
# }
```

Sprites are played by the frames that are drawn, on every machine at its own
times, and not at all by a server without a window. What all players of a
[lockstep game](determinism.md) must agree on is better counted in ticks.

### Clips in a file

With the clips in a file beside the image they can be tuned while the game
runs, levels and saves can name them, and the code is one line:
`SpriteAnimator::new(ctx.gfx.load_sprite_clips("hero.png"), "idle")`. The file
is called `import.json` and speaks for every image of its folder:

```json
{
  "format": "ponko-import",
  "version": 1,
  "files": {
    "hero.png": {
      "sheet": {
        "frame": [16, 16],
        "clips": {
          "idle": { "frames": [0, 1], "fps": 3 },
          "run": { "frames": [2, 3, 4, 5], "fps": 10, "events": { "3": "step" } },
          "jump": { "frames": [6, 7], "fps": 8, "once": true }
        }
      }
    }
  }
}
```

`load_sprite_clips("hero.aseprite")` does the same with the tags of an
[Aseprite file](drawing.md#sprites-and-animations-from-aseprite); `events` can
be added to them in the same place. In a level or a prefab:

```json
"SpriteAnimator": { "file": "hero.png", "clip": "idle" }
```

Clips made in code have no file to name, so a save leaves their animator out.

## Tilemaps

A `TileMap` is a grid of sheet frames on an entity with a `d2::Transform`
(its position is the map's top-left corner). The built-in `draw_tilemaps`
system draws only the tiles the camera can see, so a map can be huge: the
tiles example has a million tiles, and zoomed out to 380 000 visible tiles it
still runs at over 500 FPS.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/tiles.rs:setup}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:tilemap}}
```

</div>
</div>

Changing tiles is writing into the map. In C++, `world.tilemap(e)` gives the
engine's tiles directly (`set`, `get`, `tiles()` for bulk writes), with no copy:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/tiles.rs:paint}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:paint}}
```

</div>
</div>

- `TileMap::EMPTY` (or `set(x, y, None)`) leaves a hole.
- `tile_size` defaults to the sheet's frame size; set it to scale tiles.
- `image_rect` draws tiles larger than their cell: a 16 × 32 tree on a
  16 × 16 grid, standing on its cell.
- Maps are drawn before sprites, so sprites with the same `z` are on top,
  unless that `z` is [sorted by y](drawing.md#what-covers-what).

`cargo run --release --example tiles`, or `MAP=4000` for 16 million tiles.

### Isometric maps and hexagons

`with_shape` gives the cells of a map another shape: diamonds
(`TileShape::Isometric`, or `TileShape::staggered()` for rows that are moved by
half a cell), or hexagons (`TileShape::hexagon(true)` stand on a corner,
`TileShape::hexagon(false)` lie on a side). `tile_size` is the box around one
cell, and `image_rect` is for pictures higher than that:

```rust
{{#include ../../examples/tactics.rs:island}}
```

Mountains, trees and units cover each other by where they stand, as their `z`
is [sorted by y](drawing.md#what-covers-what). The map does the maths of the
cells, the same for squares and every other shape:

- `map.tile_at(origin, mouse)` is the cell under a point, and
  `map.tile_center(origin, cell)` the middle of a cell. `origin` is the
  position of the map's `d2::Transform`.
- `map.neighbours(cell)` are the cells around: 8 on squares, 6 on hexagons.
- `map.cells_within(cell, 3)` are those up to three steps away, for a range.
- `TileShape` has the same for cells without a map, with `distance` and
  `outline`.
- In a spawned level, `ctx.level_shape(root)` is that shape, and
  `ctx.level_cell_center(root, layer, cell)` the middle of a cell.

For ways there is [`NavGrid::of_map`](pathfinding.md#the-map), which walks from
cell to cell of the map's shape:

```rust
{{#include ../../examples/tactics.rs:ways}}
```

`cargo run --release --example tactics` is a small game with this: it shows
where a unit can go, the way there, and whom it can hit. Shapes are Rust only
so far; in C and C++ a level from Tiled has them.

### Animated, flipped and parallax tiles

A map can animate a tile: every cell showing it cycles through frames, each
for its own time, with no system of your own. Cells can be mirrored, and a
map can scroll slower than the world, for far-away layers:

<div class="lang-pair">
<div>

```rust
# use ponko::tilemap::TileMap;
# let mut map = TileMap::new(SpriteSheet::new(ctx.gfx.load_texture("levels/meadow.png"), 16, 16), 40, 15);
map.parallax = vec2(0.3, 0.3);                      // far away: scrolls slowly
map.repeat_x = true;                                // goes on to the left and right
map.animate(4, &[(4, 0.4), (5, 0.4)]);             // tile 4 shows 4, 5, 4, 5, ...
map.set_flipped(3, 2, Some(7), TileMap::FLIP_X);   // a mirrored tile
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:tile_extras}}
```

</div>
</div>

- `parallax` is how much of the camera's movement the map follows: `(1, 1)`
  moves with the world (the default), `(0, 0)` stays on the screen.
  `parallax_origin` is the camera center at which the map sits at its own
  position.
- `repeat_x` and `repeat_y` draw the map again and again as far as the camera
  sees, with its parallax: one picture of hills for a level of any length.
  Only the drawing repeats, not the tiles you read or their colliders.
- Flips are `FLIP_X`, `FLIP_Y` and `FLIP_DIAGONAL` (swap the axes first, as
  Tiled does); combined, they give every rotation by 90°. `set` places a tile
  that isn't flipped, whatever was in the cell before.
- Maps without animations or flips draw exactly as before; the others cost a
  little more per visible tile.

A single sprite can do both too, with a component each. Levels put them on
their objects; from code:

<div class="lang-pair">
<div>

```rust
# use ponko::tilemap::{AnimatedTile, Parallax, TileAnimation};
# let cloud = ctx.gfx.load_texture("cloud.png");
# let tiles = SpriteSheet::new(ctx.gfx.load_texture("levels/meadow.png"), 16, 16);
// Follows a third of the camera's movement: far away.
let far = Parallax { factor: vec2(0.3, 1.0), origin: Vec2::ZERO };
ctx.world.spawn((ponko::d2::Transform::at(vec2(80.0, 40.0)), Sprite::new(cloud), far));
// Three frames of a tileset, in step with every other torch.
let torch = TileAnimation { tile: 8, frames: vec![(8, 0.1), (9, 0.1), (10, 0.2)] };
ctx.world.spawn((
    ponko::d2::Transform::at(vec2(40.0, 40.0)),
    tiles.sprite(8),
    AnimatedTile::new(tiles, torch),
));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sprite_layers}}
```

</div>
</div>

## Levels from Tiled and LDtk

Levels made in [Tiled](https://www.mapeditor.org/) (`.tmx`, `.tmj`, with
embedded or external `.tsx` / `.tsj` tilesets and `.tx` templates) and
[LDtk](https://ldtk.io/) (`.ldtk`, with separate level files too) spawn with
one call:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/level.rs:spawn}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:level_spawn}}
```

</div>
</div>

`spawn_level` returns a root entity (with a `LevelRoot`) and spawns:

- every tile layer as `TileMap`s, one per tileset, with the tileset's
  texture, animated and flipped tiles, the layer's offset, parallax,
  opacity and tint, and a `LevelLayer` with its name and properties. Tiles
  that are bigger or smaller than the map's grid are drawn as in the editor:
  at their own size, standing on the bottom edge of their cell in Tiled (its
  tileset settings for drawing offset, render size and fill mode count), at
  the layer's tile pivot in LDtk. Layers
  are stacked by `z`, bottom to top; LDtk's auto-layers and IntGrid tiles
  too. Image layers become one-tile maps, and repeat if "Repeat X" or
  "Repeat Y" is ticked in Tiled.
  A tileset can show [another picture](looks.md#days-and-seasons-in-2d) while
  the game runs: the ground of another season.
  Tiled's isometric, staggered and hexagonal maps come as they are there,
  [in their shape](#isometric-maps-and-hexagons), with their objects.
- every object (Tiled) or entity (LDtk) as an entity with a `d2::Transform` at
  its center and a `LevelObject`: its name, class, layer, size, rotation,
  shape (rectangle, ellipse, point, polygon, polyline), tile and custom
  properties. Objects that show a tile get a `Sprite`, placed by the object
  alignment of the tileset; if the tile is animated, an `AnimatedTile` plays
  it in step with the painted ones. LDtk entities show their whole picture,
  also one of several tiles, as their tile render mode says; "Repeat" and
  "Nine-slice" pictures get a [`SpriteSlice`](drawing.md#sprites-of-any-size).
- with the `physics` feature, fixed colliders for the
  [solid tiles and ledges](#solid-tiles-and-ledges), merged into few
  rectangles, and for the collision shapes drawn on tiles.

### What a class becomes

Objects are plain data until you say, once per class, what they become:

<div class="lang-pair">
<div>

```rust
#[derive(Component)]
struct Coin;
#[derive(Component)]
struct Door {
    to: String,
}

# let game =
Game::new("Crab Quest", 1280, 720)
    .level_class("Coin", |e, _| {
        e.insert((Coin, ponko::d2::Collider::circle(6.0).sensor()));
    })
    .level_class("Door", |e, object| {
        e.insert(Door { to: object.text("to") });
    });
# let _ = game;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:level_classes}}
```

</div>
</div>

From there on it is `query::<(Entity, &Coin)>()`, not a string. The class is
the one in Tiled, or the entity's identifier in LDtk. A tile placed as an
object in Tiled has the class of its tile if it has none itself, and the
tile's properties where it doesn't set its own: give the coin tile its class
and value once in the tileset.

- It holds for every level, and runs again when the level spawns again or its
  file is saved while the game runs.
- `object` is the `LevelObject`. Its `text`, `f32`, `i64`, `bool` and `color`
  (C++: `text`, `number`, `integer`, `boolean` and `color`) read a property the class needs: one that is missing or has another type is
  an error that names the level, the object's id and the property. For one that
  may be missing, use `object.properties.i64("value").unwrap_or(1)`.
- An object that is a prefab gets the prefab first, then the function.
- `e.ctx()` is everything else, to load a texture or read a resource.
- In debug builds, a class that no function, prefab or `reflect_entity` covers
  is printed once: "3 objects of class `Coim` have no meaning; did you mean
  `Coin`?"

In C it is `ponko_game_level_class`. The objects can also be read as they are:

<div class="lang-pair">
<div>

```rust
# use ponko::tilemap::LevelObject;
let mut coins = 0;
for (t, o) in ctx.world.query::<(&ponko::d2::Transform, &LevelObject)>().iter() {
    if o.class == "Coin" {
        coins += o.properties.i64("value").unwrap_or(1);
        let _at = t.position;
    }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:level_objects}}
```

</div>
</div>

### Choosing what is spawned

`LevelOptions` changes what is spawned (`spawn_level_with`):

```rust
# use ponko::tilemap::LevelOptions;
let options = LevelOptions::default()
    .prefab("Chest", "prefabs/chest.json") // objects of class Chest are this prefab
    .solid("Walls")                         // a layer, IntGrid value, tile class or tag that collides
    .one_way("Ledges")                      // the same, to jump up through and stand on
    .level("Level_1")                       // LDtk: which level of the project
    .at_z(2.0);                             // the objects' layer is at z 2
# let _ = options;
```

- Prefab objects are spawned with `spawn_prefab` at the object's place, with
  their `LevelObject` added; an object's `prefab` property names one too.
- `solid` and `one_way` name what collides, for levels that don't say it
  themselves: [Solid tiles and ledges](#solid-tiles-and-ledges).
  `without_colliders()` spawns no colliders.
- `ctx.despawn_level(root)` removes everything a level spawned.
- `without_saved_objects()` spawns none of the prefab objects, for
  [loading a save](#saves-of-a-level-that-doesnt-remember).
- `ctx.assets.load_level(path, &options)` reads a level without spawning it,
  for tools or your own spawning: its tilesets, layers, objects and
  properties as plain data (`Level`).

### Walls that block light

In a level with [2D lights](drawing.md#2d-lights-and-shadows), say once what
throws shadows, with the names `solid` takes: a layer, an LDtk IntGrid value,
the class or tag of a tile.

```rust
# fn f(ctx: &mut Ctx) -> Result<(), Error> {
use ponko::tilemap::LevelOptions;
let options = LevelOptions::default().solid("wall").shadows("wall");
ctx.spawn_level_with("maps/cellar.ldtk", Vec2::ZERO, options)?;
# Ok(()) }
```

In Tiled the boolean property `shadows` on a layer, a group, a tile or an object
does the same in the map itself. The level's tile maps get a `d2::TileShadows`,
which follows them: take a tile of the wall away and the light comes through.
Tiles block it as whole cells, objects with their shape. IntGrid values without a
tile of their own layer on them, and hidden layers, block it for good.

### Walking behind tall tiles

Trees, houses and walls in a level seen from above cover who walks behind them
if their layer has the boolean property `y_sort`, and so has the object layer
next to it (or a Tiled group around both). Neighbouring layers with the property
are drawn as one: each tile and object by where it stands, the lower one in
front. Give your own sprites the `z` of the object layer, which is
`LevelOptions::z` (0 by default), and they take part.

A tree of several tiles is cut at its rows: the trunk stands where it is, its top
one row further up. Use tiles taller than the grid for tall things (a tileset of
its own with larger tiles, or a [collection of images](#collections-of-images)), or put the tops on a layer above everything.

### Collections of images

A Tiled tileset can also be a "Collection of Images": each tile is a picture of
its own, of any size, which suits trees, houses and props. In the engine every
picture is a tileset of its own with one tile, 0, called after both:
`props/oak` for `oak.png` in the tileset `props`. `spawn_level` loads only the pictures
that the level shows. Class, properties and collision shapes of its
tiles work as for other tiles; animations and terrains across the pictures
don't.

A tile layer becomes one map for each picture on it, the tallest drawn last.
Where pictures of different heights overlap, give the layer [`y_sort`](#walking-behind-tall-tiles).

### Solid tiles and ledges

With the `physics` feature, a level spawns fixed colliders for:

- **solid tiles**: every tile of a layer named `collision` or `collisions`, of
  a layer with the boolean property `solid` or `collides`, and every tile with
  that property in its tileset.
- **ledges**: the same with the boolean property `one_way`, on a layer or a
  tile. They are [one-way platforms](physics.md#one-way-platforms): things jump
  up through them and stand on them. `one_way` wins where both are set.
- **collision shapes** drawn on a tile in Tiled's collision editor, flipped,
  turned and sized like the tile's picture. A plank that is thinner than its
  tile is a tile with a flat shape at its top and `one_way` set.
- **solid object layers**: rectangles, ellipses, polygons and lines drawn on an
  object layer that is named `collision` or has the property `solid` (or
  `one_way`), rotated ones too. A tile placed on such a layer collides with the
  shapes drawn on it, or with its whole rectangle if it has none. Points
  don't collide, and neither do objects that become a prefab: it has its own
  collider.

Any polygon will do, also one with many corners or a dent, as long as its
edges don't cross. A line is a wall one pixel thin: for ground, draw a polygon,
or give what falls fast [`ccd`](physics.md). A shape that can't collide is
printed once with its tile or object and the reason.

The text property `collision_layer`, on a layer or a tile, names the
[collision layer](physics.md#collision-layers) of these colliders:
`collision_layer = wall`. A tile's own wins over its layer's.

LDtk has no layer properties: name its layers, IntGrid values or tags with
`LevelOptions::solid`, `LevelOptions::one_way` and
`LevelOptions::collision_layer`. A name that the level doesn't have is printed
once. Tiles side by side on one collision layer
become one collider, so nothing catches on the edges between them.
On isometric maps, staggered ones and hexagons a solid tile is as large as its
cell, whatever its picture shows.

### LDtk worlds and reflected entity fields

Use a level's identifier or iid with `LevelOptions::level`. Use
`ctx.assets.load_ldtk_worlds("world.ldtk")` to list worlds and their
levels by iid. The descriptors include pixel positions and sizes and the
LDtk depth. Free and GridVania layouts use the editor's pixel offsets.
Linear layouts place levels in editor order, using their widths or heights
along the layout axis. Each world has its own coordinate origin. This
enumeration is available in Rust.

Pass `at_ldtk_position()` to add the selected level's offset when spawning
it. To spawn more than one level in the same world, give them the same world
origin and select each by iid. External `.ldtkl` files load on demand.
Derive serde's traits for your component and match LDtk field identifiers to
its JSON keys. A mapping applies the fields to both prefab and plain
entities of that class. The synthetic `iid` and `tags` entries stay on
`LevelObject` along with the original data.

<div class="lang-pair">
<div>

```rust
# use ponko::tilemap::LevelOptions;
#[derive(Component, serde::Serialize, serde::Deserialize)]
struct PickupStats {
    value: u32,
}
# fn places(ctx: &mut Ctx) -> Result<(), Error> {
let options = LevelOptions::default()
    .level("Cavern")
    .at_ldtk_position()
    .solid("Wall")
    .reflect_entity("Pickup", "PickupStats");
ctx.spawn_level_with("levels/world.ldtk", Vec2::ZERO, options)?;
# Ok(())
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:ldtk_world_import}}
```

</div>
</div>

In C, `ponko_ctx_spawn_ldtk_level` takes the same placement and reflection
options in `PonkoLdtkOptions`. C and C++ register field-described
components as in [C and C++](c-cpp.md). Hot reload applies changes to
the level's placement and mapped fields. A failed parse or component
conversion leaves the previous level running.

### Levels that remember

`enter_level` spawns a level like `spawn_level_with`, and `leave_level` takes
it away and remembers how it was: entered again, the taken coin is gone, the
chest is open and the crate stands where it was pushed. World saves hold what
every level remembers and which ones are open, and `load_world` opens those
again. The [cookbook](cookbook/world.md#two-rooms-and-a-door) has two rooms
with a door between them.

```rust
# use ponko::prelude::*;
# use ponko::tilemap::LevelOptions;
# fn f(ctx: &mut Ctx, hero_at: Vec2) -> Result<(), Error> {
let options = LevelOptions::default()
    .prefab("Chest", "prefabs/chest.json")
    .forgets("Bat") // there again each time
    .remembers_only_gone("Coin"); // taken or not, nothing else: a smaller save
let room = ctx.enter_level("rooms/crypt.tmx", Vec2::ZERO, options)?;
ctx.world.spawn((d2::Transform::at(hero_at), BelongsToLevel(room))); // dropped loot stays in the room

ctx.leave_level(room);
ctx.level_memory().forget("rooms/crypt.tmx"); // it starts over; forget_all() for a new game
# Ok(()) }
```

| Remembered | Not remembered |
|---|---|
| objects that are gone, by the id the file gives them | what the file has and nobody changed: change the level in its editor and players see it |
| reflected components that aren't as the file made them | components without `Serialize` and `Deserialize` |
| tiles changed with `set_level_tile` or `paint_level_terrain`, also of a [map in a level file](#a-map-in-a-level-file) | tiles written into the `TileMap` directly |
| what has `BelongsToLevel(room)`, also in an LDtk or glTF level | what else the game spawned: it stays in the world when the room goes |

Take `BelongsToLevel` off an object to carry it out: it is gone in its room
and lives on. In Tiled an object is known by its id, in LDtk by its `iid`, in
a [glTF file](blender.md) by its node's path, in a level file of the editor
(`levels/cave.json`) by its id. A level's name is its path,
with `#` and the level for an LDtk project. To have one file as several
places, name each with `enter_level_as`. `despawn_level` on an entered level
forgets what happened since it was entered.

A game that shows one level file at a time goes from one to the other with
`ctx.go_to_level("levels/crypt.json", LevelOptions::default())`: the world
becomes that level, with its look and its camera, as `load_scene` makes it,
and each level is as it was when the player left it. For a new game,
`ctx.forget_levels()` comes first. (Both are Rust only so far.)

C++: `ponko::enter_level`, `leave_level`, `entered_level`, `forget_level` and
`world.set_level(e, room)`, with `forgets` and `remembers_only_gone` in
`level_options`. C: `ponko_ctx_enter_level` (and `ponko_ctx_enter_level3d` for
a glTF file) with `PonkoLevelOptionsEx`, `ponko_ctx_leave_level`,
`ponko_ctx_entered_level`, `ponko_ctx_forget_level` and
`ponko_world_set_level`.

### Saves of a level that doesn't remember

A level spawned with `spawn_level` is left out of world saves, as its file can
rebuild its tiles, colliders and plain objects (they have `NotSaved`,
`ponko::reflect::NotSaved`; give it to your own entities too). The objects it
spawns as prefabs are saved. After a load, spawn the level around them without
those objects:

<div class="lang-pair">
<div>

```rust
# use ponko::tilemap::LevelOptions;
let options = LevelOptions::default().prefab("Chest", "prefabs/chest.json");
ctx.spawn_level_with("levels/meadow.tmx", Vec2::ZERO, options.clone()).expect("level");
// ... play ...
ctx.save_world("meadow").expect("saved"); // the chests and the player

// Later, or in the next run:
ctx.load_world("meadow").expect("loaded"); // the saved chests and player, as they were...
let options = options.without_saved_objects(); // ...and the level around them
ctx.spawn_level_with("levels/meadow.tmx", Vec2::ZERO, options).expect("level");
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:level_saves}}
```

</div>
</div>

The save doesn't repeat what the level file says about an object. It holds which
object each prefab is, and the level spawned around the loaded world gives each
one that is still there its `LevelObject` again: its name, class and properties,
as they are in the file now. Until then it has none.

In C, `ponko_ctx_spawn_level_without_saved_objects` spawns a level that way,
and `ponko_world_set_saved` / `ponko_world_is_saved` (C++ `world.set_saved`,
`world.saved`) mark any entity. The platformer [Ember Hop](ember-hop.md)
saves its runs like this.

With [hot reload](drawing.md#hot-reload) on, saving the level in the editor (or a
tileset or template it uses) spawns it again in place; a file that doesn't
load keeps the old level and prints why. Things your game spawned on top
(the player) stay.

Not supported yet: Tiled's zstd compression, and text objects, which are left
out; LDtk's background images of levels. The editors' own painting rules (Tiled's Wang sets,
LDtk's auto-layer rules) don't run in the engine: the tiles they painted,
which the editors save, are spawned.

The tiles placed on an object layer are drawn like the layer: with its
opacity, tint and parallax, and not at all if it is hidden. Their entities are
there either way. Prefab objects are added to the layer's `z`, so what they
draw is above the layers below, and their sprites and tiles follow the layer's
parallax (particles and skeletons stay in the world, which is printed once).
They are drawn on hidden layers too.

A Tiled group passes `solid`, `one_way`, `collision_layer` and `y_sort` on to
the layers in it that don't say so themselves.

### Tiles that change while the game runs

The level `spawn_level` returned can be dug into and built on. Cells are
counted as in Tiled, from the map's corner, and the colliders follow by
themselves before the next frame; what stands on a part that didn't change
stays on it.

```rust
# use ponko::prelude::*;
use ponko::tilemap::LevelTile;

# fn dig(ctx: &mut Ctx, level: Entity) {
let ground = ctx.level_layer(level, "Ground").expect("a layer called Ground");
let at = ctx.mouse_world();
if let Some(cell) = ctx.level_cell_at(level, ground, at) {
    if ctx.level_tile(level, ground, cell).is_some() {
        ctx.set_level_tile(level, ground, cell, None); // dug out
    } else {
        ctx.set_level_tile(level, ground, cell, Some(LevelTile::new(0, 12))); // tile 12 of the first tileset
    }
}
# }
```

`set_level_tiles` changes many cells at once. `level_tile_info` gives the
class and properties of a tile, for how hard it is to dig, say. The file
stays as it is; a level that was [entered](#levels-that-remember) remembers
the changes, also in saves.

### Terrains

A terrain is ground whose borders are chosen by themselves. Make them in
[the editor](new-editor.md#ground-whose-borders-come-by-themselves), or in
Tiled as a terrain set. A game can paint with them too: the cells get the
terrain, and those around them the borders and corners that belong there.
`None` takes away what is there, as when a wall is dug through.

```rust
# use ponko::prelude::*;
# fn dig(ctx: &mut Ctx, level: Entity) {
let ground = ctx.level_layer(level, "Ground").expect("a layer called Ground");
ctx.paint_level_terrain(level, ground, &[ivec2(4, 7), ivec2(5, 7)], Some("grass"));
ctx.paint_level_terrain(level, ground, &[ivec2(9, 7)], None);
if ctx.level_terrain(level, ground, ivec2(4, 7)).as_deref() == Some("grass") {
    // soft steps
}
# }
```

Which tile a cell gets depends only on what is around it, never on the order
things were painted in. Where several tiles fit, the place of the cell and
their weights decide. Decorations of the editor, flowers on grass, follow the
change. `Tileset::terrains` has the sets, and `TerrainSet::paint` works on any
grid of your own. Terrains aren't in the C API yet.

### A map in a level file

A level made in the editor holds a map as a component, `TileMapFile`. The
engine spawns what is in the file when the entity comes and takes it away
with the entity; the component's entity gets the `LevelRoot`, so all of the
above works with it. Code can use it too:

```rust
# use ponko::prelude::*;
# use ponko::tilemap::TileMapFile;
# fn f(ctx: &mut Ctx) {
ctx.world.spawn((d2::Transform::at(vec2(0.0, 0.0)), TileMapFile::new("maps/meadow.tmj")));
# }
```

A world save holds only that entity, not the tiles; in a level that was
[entered](#levels-that-remember) the changed tiles are remembered and saved.
Neither of the two is in the C API yet.

## Autotiling and colliders for maps built in code

An `AutoTile` rule picks each tile's frame from its filled neighbours, so a
wall drawn cell by cell joins up by itself. `AutoTile::four` takes 16 frames,
one per mask of the four sides (N = 1, E = 2, S = 4, W = 8);
`AutoTile::blob` takes the 47 frames of an 8-neighbour "blob" set, and
`AutoTile::eight` a function from the 8-neighbour mask.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/level.rs:walls}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:autotile}}
```

</div>
</div>

- `map.autotile(&rule, |x, y| filled)` sets the whole map at once;
  `map.paint_autotile(&rule, x, y, on)` fills or clears one cell and fixes
  its neighbours.
- `map.solid_rects(|tile| solid)` merges the solid cells into few
  rectangles (map pixels, from its top-left); with `physics`,
  `map.colliders(position, |tile| solid)` gives a fixed body per rectangle,
  ready for `spawn_batch`, and `map.one_way_colliders(position, |tile| ledge)`
  one per ledge. Spawn them again after changing the map.

`cargo run --release --example level --features physics` shows all of it.
