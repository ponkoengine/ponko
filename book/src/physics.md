# Physics: bodies that fall, stack and bounce

> **Maturity: [tested](maturity.md).** Game: Ember Hop, packaged and played by
> the list of checks (recorded on macOS). Tests: `tests/physics.rs`,
> `tests/physics2d_queries.rs`, `tests/tilemap_physics.rs`,
> `tests/one_way_2d.rs`, `tests/character_2d.rs`; with
> `physics-determinism` the same pile and Ember Hop's autopilot give the same
> result on each OS. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not involved.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release; the level is tested until it lands.

Crates that tumble, balls that bounce, doors that push things, triggers that
notice who walked in: 2D rigid-body physics, built on
[rapier](https://rapier.rs). A new 2D project (`ponko new` or the editor)
has it on, with gravity. In another one it's behind the `physics` feature:

```toml
ponko = { version = "0.2", features = ["physics"] }
```

(The C library, `ponko_ffi`, has it on by default.) For 3D bodies, terrain
and a walking character, see [3D physics](physics3d.md).

Turn it on with gravity in pixels per second² (y is down) and add the
systems that react to it. A game that never does and loads a level with
bodies says so once on stderr, for they would only stand there:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/physics.rs:setup}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_setup}}
```

</div>
</div>

The physics step is a simulation system in the `Physics`
[phase](systems.md#phases), wherever you call `physics`. Systems that move
things for this tick's step (forces, velocities) go in `BeforePhysics` with
`.add(Phase::BeforePhysics, f)` (C++: `.add(ponko::phase::before_physics, f)`);
`sim_system`s run after the step and see its result.

## Bodies and colliders

An entity becomes a physics body with three components: a `d2::Transform`, a
`RigidBody` (how it moves) and a `Collider` (its shape, in pixels). The
components bring what they need
([required components](ecs.md#required-components)): a `RigidBody` brings a
`d2::Transform` (at the origin) and a `Velocity` (at rest) if the spawn has
none, and a `Collider` without a body brings `RigidBody::fixed()`. So a wall
is a transform and a collider, and a spawn names only what differs:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/physics.rs:bodies}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_bodies}}
```

</div>
</div>

| Rust | C++ | Meaning |
|---|---|---|
| `RigidBody::dynamic()` | `ponko::dynamic_body()` | moved by gravity and collisions |
| `RigidBody::fixed()` | `ponko::fixed_body()` | never moves: ground, walls |
| `RigidBody::kinematic()` | `ponko::kinematic_body()` | moved only by you; carries and pushes, isn't pushed |
| `Collider::circle(r)` | `ponko::circle_collider(r)` | |
| `Collider::rect(size)` | `ponko::rect_collider(size)` | |
| `Collider::capsule(h, r)` | `ponko::capsule_collider(h, r)` | vertical, `h` tall from end to end; good for characters |
| `Collider::polygon(&points)` | `ponko::polygon_collider({points...})` | convex, 3 to 8 corners: ramps, rocks, ships |
| `.density(d)`, `.friction(f)`, `.restitution(r)` | fields of the same name | mass per pixel², 0 ice..1 rubber, bounciness |
| `.sensor()` | `.sensor = true` | reports overlaps, doesn't push |
| `.offset(v)` | `.offset = v` | shape moved from the entity's position |

A polygon is the convex hull of its corners, given around the entity's
position in any order; `collider.shape.points()` reads them back (C++:
`world.collider_points(e)`). For a concave shape, such as an L, split it
into convex pieces on separate bodies. Corners without an area (from a scene
file, say: fewer than three, all in one place or on one line) make a collider
that touches next to nothing, and an error in the log that names the entity.

A rigid body also has `gravity_scale`, `linear_damping`, `angular_damping`,
`lock_rotation` (characters that shouldn't tip over) and `ccd` (continuous
collision detection, so bullets don't pass through thin walls). `.mass(900.0)`
gives it a mass of its own instead of density × area, and `.center_of_mass(v)`
says where that sits, in the body's frame: low for a boat (C++:
`ponko::with_mass(body, 900)`, `ponko::with_center_of_mass(body, v)`).

