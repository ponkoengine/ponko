# Block maps: levels to walk in, built of blocks

> **Maturity: [tested](maturity.md).** Game: none yet. Tests: `tests/blocks.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the list
> of checks). Graphics: pictures of the editor, looked at on macOS.

A `BlockMap` is a 3D level on a grid: floors, walls, doors, ramps and stairs. It
is the quick way to rooms you can walk in. It comes with a set of grey blocks,
so it needs no files, and when the real walls are modelled, the same level
takes them.

![A house of grey blocks in the editor](images/new-editor-blocks.jpg)

In the editor it is **Add > Block Map**, or just the key `B` in a 3D level: see
[Blocks in the editor](new-editor.md#blocks). From code:

```rust
# fn setup(ctx: &mut Ctx) {
let mut map = BlockMap::new(vec3(2.0, 2.0, 2.0)); // how large a cell is
map.fill_floor(ivec3(0, 0, 0), ivec3(5, 0, 3), Some(Block::new("floor")));
map.fill(ivec3(0, 0, 0), ivec3(5, 0, 0), Some(Block::new("wall")));
map.set(ivec3(2, 0, 0), Some(Block::new("door")));
map.set(ivec3(5, 0, 2), Some(Block::new("stairs").turned(1)));
ctx.world.spawn((ponko::d3::Transform::default(), map));
# }
# let _ = setup;
```

The map is drawn and, with the `physics3d` feature, solid: characters, bodies and
rays meet it like any other level. Set `solid` to `false` for one that is only
seen.

## Cells, blocks and floors

Each cell has room for a **block**, and beside it a **floor**: a plate right
under the cell. A wall stands on the floor of its own cell, and that floor is
the ceiling of the cell below, so storeys go on top of each other.

| | |
|---|---|
| `map.get(cell)`, `map.set(cell, block)` | The block in a cell; `None` empties it |
| `map.fill(from, to, block)` | A whole box of cells |
| `map.floor(cell)`, `map.set_floor(..)`, `map.fill_floor(..)` | The same for floors |
| `map.cells()`, `map.floors()`, `map.bounds()` | What there is, and where |
| `map.cell_at(point)`, `map.floor_of(cell)` | From a place to its cell, and back to where somebody in it stands |

`Block::new("wall").turned(1)` is a wall after a quarter turn to the left, seen
from above. Without a turn a wall stands at the far side of its cell (-Z), and
ramps and stairs go up that way.

The grey blocks (`GREY_BLOCKS`):

| | |
|---|---|
| `cube`, `half` | The whole cell, and its lower half |
| `floor` | A thin plate, for `set_floor` |
| `ramp`, `stairs` | Up to the next level over one cell |
| `low_ramp`, `high_ramp` | The same over two cells |
| `wall`, `corner` | A thin wall at one side, and at two |
| `door`, `window` | A wall with an opening |
| `pillar` | A column in the middle |

They have a line at every metre, so sizes can be seen.

## Colours and pictures

The grey blocks take [material files](materials.md): one for the walls, one for
the floors, and one for the slopes of ramps and stairs, which make roofs. In the
editor these are **Walls**, **Floor** and **Slopes** of the Block Map. From code:

```rust
# fn f(map: BlockMap) -> BlockMap {
map.with_materials("materials/plaster.json", "materials/planks.json", "materials/tiles.json")
# }
# let _ = f;
```

An empty name leaves them grey. A material's picture goes on from one block to
the next and repeats every 2 m; its `tiling` changes that.

## Walking through it

A character walks over the seams between blocks without catching on them, and up
ramps and stairs. This is all the code a first-person walk through a level needs,
with a **Character** that has a **Camera Target** in it, and an [action](actions.md)
called `move`:

```rust
use ponko::d3::{Character, FirstPersonCamera};

# fn game() -> Game {
Game::new("Rooms", 1280, 720)
    .setup(|ctx| {
        ctx.world.insert_resource(FirstPersonCamera::default());
        ctx.input.capture_mouse(true);
    })
    .system(|ctx: &mut Ctx| ctx.world.resource_mut::<FirstPersonCamera>().look_input(&ctx.input))
    .sim_system(walk)
# }
# let _ = game;

fn walk(ctx: &mut Ctx) {
    let keys = ctx.input.action_axis2("move");
    let wish = ctx.world.resource::<FirstPersonCamera>().walk_direction(keys) * 4.0;
    ctx.world.query::<&mut Character>().for_each(|hero| {
        hero.velocity.x = wish.x;
        hero.velocity.z = wish.z;
    });
}
```

## Changing it while the game runs

Set a cell and the map is drawn and solid that way from the next tick on. Only
the part around the cell, 16 cells a side, is built anew. What a ray hits is a
`BlockPart`, which says whose it is:

```rust
use ponko::blocks::BlockPart;

# fn dig(ctx: &mut Ctx, hit: ponko::d3::Hit) {
// The pickaxe takes away the block it hits.
if let Some(&BlockPart(map)) = ctx.world.get(hit.entity)
    && let Some(map) = ctx.world.get_mut::<BlockMap>(map)
{
    // Half a step into the block; the other way is the empty cell before it.
    let cell = map.cell_at(hit.point - hit.normal * 0.01);
    map.set(cell, None);
}
# }
# let _ = dig;
```

`cell_at` takes a point in the map's own space. For a map that isn't at the
origin, ask with `transform.to_local(..)`.

A block map is a component like any other, so it is in levels, prefabs and
[saves](storage.md).

## Your own blocks

```rust
let map = BlockMap::new(vec3(4.0, 3.0, 4.0)).with_set("kits/castle.glb");
# let _ = map;
```

A set is one [model file](blender.md). Each object in it is a block, with the
object's name:

- An object called `Wall` takes the place of the grey wall (`wall`, in any
  spelling with small and large letters). What the file doesn't have stays grey,
  so a level can be painted first and dressed bit by bit.
- Other objects are more blocks: `Lamp post`, `Crate`, `Arch`.
- The object's origin goes to the middle of the cell's lower side. Where it is in
  the file doesn't matter, so they can stand next to each other there.
- Model a wall at the far side of its cell, as the grey one: in Blender that is
  the side towards +Y. The level's walls then all stand where they did.
- Materials come along.

Blocks keep the size they have in the file. The grey ones are as large as the
cells.

## What it costs

Blocks of 16 × 16 × 16 cells become one mesh and one collider, without the sides
nobody can see. On a laptop (Apple silicon, a development build) 55,200 blocks
took 50 ms to build, and one changed cell 0.5 ms.

Not made for this: smooth hills ([terrain](terrain.md) does that), and a world of
millions of blocks that is dug up all over.

The C and C++ API doesn't have block maps yet.
