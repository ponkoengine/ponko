# Rewind: going back in time

> **Maturity: [experimental](maturity.md).** Game: none yet. Tests:
> `tests/rewind.rs`. Platforms: macOS, headless and drawn without a window.
> Graphics: Metal. Missing: a game that uses it; runs on Windows, Linux and in
> browsers.

A bug that shows for one tick is hard to catch: by the time you press pause it
is over. Ponko can keep the last seconds of the whole game and go back to any
tick of them. A game can give the same to its player: a racing game that takes
back a crash, a platformer in which time runs backwards while a key is held.

| You want | Use |
|---|---|
| to see what just happened | the slider in [the editor and the inspector](#while-debugging) |
| time to run backwards in your game | [`ctx.rewind.back(2)`](#in-a-game) in every tick |
| a jump back to a checkpoint | [`ctx.rewind.to(tick)`](#in-a-game) |
| an agent to look for a bug | the MCP tool [`rewind`](agents.md) |

## While debugging

![The editor while a game is played: beside the pause button is a slider, dragged back by four seconds](images/rewind.jpg)

Press Play in [the editor](new-editor.md#playing) and a slider stands beside
the pause button. Drag it to the left and the game goes back, up to ten
seconds. It stands still while you hold the handle; let go and it runs on from
there. Pause first to look around in the past: **One Step Back** (Shift+F10)
and **One Step** (F10) then go tick by tick.

[The inspector](inspector.md) has the same slider at its top, for a game that
runs without the editor. It keeps the seconds while it is open; the checkbox
beside the slider turns that off.

## In a game

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
#[derive(Resource, Clone)] // goes back too
struct Score(u32);

fn time_power(ctx: &mut Ctx) {
    if ctx.input.key_down(Key::R) {
        ctx.rewind.back(2); // twice as fast as it went
    }
}

# let game =
Game::new("Undo that", 800, 600)
    .setup(|ctx| {
        ctx.rewind.keep_seconds(10.0);
        ctx.world.insert_resource(Score(0));
    })
    .sim_system(time_power)
#   ;
# game.run_headless(2);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:rewind}}
```

</div>
</div>

`back(2)` in a simulation system: when the tick is over, the game is what it
was two ticks before the tick began. Called in every tick while the key is
held, time runs backwards at twice the speed. At the oldest tick it stands
still. When the key goes up, play goes on from there.

`to(tick)` goes to the state before a tick, for a checkpoint
(`ctx.time.sim_tick()` when the player reached it) or a try again after a
crash. `ctx.rewind.ticks()` says from which tick to which it can go.

Asked in a frame system, both happen at the start of the next frame, also
while the game is paused. A paused game goes forwards again with `to`, until a
tick runs: from then on the future is another one.

Nothing is played again on the way: a state is put back as it was. So a tick
never sends a message, saves a file or starts a sound twice because of it.
Sounds and toasts that simulation systems start while time runs backwards are
left out. For effects of your own (a controller that rumbles) ask
`ctx.rewind.is_rewinding()`.

## What goes back

- **The world**: entities with their ids, components, parents and children.
- **The physics**, 2D and 3D, with every speed and contact.
- **The tick**, and with it timers, [states](states.md) and `ctx.random()`.
- **Events** that simulation systems hadn't read yet.
- **[Sequences](sequences.md)**, at the step they were at. A voice line that
  hadn't begun then is cut off.
- **Resources that derive `Resource` and `Clone`**, and those that you name
  with `World::snapshot_resource`, as for
  [rollback](rollback.md#rolling-back-a-whole-game).
  `#[resource(no_snapshot)]` says that one stays as it is.

With the same input the game then runs on to exactly the same world: that is
what `tests/rewind.rs` compares, tick by tick.

These stay as they are:

- **Other resources.** Most should: textures and sounds don't change with
  time. A score that you forgot does, so `ctx.rewind.left_out()` lists them;
  the hint of the slider shows the list, and the log has it once.
- **What frames keep for themselves:** the camera (one that follows somebody
  goes back with them), the UI, that of [panels in the 3D
  world](ui.md#ui-on-surfaces-in-the-world) too, a sound that is playing, and variables of your
  own closures. A frame system that asks for `Changed<T>` is shown every `T`
  after going back. `Added<T>` is only what is really new, so that nothing is
  greeted twice.
- **Files and saves.**

Every component must be `Clone`, which `#[derive(Component)]` notices. If one
isn't, nothing is kept, and `ctx.rewind.problem()` and the slider's tooltip
name it. In C++ that is a component with a destructor. The engine's own
components can all be copied. In a [lockstep](lockstep.md),
[replicated](replication.md) or [rollback](rollback.md) session it is off,
because the others can't go back.

## What it costs

The world and the physics are copied before every tick. Measured on an Apple
M4 Max in a release build, with `cargo run --release -p ponko_bench -- rewind`:

| Game | Each tick | Memory for a tick | Ten seconds |
|---|---:|---:|---:|
| 60 things with a sprite | 0.004 ms | 8 KB | 5 MB |
| 10,000 things with a sprite | 0.03 ms | 1.2 MB | 700 MB |
| 60 boxes with 3D physics | 0.03 ms | 0.2 MB | 122 MB |
| 2,000 boxes with 3D physics | 1.3 ms | 9.9 MB | 5.9 GB |

It never takes more than 256 MB, or what you set with
`ctx.rewind.memory_limit(bytes)`. When that is full, ticks from longer ago are
kept further and further apart, and going back lands on the one before. The
last second stays the finest. `back` keeps its speed: time then runs back in
larger steps, not faster.

Off, which is the default, it costs nothing.
