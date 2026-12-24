# Fog of war

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/fog.rs`,
> `crates/ponko_ffi/tests/fog.rs`. Platforms: macOS, headless. Graphics: the
> picture was looked at on Metal; no picture test.
> Missing: a reference game that uses it, and the picture on Windows, Linux
> and the web.

What your units can't see is dark, and what hides there isn't on the screen.
A `FogOfWar` in the world does it: whoever has `Sight` sees, around walls and up
to higher ground, and the engine draws the rest.

<div class="lang-pair">
<div>

```rust
use ponko::fog::{FogOfWar, HiddenInFog, Sight, Team};
# let crab = Sprite::new(ctx.gfx.create_texture(1, 1, &[255; 4]));
let mut fog = FogOfWar::new(uvec2(64, 64), 16.0); // 64 × 64 cells of 16 pixels
fog.block_where(|at| at.x > 200.0 && at.x < 216.0); // a wall
ctx.world.insert_resource(fog);
ctx.world.spawn((d2::Transform::at(vec2(100.0, 100.0)), crab, Sight::new(160.0)));
ctx.world.spawn((d2::Transform::at(vec2(300.0, 100.0)), crab, Team(1), HiddenInFog));
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:fog_start}}
```

</div>
</div>

Then ask it, in the simulation: a guard shoots only at what their team sees.

<div class="lang-pair">
<div>

```rust
use ponko::fog::{FogOfWar, Team};
# let target = vec2(1.0, 1.0);
# ctx.world.insert_resource(FogOfWar::new(uvec2(8, 8), 1.0));
let fog = ctx.world.resource::<FogOfWar>();
if fog.visible(Team(1), target) { /* shoot */ }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:fog_ask}}
```

</div>
</div>

`visible` is what a team sees now, `explored` what it ever has, both as of the
end of the last tick. `explored_part` is how much of the map that is, from 0
to 1.

Two examples to play with: `cargo run --release --example fog`, a cave with
doors and a map in the corner, and `--features 3d --example strategy`, hills
with camps in the dark.

![A crab in a cave: the room it sees is bright, rooms it has been in are dim, the rest is black, and a map in the corner shows the same](images/fog-cave.jpg)

![Hills under fog: blue units and what they see in colour, a red camp seen before in the dark](images/fog-hills.jpg)

## The map

| | |
|---|---|
| `FogOfWar::new(cells, cell_size)` | a 2D map, seen from above |
| `FogOfWar::on_ground(cells, cell_size)` | the ground of a 3D world: cells lie along x and z, and every question takes a `Vec3` too |
| `FogOfWar::of_map(&map, origin, \|tile\| ...)` | the cells of a [tile map](tiles.md), square, isometric or hexagonal; the tiles you name are walls |
| `.with_origin(at)` | where cell (0, 0) begins, if not at (0, 0) |
| `block_where(\|at\| ...)` | walls, by the middle of each cell: from a [navigation grid](pathfinding.md), a level, your own list |
| `levels_from(step, \|at\| height)` | hills, from the height of the ground: a level for every `step` world units |
| `set_blocked(cell, false)` | one cell: a door opens. Whoever looks there looks again |

One cell is a good size for the smallest wall that should hide something. In the
cave of the example:

```rust
{{#include ../../examples/fog.rs:fog}}
```

**Walls** hide what is behind them and are seen themselves. If A sees B, B sees
A, as long as both see far enough and stand equally high: nobody is shot from
the dark by someone they could have seen. Between two walls that only touch at
a corner one can look through.

**Hills** hide what is behind and above: a unit sees up to its own level, so
those on the hill see those below and not the other way round. That is meant:
high ground is worth having. `Sight::new(300.0).above(2)` has its eyes two
levels up, a tower or a balloon.

## Who sees

`Sight::new(range)` sees all around, `.cone(90.0)` a quarter circle to where the
entity faces: +x of a 2D transform, -Z of a 3D one. `Team(n)`, 0 to 31, says
for whom; without one it is team 0. All of it can change at any time, and the
eyes go with the entity when it is despawned.

Units that stay in their cell cost nothing, others only what is around them.
500 units that see 12 cells far on a map of 512 × 512 cells, a tenth of them
walking into another cell in every tick:

| | median | 95 of 100 ticks under |
|---|---|---|
| No walls | 0.23 ms | 0.26 ms |
| A tenth of the cells are walls | 0.31 ms | 0.86 ms |
| Nobody moves | 0.01 ms | |

(An Apple M-series Mac under heavy other load, engine at `opt-level = 1`; a
release build is faster.)

## What hides in it

- `HiddenInFog` on an enemy: it is drawn only while the team on the screen sees
  it. It can't be clicked or chosen then, isn't heard and shows no smoke, and
  what is attached to it goes with it. Its own team always sees it.
- `RememberedInFog` on a building: it stays as it was when it was seen last,
  also when it has burnt down since, until somebody looks there again. For
  something large, `RememberedInFog::new(radius)`: whoever sees any part of it
  sees it. Skinned models aren't remembered.

The entities themselves stay where they are, so the simulation knows of nothing
hidden: only the picture, the pointer and the ears do. What you draw yourself
over an enemy, such as a bar, asks `ctx.hidden_in_fog(enemy)` first. When something isn't on
the screen and you wonder why, `ctx.why_not_visible(entity)` says that it is in
the fog.

## The picture

It is black where nobody has been, darker and nearly gray where nobody looks
now, soft at the edges, and it fades over a quarter of a second. It lies over
the world and under the UI, in every camera: a [minimap](viewports.md) shows the
same fog. `FogPicture` changes it:

```rust
use ponko::fog::{FogLook, FogPicture, Team};
# let (me, ally) = (0, 2);
let navy = FogLook { unseen: Color::hex(0x0A1020), remembered: 0.4, ..default() };
ctx.world.insert_resource(FogPicture::of(Team(me)).and(Team(ally)).with_look(navy));
```

| `FogLook` | Default | |
|---|---|---|
| `unseen` | black | the colour where the team has never been |
| `remembered` | 0.55 | how bright it is where nobody looks now |
| `saturation` | 0.35 | how colourful it is there |
| `fade` | 0.25 | seconds a place takes to light up or go dark |
| `softness` | 1 | 0 shows the cells as they are, for pixel art |

`picture.on = false` shows everything, for a replay or a player who is out.
`picture.show(team)` changes sides. In split screen all cameras show the same
fog, that of the teams in the picture together.

Only a map that fills in, without sight and sides? `reveal` does it:
[A map that fills in](cookbook/world.md#a-map-that-fills-in).

## Playing together

What each team sees belongs to the simulation: it is worked out with whole
numbers in every tick, is the same for everyone in [lockstep](lockstep.md), goes
back with a [rollback](rollback.md) and is in a [save](storage.md). `FogPicture`
isn't: each machine shows its own player's side.

In lockstep every machine knows everything, and a player who changes the game can
look into the dark. With [a server](replication.md) they can't, if it only sends
what a player's team sees:

```rust
use ponko::fog::{FogOfWar, Team};
use ponko::net::{PeerId, Replication};

fn team_of(player: PeerId) -> Team {
    Team(u8::from(player != PeerId::HOST)) // the host against the rest
}
let replication = Replication::new()
    .component::<d2::Transform>()
    .seen_by(|world, player, entity| {
        let (fog, at) = (world.resource::<FogOfWar>(), world.get::<d2::Transform>(entity));
        at.is_none_or(|t| fog.visible(team_of(player), t.position))
    });
# let _ = replication;
```

## In C and C++

`ctx.fog_start` takes the walls and the levels as arrays with a byte for each
cell. `fog_set_sight`, `fog_hide` and `fog_remember` are the components,
`fog_at` answers for a place, `hidden_in_fog` for an enemy, `fog_show` is the picture. Tile maps that aren't
square, and `seen_by`, are Rust only.