**`d2::Transform` stays the source of truth.** After each step, dynamic bodies
write their new position and rotation into it, so sprites, attachments, the
spatial grid and everything else just follow. Set a transform yourself and
the body teleports there; a kinematic one [moves there](#platforms-lifts-and-doors).
Change a `RigidBody` or `Collider` and the body takes
the new values where it is; despawn the entity (or remove either component) and
it's gone.

**A body is as large as its entity.** The sizes in a collider are times the
scale of its transform, as the picture is: `shape:square` is 128 pixels wide, so
`Collider::rect(vec2(128.0, 128.0))` fits it at every scale, also when the scale
changes while the game runs. What can't be stretched takes the larger side: the
radius of a circle. `collider.at_scale(scale)` gives the result, for a query with
an entity's own shape. Speeds and a character's `step_height` don't scale.

Every body has a `Velocity` component (the body requires one): read it for
the body's speed after every step, or set it (a jump, a thrown crate, a
moving platform):

```rust
# let player = ctx.world.spawn((ponko::d2::Transform::default(),));
ctx.world.insert(player, ponko::d2::Velocity::linear(vec2(0.0, -400.0))); // jump: y is down
```

In C++, `ponko::velocity` is a plain struct, so it also works as a query
column. Bodies and colliders need converting, so like sprites they're read
and written with `get`/`set`, not queried.

## Platforms, lifts and doors

A kinematic body goes where you put it: set its transform in a simulation
system, and the next step moves it there with the speed that takes. So it
carries the crates and characters on it, pushes what is in its way and is drawn
smoothly. It works the same in 3D.

```rust
use ponko::d2;

fn lift(ctx: &mut Ctx) {
    let height = (ctx.time.sim_time() as f32).sin() * 40.0;
    ctx.world
        .query::<(&d2::RigidBody, &mut d2::Transform)>()
        .for_each(|(body, t)| {
            if body.kind == BodyKind::Kinematic {
                t.position.y = 200.0 + height;
            }
        });
}
# Game::new("t", 1, 1).physics(vec2(0.0, 980.0)).sim_system(lift).run_headless(2);
```

- **Or set its `Velocity`**, and it goes on by itself.
- **Far away is a teleport.** A body put more than 64 pixels (2 m in 3D) away
  in one step, or turned by more than a quarter turn, jumps there and carries
  nothing.
- **Other kinds teleport however near it is:** a dynamic body moves by its
  velocity and by forces.

