# Timelines: things animated by keys

> **Maturity: [experimental](maturity.md).** Game: none. Tests:
> `tests/timelines.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not covered by an image test
> of its own.

A door that swings open with a creak while its lamp comes on, a lift, a sign that
flickers, a cutscene: several things that change together, at exact moments. A
timeline is a file with a row for each of them, and playing it is one line.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, door: Entity, stage: Entity) {
ctx.world.play_timeline(door, "open"); // one of its Timelines
ctx.world.play_timeline(stage, "scenes/intro.json"); // or a file

if ctx.input.action_pressed("menu") {
    ctx.world.skip_timeline(stage, "scenes/intro.json"); // as if it had played
}
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:timelines}}
```

</div>
</div>

## A door

The editor makes these files with keys on a ruler: see
[Animations and cutscenes](new-editor.md#animations-and-cutscenes). They are plain
text, too. The file `doors/open.json`:

```json
{ "format": "ponko-timeline", "seconds": 1.2, "tracks": [
  { "part": "Hinge", "value": "rotation", "keys": [
    { "at": 0, "is": 0 }, { "at": 0.8, "is": 1.6 }] },
  { "part": "Lamp", "value": "PointLight3D.intensity", "keys": [
    { "at": 0.6, "is": 0 }, { "at": 1.2, "is": 40, "curve": "out" }] },
  { "part": "Hinge", "sounds": [{ "at": 0.1, "file": "creak.ogg", "within": 12 }] },
  { "events": [{ "at": 0.8, "name": "opened" }] }
] }
```

The door in a level or a prefab names it, and when it plays:

```json
{ "EntityName": "Door", "Timelines": [
  { "name": "open", "file": "doors/open.json", "when": "while_touched" }] }
```

| `when` | It plays |
|---|---|
| `asked` | When your game says so (the default) |
| `start` | When the entity comes into the world |
| `touched` | Each time something touches it |
| `while_touched` | Forward as something touches it, back when nothing does any more: a sliding door |
| `used` | Each time somebody [uses](cookbook/gameplay.md) it |
| `used_in_turn` | Forward when it is used, back when it is used again: a lever |

What touches is anything that walks, is pushed about or has the camera on it: a
character, a dynamic body, the `CameraTarget`. The entity needs a collider for it, as
a rule a sensor.

## Parts

A track says whom it is about with `part`: names below the entity that the timeline
plays on, `Frame/Hinge`. So one file opens every door of the game, whatever level or
[prefab](scenes.md) it came from. Without a `part` it is the entity itself, and
`/Hero` is the one with that name anywhere in the world. A part that isn't there is
named in the log, and the rest plays.

A `position`, `rotation` or `scale` of the entity itself is seen from where it
stands: a lift that goes up by 3 does so wherever you put it, and in the direction it
is turned to. Its parts move in the space of their parent, as their `Transform` in a
prefab says.

## Values

`value` is one of these, or a component and its field:

| Value | Keys are |
|---|---|
| `position`, `scale` | `[x, y]`, or `[x, y, z]` in 3D |
| `rotation` | An angle in 2D. In 3D a quaternion, or an axis as long as the angle, which can go round several times |
| `color`, `alpha` | `[r, g, b]`; a number: of a sprite, a model, a light, a text |
| `shown`, `on` | `true` or `false`: hidden, or switched off, with all below it |
| `material.roughness` | A value of the `ModelMaterial` it wears, for all that wear it |
| `Health.shield` | Any field of a component that a level file can hold, yours too |

Numbers, vectors and colours go smoothly from key to key. Anything else, a text or
a `true`, stays until the next key.

`curve` says how a value goes on from its key:

- `"smooth"`, which it is without one: through the keys without a stop, gently at the
  first and the last, and never further than they say.
- `"hold"`: not at all, until the next key.
- Any [ease](tweens.md#easing): `"linear"`, `"in_out"`, `"bounce_out"`, or four numbers.

A value that stays the same is written once, so your game can change it meanwhile.

## What else a track can have

| Track | Each has `at`, and |
|---|---|
| `sounds` | `file`, `volume`; with `within` it comes from the part and is heard that far |
| `clips` | `clip`, a clip of the part's `CharacterAnimator`, `SpriteAnimator` or 2D `Skeleton`; `once` plays it to its end |
| `events` | `name`: your game reads it as a `TimelineEvent` |
| `captions` | `text`, `seconds`, `speaker`; `always` shows it also to who has [captions](captions.md) off, for a line that nobody speaks |
| `shots` | Where the camera is: below |
| `timelines` | `play`, a timeline of the part: a scene that opens the door as everybody else does |

`"muted": true` leaves a track out, to look at the others.

```rust
# use ponko::prelude::*;
fn doors(ctx: &mut Ctx) {
    let opened = ctx.events.read::<TimelineEvent>().iter().filter(|e| e.name == "opened").count();
    for _ in 0..opened {
        println!("somebody can go in");
    }
    for done in ctx.events.read::<TimelineDone>() {
        println!("{} is over, skipped: {}", done.name, done.skipped);
    }
}
```

## The camera in a cutscene

Give your scene entities to look from: a `Transform` is enough, and a `CameraShot`
says how much they see (`fov` in 3D, in radians, or `zoom` in 2D). In 3D the camera
looks along their -Z; in 2D they are the middle of the picture.

```json
{ "shots": [
  { "at": 0, "from": "Wide" },
  { "at": 3, "from": "Close-up" },
  { "at": 5, "from": "Wide", "blend": 1.5 },
  { "at": 8, "blend": 1 }
] }
```

A shot is a cut, or takes `blend` seconds to get there. Without `from` it is the
game's own camera, so the last line hands over to the player without a jump. Your
camera rig goes on meanwhile and never notices: the shots are laid over what it does.
For a camera that travels, move the entity with a track of its own.

A cutscene can be skipped at any moment. `skip_timeline` brings the world to where the
end would have: values are at their last key, clips and other timelines are played to
their end, and events are sent, so the door is shut and the game saved. Only sounds
and captions are left out, and events with `"only_when_seen": true`.

What waits for the player or asks the game something is a [sequence](sequences.md),
which plays timelines as steps: `.timeline(stage, "intro").until_action("confirm")`.

## While it plays

- `play_timeline` again starts it anew. `play_timeline_backwards` plays it from its
  end, and turns one round that is on its way.
- `set_timeline_speed` (0 holds it), `seek_timeline`, `timeline_time`,
  `is_timeline_playing`, `stop_timeline`.
- `"loop": true` in the file starts it again at its end.
- If two change the same value of the same part, the one played last has it.

Timelines run in the simulation before the physics, as [tweens](tweens.md) do: they
stop in a pause, are slow in slow motion, and are the same in a replay. On an
entity with `RealTime` they go on in a pause. What plays is part of a saved game, which
goes on in the middle.

A changed file is read again while the game runs. In C++ the events don't arrive:
ask `is_timeline_playing`, or let a [sequence](sequences.md) wait for it.

## When to take something else

| For | Take |
|---|---|
| One thing on its way to a value the game knows | A [tween](tweens.md) |
| Steps that wait for each other or for the player | A [sequence](sequences.md) |
| A character's walk and jump | Clips and their [graph](3d-animation.md) |
| Something that goes along a line for ever | A [path](paths.md) |
