# Game states: menus, loading, playing, paused

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS) (title, play, pause and end screens).
> Tests: `tests/states.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not involved.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release (#500, #528); the level is tested until it lands (#474).

Most games have screens: a title, a loading screen, the game itself, a
pause menu over it, a results screen. Ponko keeps that in a **state
machine**: an `enum` the game defines, the work to do when a state starts
and ends, and systems that only run in some states.

<div class="lang-pair">
<div>

```rust
# use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen { Title, Playing, Paused }

#[derive(Default)]
struct Score { ticks: u32 }

fn play(ctx: &mut Ctx) {
    ctx.world.resource_mut::<Score>().ticks += 1;
}

// The menus ask for changes; they apply at the end of the tick.
fn menus(ctx: &mut Ctx) {
    match ctx.time.sim_tick() {
        0 => ctx.set_state(Screen::Playing),
        5 => ctx.push_state(Screen::Paused),
        8 => ctx.pop_state::<Screen>(),
        _ => {}
    }
}

let world = Game::new("States", 800, 600)
    .state(Screen::Title)
    .on_enter(Screen::Playing, |ctx: &mut Ctx| ctx.world.insert_resource(Score::default()))
    // Runs only while playing, not under the pause menu.
    .add(Phase::AfterPhysics, play.run_if(in_state(Screen::Playing)))
    .sim_system(menus)
    .run_headless(10);
// Playing on ticks 1-5 and 9: six ticks of play.
assert_eq!(world.resource::<Score>().ticks, 6);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:states}}
```

</div>
</div>

The state type is any `Clone + PartialEq + Debug` type that serde can save
(derive `Serialize, Deserialize`): an `enum` of plain names is the usual
choice, and variants may carry data (`Result(Outcome)`). A game can have
several state machines of different types (the screen, the music, a
tutorial's step).

## Asking for a change

`ctx.set_state(s)`, `ctx.push_state(s)` and `ctx.pop_state::<S>()` (or the
same methods on the `State<S>` resource) **ask** for a change. Nothing
changes right away:

- The state **only changes between simulation ticks**. A change asked
  for during a tick applies at its end, after `Phase::SimLast`: a change
  asked for in tick 10 is what all of tick 11 sees, everywhere, and the
  frame drawn after tick 10 already shows it. Two systems of the engine's
  per state type do this, the first and the last of every tick
  (`apply_state<S>` in plans and timings).
- A change asked for **between ticks** (in setup, or by a frame system:
  menus drawn with the UI) applies at the start of the next tick, before
  `Phase::Input`, so that tick runs in the new state from its start.
- The **last request wins**: asking for `Playing` and then for `Title` in
  one tick goes to `Title`.
- While the **simulation is paused** no tick runs. A change asked for then
  applies in the same frame, before the frame systems.
- `ctx.state::<S>()` reads the current state; `State<S>::next()` shows the
  change waiting to apply.

## On enter and on exit

`Game::on_enter(state, work)` and `Game::on_exit(state, work)` run `&mut
Ctx` functions when a state starts and ends: spawn the level when
`Playing` starts, save the run when it ends. They run at the change, in
registration order, with their commands applied after each one. What a
state spawned needs no on-exit work: [it goes with the
state](#what-belongs-to-a-state). Inside on-exit work the state is still the old one; inside on-enter
work it is the new one.

- The first state's on-enter work runs at the start of the first tick.
- **Every set is a change.** Setting the state it is in, the same value,
  leaves it and enters it again: a restart (a "play again" button sets
  `Playing` while playing). So on-enter and on-exit work runs exactly once
  per change, and a state value doesn't change while its state lasts.
- A change asked for inside on-enter work waits for the next change
  point: a `Loading` state with nothing to load, entered at the start of
  a tick, moves on at that tick's end.
  `Game::loading_state` makes a loading state that loads an [asset
  group](loading.md) and moves on once it is ready.

## What belongs to a state

A menu, a level, the enemies in it and the bullets they fired should all be
gone when their state is. Put `DespawnOnExit(state)` on an entity, and it is
despawned when the game leaves that state. `ctx.on_exit(state, work)` ends
what isn't an entity, said right where it was started:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/states.rs:belongs}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:states_belong}}
```

</div>
</div>

