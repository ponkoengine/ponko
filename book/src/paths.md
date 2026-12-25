# Paths: things that go along a line

> **Maturity: [tested](maturity.md).** Game: none yet. Tests: `tests/paths.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the list
> of checks). Graphics: not needed.

A `Path` is a line or a curve through points, in 2D or 3D: a guard's beat, the
lane of a tower defence game, a train's track, the ride of a camera. A
`PathFollower` has an entity go along it, always at the same speed.

```rust
use ponko::d2::Transform;

# fn setup(ctx: &mut Ctx) {
let lane = ctx.world.spawn((
    Transform::default(),
    Path::smooth([vec2(0.0, 0.0), vec2(120.0, 40.0), vec2(200.0, -30.0), vec2(320.0, 0.0)]),
));
ctx.world.spawn((
    Transform::default(),
    // Sprite, health, whatever a creep has...
    PathFollower::new(lane).speed(60.0).turn_along(),
));
# }
# let _ = setup;
```

The path's points are relative to its entity's transform: move, turn or
stretch that, and everybody on the path comes along. In 3D it is the same with
`vec3` and `d3::Transform`.

## Kinds of paths

| | |
|---|---|
| `Path::straight(points)` | Straight lines, with corners at the points |
| `Path::smooth(points)` | A curve through all the points |
| `Path::with_handles(points)` | A curve you bend yourself: each point is `[before, point, after]`, with two handles relative to it, as in a drawing program |
| `.closed()` | Goes on from the last point to the first |

## Going along

What a `PathFollower` can do:

| | |
|---|---|
| `.speed(60.0)` | Units a second; negative goes backwards |
| `.from(120.0)` | Starts that far along the path |
| `.turn_along()` | Turns the way the path goes: in 2D its right side goes first, in 3D its front |
| `.at_end(PathEnd::Loop)` | At the end starts again, as if nothing is said; `PingPong` turns round, `Stop` stays |
| `.to_the_side(2.0)` | Keeps that far to the right of the path, so many can go side by side |

Its fields can be changed at any time: set `speed` to 0 and it waits.

At the end of the path a `PathDone` is sent, and again each time it starts anew
or turns round:

```rust
fn creeps_get_through(ctx: &mut Ctx) {
    for done in ctx.events.read::<PathDone>() {
        ctx.commands.despawn(done.entity);
        // One life less.
    }
}
# let _ = creeps_get_through;
```

Followers move before the systems of a tick. One with a body, best a
kinematic one, gets a velocity instead of being put somewhere, so it is a
platform that carries whoever stands on it:

```rust
use ponko::d2;

# fn setup(ctx: &mut Ctx, track: Entity) {
ctx.world.spawn((
    PathFollower::new(track).speed(40.0).at_end(PathEnd::PingPong),
    d2::Transform::default(),
    d2::RigidBody::kinematic(),
    d2::Collider::rect(vec2(48.0, 8.0)),
));
# }
# let _ = setup;
```

For a platform in a network game whose players are predicted there is
[`MovingPlatform`](physics.md#moving-platforms): where it is depends only on
the time, so nobody has to send it.

## Asking a path

```rust
# let path = Path::smooth([vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(200.0, 50.0)]);
# let player = vec2(80.0, 20.0);
let spot = path.at(120.0); // 120 units along: position, direction, distance
let near = path.nearest(player); // the place on the path nearest to the player
let part = near.distance / path.length(); // how much of the race is behind them
let corner = path.distance_of(1); // how far along the second point is
# assert!(spot.distance == 120.0 && part > 0.0 && corner.is_some());
```

These are in the path's own space. For a path whose entity isn't at the origin,
ask with `transform.to_local(..)`, or have the path as it is in the world:

```rust
# use ponko::d3::Transform;
# fn f(ctx: &mut Ctx, track: Entity, player: Vec3) -> Option<f32> {
let t = *ctx.world.get::<Transform>(track)?;
let track = ctx.world.get::<Path>(track)?.map(|p| t.to_world(&Transform::at(p)).position);
let lap = track.nearest(player).distance;
# Some(lap)
# }
# let _ = f;
```

The [guard recipe](cookbook/gameplay.md#a-guard-that-patrols-and-gives-chase)
finds its way back to its beat like this.

## A road, its cars and its noise

Whatever else takes a line takes a path, so that a road and the cars on it
share one curve:

```rust
use ponko::audio::AmbientShape;
use ponko::render::{InstancePath, MeshData, SweepOptions};

# fn road(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
// The road's mesh, six units wide.
let options = SweepOptions::default().with_closed_path(path.is_closed());
let road = MeshData::sweep(&path.line(), &[vec2(-3.0, 0.0), vec2(3.0, 0.0)], &options)?;
// Thousands of cars that the graphics card moves.
let lanes = [InstancePath::from(path)];
// The hum that comes from all along it.
let hum = AmbientShape::from(path);
# let _ = (road, lanes, hum);
# Ok(())
# }
# let _ = road;
```

See [swept meshes](3d-models.md#sweep-a-road-over-terrain), [instances that follow
paths](3d-crowds.md#instances-that-follow-paths) and [ambient
sounds](audio.md).

## Drawing one

In the editor, **Add > Path** and click where it should go; see [Paths in the
editor](new-editor.md#paths). It is saved with the level like everything else.

A line drawn on an object layer in Tiled becomes a `Path` when the map is
spawned, a polygon a closed one. They are on the object's entity: find it by
its name or class and send somebody along.

Paths are not in the C and C++ API yet. There, a level's file can have them,
followers included.