For a platform that goes there and back, there is
[`MovingPlatform`](#moving-platforms).

## Smooth on every display

Physics steps at a fixed rate (60 a second), and a display may show 144
frames. So in a window, moving bodies are drawn between their last two steps:
`Game::physics` adds the frame system `systems::interpolate_physics`, which
blends the `d2::Transform` of each moving body, and of what is
[attached](attachments.md) to it, for the frame. Sprites, a
[follow camera](camera-ui.md#camera-rigs) and your own frame systems all see
that pose, so a followed body stays still on the screen.

- **Simulation systems never see it.** Before each tick every transform is
  back at its exact step, and a world save has the exact steps too, also one
  made in a frame system. Headless runs never blend.
- **Move the camera in a frame system** (`.system(f)`) or with a rig, not in a
  `sim_system`: one that moves only at ticks shows the body swaying.
- **A teleport isn't blended.** A body whose position you set is drawn there
  at once. A kinematic one [moves there](#platforms-lifts-and-doors), smoothly.
- **Turning a body is not a teleport.** A rotation you set in a frame system
  (a player that faces the mouse) is drawn as you set it, and the body still
  moves smoothly.
- To draw bodies at their last step, take it out:
  `.remove(Systems::INTERPOLATE_PHYSICS)` (C++:
  `game.remove(ponko::systems::interpolate_physics)`).

## Collisions

Ask what touched what by component. `touched_by` gives everything of one kind
that an entity began to touch, `touches` every pair of two kinds, always in the
order you name them:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# #[derive(Component)]
# struct Coin;
# #[derive(Component)]
# struct Bullet;
# #[derive(Component)]
# struct Enemy { health: i32 }
# struct Player(Entity);
fn pickups_and_hits(ctx: &mut Ctx) {
    let player = ctx.world.resource::<Player>().0;
    for coin in ctx.touched_by::<Coin>(player) {
        ctx.world.despawn(coin);
    }
    for (bullet, enemy) in ctx.touches::<Bullet, Enemy>() {
        ctx.world.get_mut::<Enemy>(enemy).unwrap().health -= 1;
        ctx.world.despawn(bullet); // hits no second enemy
    }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_touches}}
```

</div>
</div>

They work in 2D and 3D, for sensors and solid colliders, in a
[simulation system](systems.md) (it runs after the physics step) or a frame
system. The loop's body may change the world: an entity despawned earlier in
the same tick, by this loop or another system, is left out.

Underneath are events. When two colliders start or stop touching, the step
sends a `CollisionStarted` or `CollisionStopped`, with the two entities in no
particular order: `hit.other(player)` is the one that isn't the player, if the
player is in it. `sensor` tells overlaps with a sensor apart from real contacts.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/physics.rs:collisions}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_collisions}}
```

</div>
</div>

Like all [events](events.md), each system sees each collision once.

Which pairs report a touch, in 2D and 3D: something has to move, and two
solid things report one only if physics can keep them apart.

| | a dynamic body | a kinematic body | a fixed body |
|---|---|---|---|
| **a solid dynamic body** | yes | yes | yes |
| **a solid kinematic body** | yes | no; two `d3::Character`s do | no |
| **a sensor on a dynamic body** | yes | yes | yes |
| **a sensor on a kinematic body** | yes | yes | yes |
| **a sensor on a fixed body** | yes | yes | no, neither moves |

So a hero you move yourself (`RigidBody::kinematic()`) picks up a coin and
opens a door, whatever body they have, as long as one of the two is a
`.sensor()`. Walking into a solid wall says nothing.

A collision also stops when one of the two is despawned or loses its body or
collider, so an entity in a `CollisionStopped` may be gone already. A counter
on a pressure plate stays right; code that reads the other entity's components
has to expect none (`ctx.world.get::<T>(e)` returns `None`). Changing a
setting of a body or collider that touches something (its friction, mass or
shape) ends nothing. Loading a world replaces every entity and sends no stops.

## One-way platforms

A collider that is `one_way` is solid from one side only: a ledge you jump up
through and then stand on. `drop_through` lets a body fall down through the
ledges it stands on, for "down and jump":

<div class="lang-pair">
<div>

```rust
fn build_ledge(ctx: &mut Ctx) {
    let ledge = ponko::d2::Collider::rect(vec2(200.0, 12.0)).one_way(Vec2::NEG_Y); // y is down: solid from above
    ctx.world.spawn((ponko::d2::Transform::at(vec2(400.0, 500.0)), ledge));
}

fn jump(ctx: &mut Ctx, player: Entity) {
    let down = ctx.input.key_down(Key::Down);
    if !ctx.input.key_pressed(Key::Space) || (down && ctx.physics.drop_through(player)) {
        return;
    }
    ctx.world.get_mut::<ponko::d2::Velocity>(player).unwrap().linear.y = -420.0;
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_one_way}}
```

</div>
</div>

- The direction is in the entity's own frame, so it turns with a platform
  that turns. It may be any direction: a gate you can only leave.
- A body that is partly inside when it comes to rest keeps passing until it
  is out, so nothing pops up onto a ledge it only half reached.
- `drop_through` returns false when the body stands on no ledge, so the same
  button can jump. Everything else stays solid on the way down.
- Rays, casts and overlaps find a one-way collider from every side.
- Give bodies that fall very fast onto thin ledges `ccd`, as with thin walls.
- Tiles can be ledges too, from code and from Tiled and LDtk:
  [Solid tiles and ledges](tiles.md#solid-tiles-and-ledges).

## What things are made of

`ctx.surface(&hit)` says what a query hit, for its sound and its dust, and
`character.ground` has the `surface` under its feet. An entity says it with
`Surface::new("wood")`, for all that is attached to it too, and the solid tiles
of a level with their class in Tiled. It is `""` if nobody said.

```rust
# use ponko::prelude::*;
fn step(hero: &d2::Character) -> Option<&'static str> {
    Some(match hero.ground?.surface.as_str() {
        "grass" => "sounds/rustle.ogg",
        _ => "sounds/step.ogg",
    })
}
# let _ = step;
```

## Collision layers

What is a wall, what is a bullet, and which of them touch? Name the layers
once, for 2D and 3D, and say which pairs pass through each other:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
fn main_game() -> Game {
    Game::new("Crab Quest", 1280, 720)
        .physics(vec2(0.0, 980.0))
        .collision_layers(
            CollisionLayers::new(["player", "enemy", "bullet", "wall"])
                .ignore("bullet", "bullet")
                .ignore("bullet", "player"),
        )
}

fn shoot(ctx: &mut Ctx, from: Vec2, at: Vec2) {
    // No shot through a wall.
    let walls = d2::QueryFilter::default().layers(["wall"]);
    if ctx.physics.cast_ray(from, at - from, from.distance(at), walls).is_some() {
        return;
    }
    ctx.world.spawn((
        d2::Transform::at(from),
        d2::RigidBody::dynamic(),
        d2::Collider::circle(4.0).layer("bullet"),
        d2::Velocity::linear((at - from).normalize_or_zero() * 600.0),
    ));
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:collision_layers}}
```

</div>
</div>

A collider without a layer is on `"default"`, which is always there and can be
ignored like the others. The same names work everywhere:

| Where | How |
|---|---|
| a prefab or scene | `"layer": "bullet"` in the `Collider`; the editor offers the game's names |
| a [level](tiles.md#solid-tiles-and-ledges) | the property `collision_layer` on a Tiled layer or tile, `LevelOptions::collision_layer` for LDtk |
| a [Blender](blender.md) scene | the property `ponko:collision_layer` |
| 3D | `.layer("wall")` on a `Collider`, a `Character` and a `TerrainCollider`; the field `layer` of a `Vehicle` says what its wheels are |
| a query | `.layers(["wall", "door"])` on a `QueryFilter`, 2D or 3D |

A misspelled name is an error on stderr with the closest one there is; the
collider is on `"default"` then, and a query sees nothing.

The table is a resource, so rules can change while the game runs, from the next
physics step on. It isn't in a save: set it again from the state that is.

```rust
# use ponko::prelude::*;
fn set_ghost(ctx: &mut Ctx, ghost: bool) {
    let layers = ctx.world.resource_mut::<CollisionLayers>();
    layers.set_touch("player", "enemy", !ghost).unwrap();
}
```

In C++ that is `ctx.set_layers_touch("player", "enemy", !ghost)`. To try
pairs out, open **Collision layers** in the [inspector](inspector.md).

A game has at most 30 layers. For a rule about one collider rather than a
kind of thing, `layer` and `layers` also take `CollisionGroups`: a collider is
in the groups of its `memberships` bits and touches colliders whose memberships
share a bit with its `filter`, if they agree. The game's layers have the bits
from 0 on, in their order.

### Why don't they touch?

When a bullet flies through an enemy, ask:

```rust
# use ponko::prelude::*;
fn debug_hit(ctx: &mut Ctx, bullet: Entity, enemy: Entity) {
    for reason in ctx.why_no_contact(bullet, enemy) {
        println!("{reason}"); // the layers "bullet" and "enemy" pass through each other
    }
}
```

It names everything that keeps the two apart: their layers, two bodies that
never move, a missing component, a paused step, how far apart they are. C++ has
`ctx.why_no_contact(a, b)`, the inspector answers it for two selected entities,
and an agent asks with the tool [`why_no_contact`](agents.md).

## A character that runs and jumps

A hero shouldn't tumble, stick to walls or hop down a slope as a crate does.
Give it a `d2::Character` next to its collider, set how fast it walks, and
tell it to jump:

<div class="lang-pair">
<div>

```rust
fn setup(ctx: &mut Ctx) {
    ctx.world.spawn((
        ponko::d2::Transform::at(vec2(100.0, 100.0)),
        ponko::d2::Collider::rect(vec2(12.0, 20.0)), // or a capsule
        ponko::d2::Character::default(),
    ));
}

/// Added with `.add(Phase::BeforePhysics, hero)`.
fn hero(ctx: &mut Ctx) {
    let run = f32::from(ctx.input.key_down(Key::Right)) - f32::from(ctx.input.key_down(Key::Left));
    let jump = ctx.input.key_pressed(Key::Space);
    ctx.world.query::<&mut ponko::d2::Character>().for_each(|hero| {
        hero.velocity.x = run * 120.0;
        if jump {
            hero.jump(320.0);
        }
    });
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_character}}
```

</div>
</div>

The physics step adds gravity to `velocity.y` and moves it:

- It walks up slopes to `max_slope` (50°), climbs steps to `step_height`
  (4 pixels), and stays on the ground downhill (`snap_distance`, 6 pixels).
  It runs over the seams of a tiled floor without catching.
- It rides platforms that move, and keeps their speed when it leaves them.
- It stands on [one-way platforms](#one-way-platforms), and
  `ctx.physics.drop_through(hero)` lets it down.
- `grounded`, `ground` (the `entity` it stands on, its `normal` and its
  [`surface`](#what-things-are-made-of)) and `wall` (-1 left, 1
  right) say what it touches. `landed` and `jumped` are true for one tick: the
  moment for a sound.
- `jump` forgives the timing: it works a moment after running off a ledge
  (`coyote_time`) and a moment before landing (`jump_buffer`). For a double jump
  or a jump off a wall, set `velocity.y` yourself.
- It pushes dynamic bodies as something with `push_mass` would, and sets off
  sensors. Nothing pushes it; for a knockback, set its `velocity`.
- With no gravity (`Game::physics(Vec2::ZERO)` or `gravity_scale` 0) it moves
  in every direction and slides along walls: a character seen from above.

In a frame, the entity's `Velocity` says how fast the character really went. The
[platformer recipe](cookbook/physics.md#a-platformer-player) adds the short hop,
and [Ember Hop](ember-hop.md) is a whole game with it.

### Moving platforms

A platform to ride, a lift, a saw: give it its way, and the engine moves it
there and back, over and over.

```rust
use ponko::d2;

# fn setup(ctx: &mut Ctx) {
ctx.world.spawn((
    MovingPlatform::new([vec3(0.0, 80.0, 0.0), vec3(120.0, 80.0, 0.0)], 40.0), // its way, and pixels a second
    d2::Transform::default(),
    d2::RigidBody::kinematic(),
    d2::Collider::rect(vec2(48.0, 8.0)),
));
# }
# let _ = setup;
```

It works in 3D with the `d3` components. Where it is depends only on the time
(`platform.at(seconds)`), so a network game whose players are
[predicted in the level](replication.md#walls-slopes-and-moving-platforms)
sends nothing for it, and they ride it exactly. In other network games, spawn it
on the server only and replicate its transform.

For curves, drawn in the editor, and for things that turn on their way, have a
kinematic body [follow a path](paths.md).

## Joints

A `d2::Joint` holds two bodies together. Put it on an entity of its own:

| | Holds | For |
|---|---|---|
| `Joint::hinge(a, b)` | One point; both turn around it | Doors, wheels, chains, seesaws |
| `Joint::slider(a, b)` | Moves along one way, without turning | Lifts, pistons, drawers |
| `Joint::fixed(a, b)` | Everything, as if glued | A shield on an arm |
| `Joint::distance(a, b)` | How far apart they are | A rod between two carts |
| `Joint::rope(a, b, length)` | At most this far apart | Ropes, leashes, swings |

You don't work out where it holds. When the joint starts, it takes the bodies as
they are: a hinge holds at the `d2::Transform` of its own entity, or in the
middle of the second body if it has none. So this is a cart with driven wheels:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/joints2d.rs:cart}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:joints2d}}
```

</div>
</div>

Three more words make most of the rest, on any joint:

- **`.limits(min, max)`**: how far it goes from where it started, in radians for
  a hinge (clockwise is positive), in pixels for a slider. For a rod or a rope,
  the least and most distance.
- **`.motor(speed)`**: turns it by itself, with all the force it takes; 0 is a
  brake. Change it whenever you like.
- **`.spring(stiffness, damping)`**: pulls it back to where it started. A
  stiffness of 100 swings back in about half a second; a damping of twice its
  root stops without swinging over.

A flap that opens both ways and falls shut, and a lift on a spring:

```rust
{{#include ../../examples/joints2d.rs:door}}
```

```rust
{{#include ../../examples/joints2d.rs:lift}}
```

A rope bridge is planks, each hinged to the one before it:

```rust
{{#include ../../examples/joints2d.rs:bridge}}
```

A rope between two points on the bodies has its places said with
`.anchors(on_a, on_b)`, each in its body's own space (pixels, whatever the
body's scale). `joint.ends(&ctx.world)` tells where they are now, to draw it.

- **It ends** when its entity or one of the bodies is despawned. That's how you
  cut a rope: despawn the joint.
- **Joined bodies pass through each other** unless `contacts_enabled` is on.
- **In a level file** it is a `Joint2D` with `body_a`, `body_b` and what differs
  from a hinge, like `"axes": ["Locked", "Locked", { "Limited": [-1, 1] }]`. The
  editor shows where it holds, and its limits as handles.
- **A long chain with something heavy at its end** stretches. Make the links
  heavier or the load lighter (`RigidBody::mass`), up to about ten times.
- **For less force than it takes**, or a motor on an axis of your choice:
  `.drive(d2::JointAxis::Angular, JointDrive::velocity(5.0, 100.0).max_force(f))`
  (`ponko::collision::JointDrive`).

`ctx.physics.joint_count()` counts the joints that hold.

`cargo run --release --example joints2d --features physics` has all of them.

## Rays, overlaps and pushes

`ctx.physics` answers questions about the world as of the last step, and
gives bodies a push:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/physics.rs:queries}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_queries}}
```

</div>
</div>

- `cast_ray(origin, direction, max_distance, filter)`: the closest hit,
  with the entity, point, surface normal and distance.
- `cast_ray_all(.., &mut out)`: every hit, nearest first.
- `cast_circle`, `cast_box` and `cast_capsule`: sweep a shape (a bullet
  with size, a crate, a character) and get the first thing it would touch.
- `overlap_point`, `overlap_circle`, `overlap_box` and `overlap_capsule`:
  every entity inside, into `out`.
- `closest_point(point, max_distance, filter)`: the nearest collider and
  its nearest point.
- `penetrations(shape, position, rotation, filter, &mut out)`: how deep a
  shape sinks into each collider it overlaps, and the way out.

Every query takes a `d2::QueryFilter` (C++ `ponko::filter2d`):
`.exclude(e)` looks through an entity (the one asking) and `.exclude_tree(e)`
through all that is attached to it as well (the gun in their hand); each adds
one, up to eight. `.layers(["wall"])`
sees only what is on these [layers](#collision-layers), and `.with_sensors()`
sees sensors too (they're skipped by default). Lists go into a `Vec` you keep,
so queries don't allocate. The C and C++ `cast_ray`, `entities_at` and
`entities_in_circle` take no filter and see sensors too.
- `apply_impulse(e, impulse)`: a one-off push in mass × pixels/s (multiply by
  `mass(e)` to get a speed change). `apply_impulse_at(e, impulse, point)` pushes
  at a point of the world, a kick at the edge of a crate, and so spins the body
  too (Rust only). `velocity_at(e, point)` is how fast that point moves.
  A `Velocity` written in the same tick, before or after, is added to it, so
  a body you steer still feels an explosion. False for a fixed or kinematic
  body, which nothing pushes.
- `set_gravity(g)`: change the pull for everyone.
- `pause()`, `resume()`: hold the step while the other sim systems run, for a
  pause screen ([Pausing only physics](sim-clock.md#pausing-only-physics)).

New bodies join at the next step, so a query in the tick you spawned them
won't see them yet.

### Shape casts and the nearest surface

A ray is a point moving along a line; a shape cast moves a whole circle,
box or capsule, so a crate or a character finds what it would bump into:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/physics.rs:shape_queries}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:physics_shape_queries}}
```

