# Tweens: things on their way

> **Maturity: [tested](maturity.md).** Game: none of the reference games; the
> 2D template uses it. Tests: `tests/tweens.rs`. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> covered by an image test of its own.

A tween takes something from where it is to where you want it, over a time: a
coin pops and fades, a door slides open, a lamp comes on. One call starts it, and
the engine does the rest.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, coin: Entity, platform: Entity, lamp: Entity) {
// A pop and a fade, then gone.
let pop = Tween::scale(1.4).seconds(0.08).ease(Ease::BACK_OUT);
ctx.world.tween(coin, pop.then(Tween::alpha(0.0).seconds(0.15)).then_despawn());

// Up and down for ever.
let up = Tween::move_by(vec2(0.0, -80.0)).seconds(2.0).ease(Ease::IN_OUT);
ctx.world.tween(platform, up.there_and_back().repeat());

// Any number of any component.
ctx.world.tween(lamp, Tween::field("PointLight.intensity", 5.0).seconds(0.5));
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:tweens}}
```

</div>
</div>

## What can be tweened

| Tween | Changes |
|---|---|
| `move_to(place)`, `move_by(way)` | The position: `vec2` in 2D, `vec3` in 3D |
| `rotate_to(rotation)`, `rotate_by(turn)` | An angle in 2D. In 3D a `Quat`, an angle about the up axis (a door), or an axis as long as the angle |
| `scale(size)` | The scale: a number, or a vector |
| `color(tint)`, `alpha(a)` | The colour, and how see-through it is, of a sprite, a model, a light, a text in the world, a tile map, a 2D skeleton, a 3D line or decal |
| `field("Health.shield", to)` | Any number, vector or colour of a component a scene file can hold, yours too |
| `material("roughness", to)` | A value of the `ModelMaterial` a model wears, for all that wear it |
| `value(from, to, \|c: &mut Lamp, v\| ..)` | Whatever your closure sets in a component |
| `run(from, to, \|ctx, entity, v\| ..)` | Whatever your closure does: a resource, a volume |
| `wait(seconds)` | Nothing: a gap |

Something [attached](attachments.md) to something else moves and turns in its
parent's space.

A tween starts from where the value is. `.from(value)` starts it somewhere else,
at once, also when its turn comes later: a sprite that will fade in is unseen until
then.

## In a row, together, again

- `a.then(b)` starts `b` when `a` has ended, `a.with(b)` starts them together, and
  `a.at(0.5, b)` starts `b` half a second in.
- `seconds`, `ease` and `from` are about the one added last. A tween takes a quarter
  of a second and slows down as it arrives, unless you say otherwise.
- `.repeat()` plays it for ever, `.times(3)` three times, each from where the first
  one began. `.there_and_back()` plays it forward and then backward.
- `.then_despawn()` takes the entity away at the end, with what is attached to it.

A second tween of the same thing **takes over from where it is**, without a jump: a
door told to close half way through opening turns round there. What else the first one
was doing goes on.

`ctx.world.stop_tweens(e)` stops all of an entity's tweens where they are, and
`stop_tween(e, "sway")` the one with that name.

## When it's done

`.on_end(|ctx, entity| ..)` runs your code at the end. Or give the tween a name and
read the event, which also works in a loaded game:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, door: Entity) {
let open = Tween::move_by(vec3(0.0, 2.5, 0.0)).seconds(1.2).ease(Ease::IN_OUT);
ctx.world.tween(door, open.named("open"));
# }
fn doors(ctx: &mut Ctx) {
    let ended = ctx.events.read::<TweenDone>().iter().filter(|t| t.name == "open").count();
    if ended > 0 {
        println!("{ended} doors are open");
    }
}
```

For several things that change together, a door with its lamp and its creak, make a
[timeline](timelines.md); for steps that wait for each other, a
[sequence](sequences.md).

## Easing

`Ease` says how something speeds up and slows down on its way. The same curves work
for [menus](ui-animation.md) and in files.

| | Starts gently | Ends gently | Both |
|---|---|---|---|
| Plain | `IN` | `OUT` (the default) | `IN_OUT` |
| Stronger | `CUBIC_IN` | `CUBIC_OUT` | `CUBIC_IN_OUT` |
| Strongest | `EXPO_IN` | `EXPO_OUT` | `EXPO_IN_OUT` |
| Goes a little too far | `BACK_IN` | `BACK_OUT` | `BACK_IN_OUT` |
| On a spring | `ELASTIC_IN` | `ELASTIC_OUT` | `ELASTIC_IN_OUT` |
| Hops like a ball | `BOUNCE_IN` | `BOUNCE_OUT` | `BOUNCE_IN_OUT` |

`LINEAR` keeps one speed, and `Ease::bezier(x1, y1, x2, y2)` is a curve of your own,
with the numbers of CSS's `cubic-bezier`. `Ease::OUT.at(0.5)` is the curve itself, for
your own code.

## Pauses, saves and replays

Tweens follow [the game's clock](sim-clock.md#what-a-pause-stops): they stop in a
pause and are slow in slow motion. On an entity with `RealTime` they go on, for what
moves in a pause menu. `ctx.hold_timers(true)` holds them with the timers.

They run in the simulation, just before the physics, so a replay gives the same
positions, and frames draw them smoothly in between. A platform needs a kinematic
[body](physics.md) to carry what stands on it; don't tween the position of a dynamic
one, which physics moves.

What plays is in the entity's `Tweens` component, so a saved game goes on half way,
and a [prefab or a level](tiles.md) can have something that sways by itself:

```json
{ "Transform2D": { "position": [40, 10] },
  "Tweens": { "playing": [{ "tween": {
    "steps": [{ "change": "rotation", "from": -0.2, "to": 0.2, "seconds": 1.5, "ease": "in_out" }],
    "there_and_back": true, "times": 0 } }] } }
```

`change` is `position`, `rotation`, `scale`, `color`, `alpha`, `wait`,
`{ "field": "PointLight.intensity" }` or `{ "material": "roughness" }`, `to` is where
it goes and `by` how far, and `at` when it starts. An `ease` is a name in small
letters or four numbers.

Closures (`value`, `run`, `on_end`) can't be saved: a loaded game goes on without
them.