An entity takes everything that came with it: its [children](hierarchy.md)
and theirs, and if it is the root of a [level](tiles.md), a
[prefab](scenes.md) or a [glTF scene](3d-models.md#gltf-extensions-lights-and-cameras), all of that, with the levels
and prefabs inside. So mark the root only.

| What | How it ends with its state |
|---|---|
| Entities, with their bodies, joints, lights and positional sounds | `DespawnOnExit(state)` |
| A level, a prefab, a glTF scene | `DespawnOnExit(state)` on its root |
| A sound played with `ctx.audio`, music | `ctx.on_exit(state, move \|ctx\| ctx.audio.stop(rain))`, `ctx.audio.stop_music(..)` |
| A UI screen | [`state_screen`](#a-screen-for-a-state) |
| Other UI nodes | `ctx.on_exit(state, move \|ctx\| { ctx.ui.remove(node); })` |
| The textures, sounds and models of a level | [`free_group`](loading.md#freeing-a-level) |
| Cooldowns and timers | they are values in components: they go with their entity |

It all happens after the state's `on_exit` work, which still finds
everything in place, and before the next state's `on_enter`:

- **Push and pop.** A state pushed over another doesn't leave it, so the
  level stays under the pause menu. A pop takes what belongs to the menu; a
  set takes what belongs to every state on the stack.
- **A restart** (setting the state it is in) takes what the last round left,
  before `on_enter` starts the new one.
- **Levels one after the other.** A state that carries data is one state per
  value: `Playing { level: 1 }` is left for `Playing { level: 2 }`. For a
  level inside a level (a house on the map), push a state for it, or make it
  a child of the outer level.
- **Saves** hold the mark with its entity, so it works on after a load.
  `ctx.on_exit` work isn't saved, but it still runs when loading a save takes
  the game to another state: the rain doesn't go on over the title screen.

## A stack: pause over play

`push_state(Paused)` enters `Paused` **over** `Playing` without leaving
it: no on-exit for `Playing`. `pop_state` leaves `Paused` (its on-exit
runs) and goes back to `Playing`, which is not entered again. `set_state`
leaves every state on the stack, top first, then enters the new one: from
the pause menu, `set_state(Title)` leaves `Paused`, then `Playing`. A pop
with nothing below is dropped.

`State<S>::below()` lists the states under the current one.

What should stand still under a menu is one line, `pause_in`:

<div class="lang-pair">
<div>

```rust
# use serde::{Deserialize, Serialize};
# #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
# enum Screen { Playing, Paused, Lost }
let game = Game::new("Pause", 800, 600)
    .state(Screen::Playing)
    .pause_in(Screen::Paused)
    .pause_in(Screen::Lost);
# let _ = game;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:pause_in}}
```

</div>
</div>

As long as one of these states is on the stack, the game's clock is paused, as with
`ctx.time.pause()`: simulation systems, physics, timers, animations, particles and the
world's sounds wait, and [everything of the player's side goes on](sim-clock.md#what-a-pause-stops).
The key that pauses is read in a frame system (`.system`), for no simulation system runs
under the menu. In a network session the others play on, so the clock does too.

A [saved world](storage.md#save-slots) holds the whole stack: saved from the pause menu, it
comes back with the menu open and the clock paused. To load into the running game, set the
state after it:

```rust
# use serde::{Deserialize, Serialize};
# #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
# enum Screen { Title, Playing, Paused }
fn load(ctx: &mut Ctx, slot: &str) -> Result<(), Error> {
    ctx.load_world(slot)?;
    ctx.set_state(Screen::Playing);
    Ok(())
}
```

## A title, and Play in the editor

**Play** in the [editor](new-editor.md#playing) starts the game with the level that is open
there. A game that begins with a title says which state it is in when a level is played, and
Play goes past the title, straight to that level:

<div class="lang-pair">
<div>

```rust,no_run
# extern crate ponko;
# use ponko::prelude::*;
# use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen { Title, Playing }

struct Run { level: String }

fn begin(ctx: &mut Ctx) {
    let level = ctx.world.resource::<Run>().level.clone();
    ctx.load_scene(&level).expect("a level");
}
# fn main() {

Game::from_project(ponko::project!("../../assets/coin_dash/project.json"))
    .state(Screen::Title)
    .play_from(Screen::Playing)
    .on_enter(Screen::Playing, begin)
    .setup(|ctx| {
        // What "Try again" loads: the open level, or the first one for a player.
        let level = ctx.level_to_play().unwrap_or("levels/one.json".into());
        ctx.world.insert_resource(Run { level });
    })
    .run();
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:play_from}}
```

</div>
</div>

A game for players never hears of it: `level_to_play` is `None`, and it begins with the title.
**Play from the Beginning**, in the menu beside Play, does that in the editor. Whatever a
game loads until its first tick is over, `load_scene` loads the open level instead, so a game
that doesn't remember its level needs `play_from` alone.

## A screen for a state

A pause menu, an options page or a game over screen is up exactly while
its state lasts. `Game::state_screen(state, mode, build)` ties the two
together: each time the game enters `state`, `build` makes the screen's
[UI tree](ui.md) and returns its root, which is pushed in `mode`; each time
the game leaves `state`, the screen is taken down and its nodes removed.

Closing the screen leaves the state too. Escape (or a gamepad's East
button) closes it, and so does a button marked `closes_screen()`, which
sends its `Clicked` and then pops its screen as Escape would. A state that
was pushed over another one is popped; a state that was set has nothing to
go back to, so its screen comes straight back up. A state pushed over
`state` leaves the screen up below its own.

<div class="lang-pair">
<div>

```rust
# use serde::{Deserialize, Serialize};
use ponko::ui::ScreenMode;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen { Playing, Paused }

let game = Game::new("Pause", 800, 600)
    .state(Screen::Playing)
    .state_screen(Screen::Paused, ScreenMode::Modal, |ctx| {
        let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 160.0)).id();
        // Like Escape: closes the menu, which pops Paused.
        ctx.ui.button(menu, "Resume").focused().closes_screen();
        menu
    });
# let _ = game;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:state_screen}}
```

</div>
</div>

A save works with this by itself. After a load the screens are those of the
state that was saved, in its order, so "Continue" on a title screen only loads:

```rust
# use serde::{Deserialize, Serialize};
# use ponko::ui::ScreenMode;
# #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
# enum Screen { Title, Playing }
fn title(ctx: &mut Ctx) -> UiId {
    let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 160.0)).id();
    ctx.ui.button(menu, "Continue").name("title.continue").focused();
    menu
}

fn buttons(ctx: &mut Ctx) {
    let button = ctx.ui.find("title.continue");
    if button.is_some_and(|button| ctx.ui.clicked(button))
        && let Err(e) = ctx.load_world("run")
    {
        println!("no run to continue: {e}");
    }
}

let game = Game::new("Continue", 800, 600)
    .state(Screen::Title)
    .state_screen(Screen::Title, ScreenMode::Modal, title)
    .system(buttons);
# let _ = game;
```

The run was saved while `Playing`, so the title goes and the game's screens
come. A save made in a pause menu loads into the pause menu.

C: `ponko_game_state_screen` takes a `PonkoUiBuildFn` that adds a detached
root and returns its id, and `ponko_ctx_ui_set_closes_screen` marks the
button. The cookbook's [pause menu](cookbook/menus.md#a-pause-menu) is
built this way.

## A fade or a wipe between states

`set_state_with` covers the screen, changes the state while nothing can be
seen, and shows the screen again: a level change with a fade in one line.

<div class="lang-pair">
<div>

```rust
# use serde::{Deserialize, Serialize};
# #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
# enum Screen { Title, Playing }
fn title(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Enter) {
        ctx.set_state_with(Screen::Playing, ScreenWipe::fade(0.4));
    }
}

// The other side of a door: no state changes, only the place.
fn through_door(ctx: &mut Ctx, player: Entity) {
    ctx.wipe(ScreenWipe::circle(0.4).centered_on(player), move |ctx| {
        if let Some(t) = ctx.world.get_mut::<d2::Transform>(player) {
            t.position = vec2(2000.0, 80.0);
        }
    });
}
# Game::new("t", 1, 1).state(Screen::Title).add(Phase::AfterPhysics, title.run_if(in_state(Screen::Title))).run_headless(1);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:screen_wipe}}
```

</div>
</div>

The number is the seconds it takes to close, and to open again.

- **Looks:** `ScreenWipe::fade`, `circle` (closes around an entity with
  `centered_on`), `side` (an edge that moves across the window) and `image`,
  which covers the window in the order of a picture's brightness, dark parts
  first: any pattern you can paint in gray. `.color(..)` and `.softness(..)`
  change them. With [reduced motion](ui-animation.md) all are plain fades.
- **It is drawn over everything**, the UI too, in 2D, 3D and split screen.
- **The old state goes on** until everything is covered, without input:
  from the call until the screen opens again nothing is pressed or held, and
  `ctx.wipe_covers()` is true, for what shouldn't go on either. What the
  player holds as it opens is held again, without a new press.
- **A [loading state](loading.md)** entered under cover stays covered
  until everything has loaded, so the level is the first thing seen. To show
  a loading screen, go there with `set_state` instead.
- **Another call meanwhile** replaces the state asked for; a screen that was
  opening closes again from where it is.
- `ctx.center_wipe(player)` in the new level's setup opens the circle around
  the player there.
- **In tests** without frames the state changes at once; with
  `headless_frames(true)` it takes as long as in the game. The time is counted
  in ticks, so a replay changes level on the same tick. In a game with
  rollback the change is at once too, and only the opening is seen.

It is not a cross-fade: the old picture isn't kept while the new one comes in.

## When the player is away

The player switches to another window, the controller's battery is empty, the Steam
overlay opens, the phone rings: the game should pause by itself. One line does it, on
every platform:

```rust
# use serde::{Deserialize, Serialize};
# #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
# enum Screen { Title, Playing, Paused }
Game::new("Crab Quest", 1280, 720)
    .state(Screen::Title)
    .pause_when_away(PauseWhenAway::default().state(Screen::Playing, Screen::Paused));
```

That opens the game's own pause screen, and only from `Playing`: a menu stays a menu,
and a game the player paused stays paused. Without `.state(..)` it pauses the
simulation, and goes on when the player is back and presses any key.

| | |
|---|---|
| `.ignore_focus()` | goes on playing without the focus; the other reasons still count |
| `.hold_music()` | holds the music too |
| `.go_on_by_itself()` | goes on when the player is back, without a key |
| `.also_online()` | pauses in a network session too, where it otherwise doesn't |

Only the controller that was used last, or that belongs to a player, counts: a second
one on the shelf doesn't matter. The pause screen can say what happened:

```rust
# fn f(ctx: &mut Ctx) {
if let Some(PlayerAway::Controller(_)) = ctx.paused_because() {
    ctx.gfx.draw_text("Controller disconnected", vec2(40.0, 40.0), 24.0, Color::WHITE);
}
# }
```

`PlayerAway` is also an event, sent when it happens.

It does nothing in headless runs, scenarios and benchmarks, and while a tool drives
the game. To keep the game running beside your code editor, start it with
`PONKO_KEEP_RUNNING=1`. For the Steam overlay the game calls `update()` once a frame,
as in [Steam](steam.md#the-overlay). In C++ it is `game::pause_when_away` and
`ctx::paused_because`.

## Timed states

A death animation, a splash screen: states that last a while and then move
on. Don't keep the timer in the state value
(`Dying { t }`, set again every tick): every set is a change, so that
would leave and enter the state every tick. The state counts its own
time: `State<S>::ticks()` is the number of ticks run with the current
state on top, this one included, and `ctx.seconds_in_state::<S>()` is
that times the fixed step. Every change resets it; a state pushed over it
(a pause) stops its count, which goes on after the pop.

```rust
# use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen { Playing, Dying, Ready { level: usize } }
const DEATH_DELAY: f32 = 0.8;

fn rules(ctx: &mut Ctx) {
    match *ctx.state::<Screen>() {
        Screen::Dying if ctx.seconds_in_state::<Screen>() >= DEATH_DELAY => {
            ctx.set_state(Screen::Playing);
        }
        // Data fixed for the whole state may be part of its value.
        Screen::Ready { level } if ctx.seconds_in_state::<Screen>() >= 2.0 => {
            let _ = level; // "Level 3" was on the screen
            ctx.set_state(Screen::Playing);
        }
        _ => {}
    }
}
# Game::new("t", 1, 1).state(Screen::Dying).sim_system(rules).run_headless(60);
```

Data that changes while a state lasts (a score, a wave counter) belongs in
a resource or on entities; data fixed for the whole state (which level
comes next) may be part of its value. The Ember Hop example works this way:
its `Dying` screen reads `seconds_in_state`.

## Run conditions

`.run_if(condition)` runs a system only when the condition holds, checked
right before it would run. Calling it again adds another condition; the
system runs when all hold.

```rust
# use serde::{Deserialize, Serialize};
# #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
# enum Screen { Title, Playing, Paused }
# fn movement(_: &mut Ctx) {} fn draw_level(_: &mut Ctx) {} fn title_music(_: &mut Ctx) {}
# fn cheats(_: &mut Ctx) {}
let game = Game::new("Conditions", 800, 600)
    .state(Screen::Title)
    // Only while the state is Playing (not while Paused is pushed over it).
    .add(Phase::AfterPhysics, movement.run_if(in_state(Screen::Playing)))
    // While Playing is the state or under the one on top: draw under the menu.
    .add(Phase::Draw, draw_level.run_if(in_stack(Screen::Playing)))
    // `not` and `or` combine conditions.
    .system(title_music.run_if(in_state(Screen::Playing).not()))
    // A closure may read anything in `ctx`.
    .system(cheats.run_if(|ctx: &Ctx| ctx.input.key_down(Key::F1)));
# let _ = game;
```

- **`in_state` and `in_stack`** only read the `State<S>` resource. They add
  a read of it to the system's declared access, so with
  [parallel systems](parallel-systems.md) the scheduler orders the system
  after any system that writes the state, and view systems with one still
  share batches: the state only changes between ticks, so the answer is
  the same anywhere in a tick.
- **A closure** (`|ctx: &Ctx| -> bool`, or `Condition::new`) may read
  anything, so a view system with one runs alone, a stage of its own; the
  schedule plan says why ("has a run condition that takes `&Ctx`").
- A system that a condition **skips** runs nothing. Its `Added` and
  `Changed` filters show everything since it last ran, so a system that
  resumes after a pause sees what happened meanwhile. (Removal logs of
  tracked components keep what such a system hasn't seen yet, as for a
  paused game.)
- The parallel scheduler on or off gives the same world, down to the
  change ticks, with conditions too.
- **Free when unused:** a system without a condition checks an empty list.
  The `schedule-off/` and `conditions/` benchmarks (`crates/ponko_bench/SCHEDULE.md`)
  show no difference above the noise.

A view system reads the state like any resource it declares:
`sys.world.resource::<State<Screen>>().get()` with
`SystemAccess::new().read_resource::<State<Screen>>()`; one that asks for
changes declares `write_resource`.

## Saves, tools and lockstep

`State<S>` is a reflected resource. World saves
([`save_world`](storage.md#save-slots)) hold it, with its stack, its tick
counts and any change still waiting, and loading a save brings it back.

**A load isn't a change.** Loading a world replaces the state with the
saved one at once, like every other resource, and runs no on-exit or
on-enter work: the saved world already holds what its state's on-enter
work did, and running it again would do it twice. Save where the state is
settled (Ember Hop saves its run on entering `Playing`, so loading the run
puts the game back to playing), and ask for a state after a load when the
game needs one. Tools see it
under `State<...>` in the resources, and the lockstep checksum compares it
like any reflected resource, so two peers whose states differ are a
desync. Changes apply on the same tick for every peer as long as the
systems that ask for them are simulation systems driven by the players'
inputs (`ctx.net.lockstep.input`), as everything in a lockstep game is.

**A [rollback](rollback.md) brings the state back** with its stack, its tick
counts and the change still waiting; there is nothing to register. On-enter
and on-exit work is part of the tick, so it runs again with it: what it
spawns comes back the same, and its sounds aren't played twice. State
screens follow the state as it is when the frame is drawn. Ask for changes
in simulation systems: one that a frame system asked for is forgotten when a
tick before it runs again, and the other player never hears of it.

## From C and C++

C games have one state machine whose states are `uint32_t` (a C++ `enum
class screen : std::uint32_t` casts to it): `ponko_game_state`,
`ponko_game_on_enter`, `ponko_game_on_exit`,
`ponko_game_add_system_in_state`, `ponko_game_add_system_in_stack`, and in
systems `ponko_ctx_state`, `ponko_ctx_set_state`, `ponko_ctx_push_state`,
`ponko_ctx_pop_state`, `ponko_ctx_state_in_stack` and
`ponko_ctx_state_ticks`, and `ponko_game_state_screen`. What belongs to a
state goes with `ponko_despawn_on_exit(world, entity, state)` and
`ponko_ctx_on_exit(ctx, state, fn, user, free_user)`. The C++ wrapper
has the same as `game::state`, `on_enter`, `on_exit`, `state_screen`,
`add_in_state`, `add_in_stack` and
`ctx::state<S>()`, `set_state`, `push_state`, `pop_state`,
`in_state_stack`, `state_ticks`, `on_exit` and `world.despawn_on_exit`.

A condition of your own is a callback: `ponko_game_add_system_if` takes a
`PonkoConditionFn` (`bool (*)(PonkoCtx*, void*)`) checked right before the
system would run, and the C++ wrapper's `add_if` takes any callable. It
needs no state machine. As with a Rust closure condition, the system runs
alone; C and C++ systems take the whole context, so they always do, and
the schedule plan says so. The condition should only read.

<div class="lang-pair">
<div>

```rust
# fn spawn_wave(_: &mut Ctx) {}
let game = Game::new("Waves", 800, 600)
    .add(Phase::AfterPhysics, spawn_wave.run_if(|ctx: &Ctx| ctx.time.sim_tick() % 600 == 0));
# let _ = game;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:states_condition}}
```

</div>
</div>