</div>
</div>

A character pushed into a wall (by a moving platform, or after a
teleport) gets out with `penetrations`: each entry has the collider, how
deep the shape is in (`depth`) and the direction out (`normal`), deepest
first. Moving by `normal * depth` of the first one frees the shape from
that collider:

```rust
# use ponko::prelude::*;
fn unstick(ctx: &mut Ctx, player: Entity) {
    let shape = ponko::d2::Collider::capsule(24.0, 8.0).shape;
    let Some(at) = ctx.world.get::<d2::Transform>(player).map(|t| t.position) else {
        return;
    };
    let mut pushes = Vec::new();
    let not_me = ponko::d2::QueryFilter::default().exclude(player);
    ctx.physics.penetrations(shape, at, 0.0, not_me, &mut pushes);
    if let (Some(out), Some(t)) = (pushes.first(), ctx.world.get_mut::<d2::Transform>(player)) {
        t.position += out.normal * out.depth;
    }
}
```

Polygons work as query shapes too (`penetrations` takes any `d2::Shape`).

### Query rules

The 2D and 3D queries follow the same rules:

- **Direction.** Any non-zero direction works: it is normalized, so
  distances are in world units along it. A zero or non-finite direction
  finds nothing.
- **Range.** `max_distance` may be `f32::INFINITY`; a negative or NaN one,
  or a non-finite origin or rotation, finds nothing.
