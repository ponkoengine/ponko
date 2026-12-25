# Headless runs and testing

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS), headless from their packages. Tests:
> `tests/headless.rs`, `tests/headless_frames.rs`, `tests/input_scenario.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the
> list of checks). Graphics: not involved.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release (#500, #528); the level is tested until it lands (#474).

`run_headless(ticks)` after [`Game::setup`](getting-started.md#setup-on-the-builder),
or `Game::run_headless_with(ticks, setup)` in one call (C++: `ponko::game::run_headless`,
both forms), runs the simulation with no window and no
GPU, as fast as the CPU allows, then hands you the `World`.

Use it for:

- **tests** of game logic in plain `cargo test`, including on CI machines
  without a GPU;
- **dedicated servers** (paced to wall time by `run_server`, see
  [Dedicated servers](servers.md)) and batch runs;
- **benchmarks** of the simulation alone.

<div class="lang-pair">
<div>

```rust
use ponko::prelude::*;

#[derive(Component)]
struct Pos(f32);

fn fall(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    ctx.world.query::<&mut Pos>().for_each(|p| p.0 -= 10.0 * dt);
}

#[test]
fn things_fall_ten_units_per_second() {
    let mut world = Game::new("test", 800, 600)
        .sim_system(fall)
        .setup(|ctx| {
            ctx.world.spawn((Pos(100.0),));
        })
        .run_headless(60);
    let y = world.query::<&Pos>().iter().next().unwrap().0;
    assert!((y - 90.0).abs() < 1e-3);
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:headless}}
```

</div>
</div>

## What runs

- The setup callbacks run once, in the order they were added, also when
  `ticks` is 0. If the `setup` passed to `run_headless(ticks, setup)`
  returns a frame closure, that closure is dropped.
- Each tick runs every **sim system** once. Frame systems, the UI and
  drawing don't run, because there are no frames, unless you ask for
  [headless frames](#menus-and-the-ui-headless-frames).
- Pause and sim speed are ignored, so every tick runs; `ctx.quit()` stops
  early. `ctx.physics.pause()` does hold the physics step
  ([Pausing only physics](sim-clock.md#pausing-only-physics)), and
  `ctx.physics3d.pause()` the 3D one.
- Textures load for their sizes but nothing is uploaded.

The same game can run windowed or headless: the boids example does both
(`HEADLESS=1 cargo run --release --example boids`), and
[`examples/headless.rs`](../../examples/headless.rs)
simulates a million agents this way.

## A complete game, tested headlessly

[`examples/coin_dash`](../../examples/coin_dash)
is a small complete game (title, settings, pause and result screens, win, lose,
restart, saved progress, keyboard and gamepad; one picture file, everything else
made in code) built so that a test can play it. Packaging it, the settings and the
web build are in [A complete game, packaged](packaging.md). It has three layers,
each a [plugin](systems.md#plugins):

1. `PlayerInput`: the named [actions](actions.md) with their keys, gamepad
   buttons and on-screen controls.
2. `Rules`: `rules`, a sim system, is the whole game. It reads only the
   actions and the world, never a key by name.
3. `Drawing`: the built-in sprite drawing plus a `hud` frame system.

```rust
{{#include ../../examples/coin_dash/game.rs:plugins}}
```

The action names are resolved once, at startup, into `ActionId`s, so a name
that `bindings` doesn't define is logged once instead of reading false on
every tick:

```rust
{{#include ../../examples/coin_dash/game.rs:controls}}
```

The rules ask for them where they are needed. A press is true in exactly one
tick, at any frame rate ([Presses in simulation systems](input.md#presses-in-simulation-systems)),
so nothing has to be kept from a frame to the next tick:

```rust
{{#include ../../examples/coin_dash/game.rs:rules}}
```

A test plays by pressing the same keys. [`tests/coin_dash.rs`](../../tests/coin_dash.rs)
adds a scripted player: a sim system before the game's own that feeds key
presses and the stick with `ctx.input.feed`. The game's plugin is added
unchanged:

```rust
{{#include ../../tests/coin_dash.rs:script}}
```

```rust
{{#include ../../tests/coin_dash.rs:chase}}
```

A whole round then runs in a few milliseconds, with the same result every time
because the game uses the context's seeded random numbers (see
[Randomness, determinism and saving](determinism.md)):

```rust
{{#include ../../tests/coin_dash.rs:win}}
```

The same file tests a loss, restarts, reproducible layouts, and the input
mapping itself, key by key and button by button. When everything is known
beforehand, an `InputScenario` holds the presses by tick
([Scenarios](#scenarios-scripted-input-and-checks)).

## Menus and the UI: headless frames

A plain headless run has no frames, so a game's menus, HUD and input mapping
(frame systems and the [retained UI](ui.md)) never run in it. Turn frames on
with `Game::headless_frames(true)` (C++: `game::headless_frames`, C:
`ponko_game_headless_frames`) and every tick becomes a whole frame, in the
order a window runs one:

1. the tick's scenario input is fed (see below);
2. the retained UI takes the frame's input: focus moves, buttons are
   clicked, screens pop, its events are queued;
3. the simulation tick runs;
4. the frame, `Animate`, `Late` and `Draw` systems run, then the closure
   `setup` returned.

The window is virtual: `ctx.window_size()` is the size given to `Game::new`,
and the UI lays out in it. Nothing is drawn (draw calls are dropped) or
played, and no window or GPU is opened, so it runs in plain `cargo test` on
a CI machine. `run_headless`, `run_headless_scenario` and `profile_headless`
all follow the setting.

The frame clock advances by the fixed-step interval each frame. In Rust,
`Game::headless_frame_duration(Duration::from_millis(125))` turns on headless
frames and advances the frame clock by 125 ms per frame, useful for driving
a timer deterministically. The simulation still runs one tick per frame
at the rate selected with `fixed_hz`.

[Input scenarios](actions.md#input-scenarios) then reach the UI:

- **Keys, buttons and sticks** of a tick are fed before the UI takes the
  frame's input, as a window's are: Tab moves the focus, Enter presses the
  focused button and Escape pops a screen in the frame of their tick.
- **`click(tick, node)`** clicks the node with that
  [name](ui.md) (`.name("menu.play")`, `ui.find`): the pointer presses and
  releases at its centre in that frame, through the UI's own hit testing. A
  name nobody has, a node that isn't shown, or one covered by a modal, a
  disabled one or another node fails the run at that tick, with what was
  under the pointer.
- **`type_text(tick, node, text)`** clicks a text input and types `text` at
  the end of what it holds; the field sends `Changed`. Add key steps for
  Enter or Backspace.
- **`ScenarioCheck::ui(node)`** checks a node: `.exists(..)`, `.shown(..)`
  (on a screen of the stack and not hidden, `Ui::is_shown`), `.focused(..)`
  and `.text(..)`. Only what you ask for is compared, and a failure reports
  what was expected and what the UI had. With frames, every check of a tick
  runs after the whole frame, so it sees what the frame's systems did.
- One UI step is used per frame; a second one on the same tick waits for the
  next frame, and the run lasts until it is done. With a `duration` that ends
  before that, the run fails and names the step. In the JSON form they are `ui_click` (`node`), `ui_type`
  (`node`, `text`) and `expect_ui` (`node` and any of `exists`, `shown`,
  `focused`, `text`), so tools can send them too.

<div class="lang-pair">
<div>

```rust
use ponko::prelude::*;
use ponko::scenario::{InputScenario, ScenarioCheck};

/// Frame system: the menu's Settings button opens the settings screen.
fn menu(ctx: &mut Ctx) {
    let settings = ctx.ui.find("menu.settings");
    if ctx.ui.events().any(|e| e.clicked().is_some() && e.clicked() == settings) {
        ctx.ui.pop_screen();
        let screen = ctx.ui.find("settings").unwrap();
        ctx.ui.push_modeless(screen);
    }
}

#[test]
fn menu_opens_settings() {
    let scenario = InputScenario::new()
        .expect(0, ScenarioCheck::ui("menu.settings").shown(true).text("Settings"))
        .click(2, "menu.settings")
        .expect(2, ScenarioCheck::ui("settings").shown(true))
        .expect(2, ScenarioCheck::ui("menu.settings").shown(false));
    let (_world, report) = Game::new("menu test", 800, 600)
        .headless_frames(true) // frames too: the UI and frame systems run
        .system(menu)
        .run_headless_scenario_with(scenario, |ctx| {
            let root = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).id();
            ctx.ui
                .button(root, "Settings")
                .layout(ponko::ui::UiLayout::fixed(200.0, 40.0))
                .name("menu.settings");
            ctx.ui.root().layout(ponko::ui::UiLayout::fill()).name("settings");
            ctx.ui.push_modeless(root);
        });
    report.assert_passed();
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:headless_frames}}
```

</div>
</div>

[`tests/coin_dash_menus.rs`](../../tests/coin_dash_menus.rs)
plays the coin_dash menus this way, with its
retained-UI settings screen, and checks the UI at every step: the title
screen, the settings (Tab to a button, click "+", click "Back"), a round, the
pause screen, back to the title, and the settings again closed with Escape.
The game only had to name the four settings nodes the test touches:

```rust
{{#include ../../tests/coin_dash_menus.rs:menus}}
```

Ticks and frames line up as in a window: a key pressed on tick 10 is read by
the rules (a sim system) in tick 10, the screen changes at the end of that
tick, and the options page opens in frame 10. A click on it is seen by a frame
system in frame 25, so the rules act on it in tick 26.

What it doesn't do:

- **No pixels.** Draw calls are dropped, so text a system draws with
  `draw_text` (coin_dash's title and HUD) can't be checked: check the state
  it is drawn from, or take a [picture without a window](#pictures-without-a-window).
- **One tick per frame**, unless you ask for [the frames of a faster or slower
  screen](sim-clock.md#does-it-shake-on-a-faster-screen), and at a fixed size. A window runs as many ticks per
  frame as its clock says (one while a scenario runs), and can be resized.
- **UI steps need frames.** In a window, a UI step lands in the frame after
  its tick (the frame's UI input was taken before the tick); a plain
  headless run has no frames and never clicks.

**Cost.** Off, a headless run is the simulation-only loop it was: on the
`headless/sim-only-10k-ticks` benchmark (10,000 ticks of a game that does
nothing, `cargo run --release -p ponko_bench -- headless/`) it took 1.07 to
1.09 ms before and 1.09 to 1.10 ms after, a difference inside the run-to-run
noise of the busy machine it was measured on, with the same 358 allocations
per run. With frames, `headless/frames-10k-ticks` costs about 0.9 µs a frame
for that empty game (the UI frame and the built-in draw systems), and no
allocations per frame.

### Insets as a scenario step

A layout for a notched phone is checked without one: the scenario step
`safe_insets(tick, SafeInsets::new(top, right, bottom, left))` feeds the
window's [safe area](touch.md#notches-home-bars-and-rounded-corners) on that
tick, before its systems run, as `ctx.window.feed_safe_insets` does. With
frames, the UI lays out with it in the frame of that tick (a root made
`inside_safe_area` follows it) and the insets stay until another step changes
them, so a scenario can turn the phone. They hold for as long as the scenario
runs: a windowed web run that re-reads the page's insets on a resize keeps the
step's, and the page's apply once the scenario ends. In the JSON form, which the control
endpoint and tools take, it is `{ "tick": 3, "type": "safe_insets", "top": 0,
"right": 47, "bottom": 21, "left": 0 }` (a side left out is 0). From C it is
`ponko_input_scenario_safe_insets`, from C++ `safe_insets(tick, insets)`.

```rust
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::window::SafeInsets;

#[test]
fn the_hud_keeps_clear_of_the_notch_when_the_phone_turns() {
    let scenario = InputScenario::new()
        // Held sideways, the notch on the left; at tick 2, turned the other way.
        .safe_insets(0, SafeInsets::new(0.0, 0.0, 21.0, 47.0))
        .safe_insets(2, SafeInsets::new(0.0, 47.0, 21.0, 0.0))
        .duration(4);
    let (_world, report) = Game::new("notch", 844, 390)
        .headless_frames(true)
        .add(Phase::Frame, |ctx: &mut Ctx| {
            let hud = ctx.ui.find("hud").unwrap();
            // The HUD fills what the player can see.
            assert_eq!(ctx.ui.rect(hud), Some(ctx.window.safe_area()));
        })
        .run_headless_scenario_with(scenario, |ctx| {
            let hud = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).name("hud").inside_safe_area().id();
            ctx.ui.show_hud(hud);
        });
    report.assert_passed();
}
```

## Pictures without a window

A headless run can also draw: the frames go through the same renderer as in a
window, into a picture nobody sees. Then a test, a script or an
[agent](agents.md) can look at the game without a window opening. It needs a
GPU and the `window` feature, and works on desktop.

For any game, without a change to its code, set `PONKO_OFFSCREEN=1`. Headless
runs draw, and a game that calls `run()` opens no window: it goes on until it
quits. With the [control endpoint](control.md) open, a tool steps it and asks
for a `screenshot`, also while it is paused:

```sh
PONKO_OFFSCREEN=1 PONKO_CONTROL=1 PONKO_START_PAUSED=1 cargo run
```

`PONKO_OFFSCREEN_FPS=144` does the same with the frames of a 144 Hz screen: more
than one per tick, with [what moves drawn between
ticks](sim-clock.md#does-it-shake-on-a-faster-screen). Without it, there is one
frame per tick.

It can be measured too: `PONKO_OFFSCREEN=1 PONKO_BENCH=600` prints a
[benchmark's report](performance.md#benchmark-runs) and quits, and the tools'
`perf.get` has the times of the frames drawn.

In code it is `draw_offscreen`, which also turns on
[headless frames](#menus-and-the-ui-headless-frames):

```rust,no_run
use ponko::prelude::*;

Game::new("Yard", 1280, 720)
    .draw_offscreen(true)
    .sim_system(|ctx: &mut Ctx| {
        if ctx.time.sim_tick() == 120 {
            ctx.gfx.save_screenshot("yard.png");
        }
    })
    .run_headless(121);
```

The picture is of the game's size, at one tick per frame, and sound stays
off. Every frame waits for the GPU, so such a run is slower than one that
draws nothing. To compare pictures against references in a test, use the
[GPU regression tests](render-tests.md).

## The pointer, sounds and quitting

A headless run has no mouse. Its pointer rests at the window's top-left
corner until a test moves it: `InputEvent::MouseMove(pixel)` puts it on a
window pixel (`ctx.input.mouse_pos()`, `ctx.mouse_world()` and the UI's
hover follow it), and `InputEvent::MouseWheel(lines)` turns the wheel for
one tick. Feed them with `ctx.input.feed(..)` or as scenario steps
(`mouse_move` and `mouse_wheel` in the JSON form; `MouseMotion`, `mouse_motion`,
is the raw motion that turns a camera), so a click test aims at
the thing it clicks instead of moving the camera under a fixed pointer.

Nothing is heard either, but `ctx.audio.started()` lists the sounds
started in the tick that is running (or, in a frame system, the frame so
far): each with its handle, sound, bus, volume, speed and looping. Each
plays for its length in silence, so `ctx.audio.is_playing` and the event
[`SoundEnded`](audio.md#when-a-sound-ends) work too. `ctx.quit_requested()` says
whether a system called `ctx.quit()`; the run ends before the next tick. A
system added after the game's own records both, so a test asserts what was
played and that the game asked to quit:

```rust
{{#include ../../tests/audio.rs:headless_ears}}
```

C: `ponko_ctx_feed_mouse_move`, `ponko_ctx_feed_mouse_wheel`, `ponko_ctx_feed_mouse_motion`,
`ponko_input_scenario_mouse_move` and `ponko_input_scenario_mouse_wheel`;
`ponko_ctx_sounds_started` and `ponko_ctx_sound_started` (a versioned
`PonkoSoundStarted`); `ponko_ctx_quit_requested`. C++:
`input_event::mouse_move` and `input_event::wheel`, `ctx::sounds_started()`
and `ctx::quit_requested()`. The [cookbook](cookbook/index.md)'s click,
sound and quit recipes are tested this way.

## A million entities, no window

The same API scales. This program moves one million entities for 600 fixed
ticks, with the query spread over all cores (the example is in Rust):

```rust
use ponko::prelude::*;

#[derive(Component)]
struct Velocity(Vec2);

fn movement(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    ctx.world.query::<(&mut d2::Transform, &Velocity)>()
        .par_for_each(|(transform, velocity)| transform.position += velocity.0 * dt);
}

fn main() {
    let world = Game::new("Simulation", 1, 1)
        .sim_system(movement)
        .setup(|ctx| {
            ctx.world.spawn_batch((0..1_000_000).map(|i| (
                d2::Transform::at(vec2(i as f32, 0.0)),
                Velocity(vec2(1.0, 0.0)),
            )));
        })
        .run_headless(600);
    assert_eq!(world.len(), 1_000_000);
}
```

Running headless doesn't remove compiled dependencies: for that, turn the
default features off (below). Systems that declare their access can also run
in parallel with each other ([Parallel systems](parallel-systems.md));
`&mut Ctx` systems like this one run one after another. Whether two runs give
the same result depends on the game code, the build and the math and physics
settings: see [the determinism contract](../../STABILITY.md#determinism).

## Builds without a window

A simulation server or a CI job that only runs headless doesn't need winit
and wgpu. Turn the `window` feature off and keep the rest:

<div class="lang-pair">
<div>

```toml
# Cargo.toml
[dependencies]
ponko = { version = "0.2", default-features = false, features = ["audio"] }
```

</div>
<div>

```sh
# Build the C library without a window
cargo build --release -p ponko_ffi \
  --no-default-features --features audio
```

</div>
</div>

That C build needs 168 crates instead of 360. It always keeps 3D models and
navigation, because the C API exports those functions in every build. The
Rust engine alone is smaller still: 72 crates with no default features, 143
with only `audio`, and 312 with the defaults. The `feature-deps` check makes
sure these reduced
builds never pull in the renderer, an audio device, the inspector, glTF,
physics or navigation by accident, and that builds without the default
features carry no JPEG or other image decoder (`scripts/feature-deps.sh`). Everything in
this chapter works the same. Drawing calls do nothing, and `Game::run`
(C: `ponko_game_run`) stops with a message that says to use `run_headless`.

## Fallible headless startup

`try_run_headless` returns the first stored setup or plugin error, including
when asked to run zero ticks. It opens no window or GPU. For example:

```rust
use ponko::prelude::*;
fn main() -> Result<(), Error> {
    let world = Game::new("Simulation", 1, 1)
        .try_setup(|ctx| {
            let value = "42".parse::<u32>()
                .map_err(|e| Error::new(ErrorKind::Invalid, e.to_string()))?;
            ctx.world.insert_resource(value);
            Ok(())
        })
        .try_run_headless(10)?;
    assert_eq!(*world.resource::<u32>(), 42);
    Ok(())
}
```

The direct `Game::try_run_headless(ticks, setup)` form retains the existing
unit-or-frame-closure callback convention. Register fallible work through
`try_setup`; `SetupResult` has no blanket implementation for `Result`.
