# Sequences: one thing after another

> **Maturity: [tested](maturity.md).** Game: none yet. Tests:
> `tests/sequences.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not needed.

An intro, a boss with phases, a tutorial, a scene in a shop: things that happen in
order, each when the one before is over. A sequence is that list, written the way it
happens.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# struct ControlsLocked;
# fn f(ctx: &mut Ctx, hero: Entity, gate: Entity) {
let intro = Sequence::new()
    .call(|ctx| ctx.world.insert_resource(ControlsLocked))
    .wait(0.5)
    .walk_to(hero, vec2(320.0, 180.0), 80.0) // goes on when it is there
    .together(|s| {
        s.sound("gate.ogg")
            .tween(gate, Tween::move_by(vec2(0.0, -64.0)).seconds(1.5))
    })
    .until_action("confirm")
    .call(|ctx| {
        ctx.world.remove_resource::<ControlsLocked>();
    });

ctx.sequences.play("intro", &intro);
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:sequences}}
```

</div>
</div>

`Sequence` is a plain value: build it once and play it as often as you like. The
name is how you talk about it from then on.

## Steps

| Step | Goes on |
|---|---|
| `call(\|ctx\| ..)` | At once. Anything your game does: a line of text, a camera shake, the boss |
| `signal("name")` | At once. Sends a `SequenceSignal`, for sequences from a file |
| `wait(seconds)` | After that time |
| `until(\|ctx\| ..)` | When your closure says `true` |
| `until_event(\|hit: &Hit\| ..)` | When somebody sends such an event |
| `until_action("confirm")` | When the player presses the button of that [action](actions.md) |
| `tween(who, tween)` | When the [tween](tweens.md) has ended; at once for an endless one |
| `timeline(who, "intro")` | When the [timeline](timelines.md) has ended; at once for one that loops |
| `walk_to(who, place, speed)` | When it is there |
| `sound("gate.ogg")` | At once |
| `voice("line_3.ogg")` | When the sound is over |
| `together(\|s\| s.a().b())` | When both are over: they start at the same time |
| `then(sequence)` | When that one is over |
| `repeat(3, \|s\| ..)` | After three rounds; never with 0 |
| `repeat_until(\|ctx\| .., \|s\| ..)` | When the closure says `true` before a round |

A condition is asked for the first time in the tick after the step before it, so one
press of a button closes one line of a dialogue and not two.

`walk_to` moves a `Character` with its feet on the ground (in a platformer only the X
of the place counts), lets a [`NavAgent`](navigation3d.md) find its way, and moves
anything else in a straight line. What the player's own system sets as the
character's velocity doesn't matter meanwhile. If something is in the way for a
second, the walker is put at the place, so a scene can't get stuck.

To move the camera, tween what it follows: see the
[cutscene in the cookbook](cookbook/time.md#a-cutscene). A scene with cuts, captions
and many things that move at exact moments is a [timeline](timelines.md), as one of
the steps.

## By name

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
ctx.sequences.pause("intro"); // with everything it moves
ctx.sequences.resume("intro");
ctx.sequences.stop("intro"); // ends here, as it is
ctx.sequences.skip("intro"); // does the rest at once
if ctx.sequences.is_playing("intro") { /* ... */ }

for done in ctx.events.read::<SequenceDone>() {
    println!("{} is over, skipped: {}", done.name, done.skipped);
}
# }
```

**Skipping** leaves the world as if everything had played: tweens and walks jump to
their end, every `call` and `signal` runs, and waits, conditions, sounds and the
[captions](captions.md) of its `call`s are left out. So put what must be true after the scene into its steps, and one `skip` is
enough, at any moment.

In C++ the steps have the same names, and `ctx.play_sequence`,
`pause_sequence`, `resume_sequence`, `stop_sequence`, `skip_sequence` and
`is_sequence_playing` do this. The events don't reach C++: a last `call` tells you
that it is over.

Pausing the game, `ctx.hold_timers(true)` and slow motion hold or slow the sequences
too: they run in the simulation, so a replay plays them the same way,
and a [rewind](rewind.md) or a [rollback](rollback.md) puts them back at the step they were at.

## What it belongs to

- `.while_in(Screen::Playing)` stops it when the game leaves that
  [state](states.md): the intro of a level the player quit. A pause menu pushed over
  the state doesn't.
- `.belongs_to(boss)` stops it when that entity is gone.

```rust
# use ponko::prelude::*;
# #[derive(Component)] struct Health(f32);
fn fight(boss: Entity) -> Sequence {
    let weak = move |ctx: &mut Ctx| ctx.world.get::<Health>(boss).is_none_or(|h| h.0 < 50.0);
    Sequence::new()
        .repeat_until(weak, |s| s.signal("shoot").wait(1.0))
        .signal("roar")
        .repeat(0, |s| s.signal("charge").wait(0.6))
        .belongs_to(boss)
}
```

## From a file

Everything but closures is data. In a file, a step is an object with the step's name,
entities go by their `EntityName`, and a `signal` tells your code what a `call` would
have done:

```json
[
  { "wait": 0.5 },
  { "walk": { "who": "Hero", "to": [320, 180], "speed": 80 } },
  { "together": [
    { "sound": "gate.ogg" },
    { "tween": { "who": "Gate", "tween": {
      "steps": [{ "change": "position", "by": [0, -64], "seconds": 1.5 }] } } }
  ] },
  { "until_action": "confirm" },
  { "repeat": { "times": 3, "steps": [{ "signal": "knock" }, { "wait": 0.3 }] } }
]
```

`serde_json::from_str::<Sequence>(text)` reads it.

## Saves

What plays isn't part of a saved world. Loading one stops the sequences, so keep
in a component or a resource how far the player is ("second phase", "intro seen"),
and play the right one after loading.