- **Starting inside.** A ray that starts inside a collider hits it at
  distance 0, at the origin, with a zero normal. A shape cast that starts
  touching or overlapping a collider hits it at distance 0, with the
  contact point and the normal that pushes the shape out.
- **Order.** Lists of hits come nearest first; equal distances are ordered
  by entity id (`Entity::to_bits`, lowest first). Overlap lists come in no
  particular order. A single-hit query with two hits at exactly the same
  distance returns either one.
- **Sizes.** A radius or size below `f32::EPSILON` (or NaN) counts as that
  tiny shape.

In both, `closest_point` treats a point inside a collider as its own
nearest point (distance 0, `inside` set), and `penetrations` lists deepest
first, equal depths by entity id. Every 2D query has a 3D form with the same
name, arguments and rules (a circle in 2D is a sphere in 3D:
`cast_sphere`, `overlap_sphere`;
[3D physics](physics3d.md#rays-shape-casts-and-overlaps)).

## Determinism and cost

The same start gives the same result, tick after tick, on one machine: the
physics step runs inside the [simulation clock](sim-clock.md) with a fixed
time step. For bit-identical results across different CPUs and operating
systems (lockstep multiplayer, replays), use the `physics-determinism`
feature instead, which costs a little speed. [What it
covers](determinism.md#between-a-mac-and-a-pc).

Bodies cost only where they exist: entities without a `RigidBody` are never
looked at, so the million-entity paths stay as fast as before. Compared with
calling rapier directly, Ponko's syncing adds about 3–8%
(`cargo run --release -p ponko_bench -- physics`):

| Boxes falling into a pile, 300 ticks | Ponko | rapier alone |
|---|---|---|
| 1,000 | 35.1 ms | 32.6 ms |
| 10,000 | ~1.9 s | ~1.8 s |

### Thousands of moving bodies

The feature `physics-parallel` runs the step of 2D and 3D physics on several
threads:

```toml
ponko = { version = "0.2", features = ["physics", "physics-parallel"] }
```

The results are the same to the bit, on any number of threads and without the
feature, with [`physics-determinism`](determinism.md#between-a-mac-and-a-pc)
too (`tests/physics_threads.rs`). Collision events come in the same order, and
a [contact hook](physics3d.md#contact-modification) is
still called on the thread that steps.

It is off unless you ask for it, because handing out the work costs time of
its own, and only many bodies that move at once make up for it. Milliseconds
for a tick of boxes falling into a pile (M4 Max, 2027-01-02, while other
programs kept all 14 cores busy, so the threads had little to run on):

| Bodies | 2D | 2D, parallel | 3D | 3D, parallel |
|---|---|---|---|---|
| 100 | 0.015 | 0.027 | 0.018 | 0.024 |
| 1,000 | 0.20 | 0.22 | 0.15 | 0.12 |
| 10,000 | 7.1 | 6.5 | 2.5 | 1.8 |

On an idle machine the gain is larger: 10,000 boxes in 2D went from 6.39 to
3.25 ms ([performance](performance.md)). 3D hasn't been measured on an idle
machine yet.

Sleeping bodies cost next to nothing either way, so count the ones that move.
Measure your own game: `cargo run --release -p ponko_bench --bin bodies`, and
again with `--features rapier-parallel`, prints the table for your machine.
In web builds the step stays on the page's thread.

Try it: `cargo run --release --example physics --features physics`. Left
click drops crates, right click balls, Space blasts things away.
