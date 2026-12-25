# Time and timers

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_time.rs` runs every recipe. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved.

Cooldowns, fuses, repeating work, easing, a clock for the day and slow motion. Every one of them counts simulation time, not wall-clock time, so they behave the same on a slow machine, in a replay and in a test.

## Which timer for what

| You want | Use | Ask it |
|---|---|---|
| "Only four shots a second", "no hit for a second", stunned for a while | `Cooldown::new(0.25)` | `try_use(&ctx.time)`, `ready`, `left`, `fraction` (for a bar) |
| "Every two seconds" | `Repeat::new(2.0)` | `due(&ctx.time)`: how many times since the last call |
| "Was true a moment ago" (jumping just after the ledge) | `Recent` | `set(&ctx.time, on_floor)`, `within(&ctx.time, 0.1)` |
| "Gone after two seconds" | `Lifetime::seconds(2.0)`, a component | nothing: the engine despawns it, and `.fade(0.3)` fades its sprite out first |

The first three are plain values: fields of your own components. Nothing has to be counted down, so nothing can be forgotten: they hold the time at which something happens and compare it with the clock you pass. All of them come in with the prelude.

They stop in a pause, by `ctx.time.pause()` or a [state that pauses](../states.md#a-stack-pause-over-play), and stretch in slow motion. In a state of the game under which the simulation goes on, such as a shop between two waves, hold them if they should wait:

```rust
# #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
# enum Screen { Wave, Shop }
Game::new("Waves", 800, 600)
    .state(Screen::Wave)
    .on_enter(Screen::Shop, |ctx| ctx.hold_timers(true))
    .on_exit(Screen::Shop, |ctx| ctx.hold_timers(false));
```

A [world save](../storage.md) has the clock in it, so a cooldown goes on where it was. In a save file of your own, write `left` and not the cooldown.

### While nobody asks

They hold times, so the clock runs on for them while their entity is [disabled](../hierarchy.md#hidden-and-disabled) or their system doesn't run (a system of one state, while the player is in the shop):

| | After a minute's rest |
|---|---|
| `Cooldown` | is ready, as one wants |
| `Repeat` | comes once at most and goes on in its rhythm: what it missed isn't made up for. After slow ticks, and in a system that runs only every few ticks, it still loses none |
| `Recent` | was true long ago, so `within` says no |
| `Lifetime` | doesn't take a disabled entity away. If its time ran out meanwhile, the entity goes at the end of the first tick after it is enabled. The engine counts it in every state |

To let all of them stand still instead, `ctx.hold_timers(true)` when the rest begins.

In C and C++ a lifetime is `PonkoLifetime` (`ponko::lifetime_seconds(2)`), and `ctx.hold_timers(true)` holds it. The other three are one comparison with `ctx.sim_time()` there, as the recipes show.

## A fuse that goes off

A component holds the timer. When it is due the fuse sends an event and removes itself, so one explosion is exactly one event.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_time.rs:fuse}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:fuse}}
```

</div>
</div>

## Do something every few seconds

Spawn on a timer. `due` says how many times it is time, so a slow tick loses nothing. `Repeat::new(2.0).after(0.0)` starts at once. For a plain "every N ticks", give the system a period instead (the C++ half does).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_time.rs:repeat}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:repeat}}
```

</div>
</div>

## Slide something with easing

One line starts it, and the engine moves it on. [Tweens](../tweens.md) also turn, scale, tint and fade things, move any number of yours, repeat, and say when they are done.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_time.rs:tween}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:tween}}
```

</div>
</div>

## A cutscene

A [sequence](../sequences.md) is a scene, step by step: the hero walks to the gate, the camera moves over, the gate opens with a sound, a line of text waits for a key. What the camera looks at is an entity of its own, so a tween can lead it. `skip` does the rest of the steps at once, so the gate is open and the controls are back whenever the player presses Escape. With cuts between cameras, captions and things that move at exact moments, make the scene a [timeline](../timelines.md).

```rust
{{#include ../../../tests/cookbook_time.rs:cutscene}}
```

## A day and a night

A cosine of the simulation clock gives the amount of light, 0 at midnight and 1 at noon; the world's tint is a mix of night blue and white. Because it reads the simulation clock, the time of day is the same in a replay.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_time.rs:day_night}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:day_night}}
```

</div>
</div>

## A villager with a timetable

Ida keeps the inn, sits on the bench in the afternoon and sleeps upstairs. The timetable only says where she is from which hour on; the `d2::NavAgent` finds the way there, through the [doors](../pathfinding.md#doors-ladders-and-ferries) between the rooms. When the game starts, after a load, or after a night that was slept through with `clock.skip_to(6.0)`, she is simply where she should be by then.

```rust
{{#include ../../../tests/cookbook_time.rs:timetable}}
```

- **More people.** Everybody has a `Timetable`; agents who go to the same place share the search for the way. The lists fit well in a [data file](../tables.md).
- **Closed at night.** `open = false` on the `NavLink` locks the inn, and who is outside goes as near as they can: `agent.status()` is `AsNearAsPossible`.
- **What she does there.** Once `agent.status()` is `Arrived`, play the animation of the place. `agent.velocity()` is for walking.

## Slow motion

Hold a key and the simulation runs at a quarter speed. Each tick is as long as ever, only fewer of them run each second, so the game plays out exactly as it would at full speed, later. Animations and particles slow down with it ([what follows the clock](../sim-clock.md#what-a-pause-stops)).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_time.rs:slow_motion}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:slow_motion}}
```

</div>
</div>
