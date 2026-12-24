# Named input actions

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop, packaged
> and played by the list of checks (recorded on macOS) (Coin Dash rebinds its controls).
> Tests: `tests/actions.rs`, `tests/action_ids.rs`, `tests/input_scenario.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the
> list of checks). Graphics: not involved.
> Missing: a run on Linux and Windows recorded under `check-results/` for
> this release (#500, #528); the level is tested until it lands (#474).

Bind physical inputs to names once, then query those names in game systems.
An action is a button, a scalar axis, or a vector axis. Several sources can
control the same action; this makes keyboard and controller support share
the same game logic. Configuration and rebinding may allocate. Event handling,
frame resets and action queries allocate nothing.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/action_map.rs:action_map}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:action_map}}
```

</div>
</div>

Each line binds one action: `button`, `axis` (-1 to 1) or `axis2` (a vector).
Several sources go in a tuple (C++: in braces):

| Method | What a source is |
| --- | --- |
| `button` | a `Key`, `MouseButton`, `WheelStep`, `GamepadButton` or `Gesture` |
| `axis` | `[negative, positive]` keys or gamepad buttons, a `GamepadAxis` or a `WheelAxis` |
| `axis2` | `[left, right, up, down]` keys or gamepad buttons, a `GamepadStick` or `MouseMotion` |
| `move2d` | nothing to give: WASD, the arrow keys, the left stick and the d-pad |

A gamepad source reads whichever controller the player uses, with a dead zone
of 0.15 (`DEFAULT_DEADZONE`). For a certain pad or another dead zone, write the
binding out, next to the short forms if you like:

```rust
# use ponko::prelude::*;
let mut map = ActionMap::default();
let aim = Axis2Binding::Gamepad { pad: GamepadSelector::Any, stick: GamepadStick::Right, deadzone: 0.3 };
map.axis2("aim", (aim, [Key::J, Key::L, Key::I, Key::K]));
```

### The wheel and the mouse's movement

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn wheel_and_mouse() -> ActionMap {
let mut map = ActionMap::default();
map.button("next_weapon", (WheelStep::Up, Key::E));
map.axis("zoom", (WheelAxis::Vertical, [Key::Minus, Key::Equal]));
// The player's sensitivity, and the mouse turned round up and down.
let mouse = Axis2Binding::Mouse { scale: 1.5, invert_x: false, invert_y: true };
map.axis2("aim", (mouse, GamepadStick::Right));
# map
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:wheel_and_mouse}}
```

</div>
</div>

| Source | What it reads | Use it |
| --- | --- | --- |
| `WheelStep` in a `button` | pressed in the frame the wheel turns a step; two steps in one frame are one press | `action_pressed` |
| `WheelAxis` in an `axis` | the steps turned this frame, up or right positive: 0, 1, 2, or parts of a step from a trackpad | as an amount, without the frame's time |
| `MouseMotion` in an `axis2` | a speed: 1 at 1000 mouse units a second, more when the hand is faster | like a stick, times `ctx.time.dt()` |

The mouse's movement is a speed so that `value * speed * ctx.time.dt()` turns a
camera with the mouse and with a stick, and by the same angle at every frame
rate. `scale` is the player's sensitivity. Keep each player's in the binding
(`invert_x` and `invert_y` too), or for a camera use the
[look settings](input.md), which have them for every device. An action named
`look` works with those: the mouse in it adds its scale and inversion.

While a menu is open over a game that captures the mouse, the movement reads
zero. A wheel step that scrolled a list, or that a key-binding field took, is no
press for simulation systems.

To bind one action without a map, `ctx.input.set_action("jump",
Action::button(Key::Space))`; `Action::axis`, `axis2` and `move2d` go with it.

### Actions in a file

The editor has [a page for the controls](new-editor.md#controls) that writes
them to a file, `assets/input.json`. A game that starts with
[`Game::from_project`](project.md) loads the one that `"input"` in
`project.json` names before its setup; any other game calls
`ctx.load_actions("input.json")`. While the game runs in a debug build, a
change of the file counts at once. What the code binds after the file was
loaded, and what the player changed, stays on top.

### Held, twice, together

A button binding can ask for more than a press. Each wraps another binding,
and the wrapped one can be a key, a mouse button or a button of a controller:

```rust
# use ponko::prelude::*;
# let mut map = ActionMap::default();
// Down once E was held for half a second.
map.button("open", ButtonBinding::Hold { button: Box::new(Key::E.into()), seconds: 0.5 });
// The second of two quick presses.
map.button("dash", ButtonBinding::DoubleTap(Box::new(Key::D.into())));
// S while Ctrl is held.
map.button("save", ButtonBinding::Together {
    hold: Box::new(Key::LeftCtrl.into()),
    press: Box::new(Key::S.into()),
});
```

They don't take the plain key away from others: an action on `S` alone is
pressed too. C and C++ load maps with these from JSON, but can't make such
bindings by hand yet.

### Groups

`map.group("Menu", ["confirm", "back"])` says which actions belong together.
A key may do one thing in each group, so `shared_bindings` only names keys that
two actions of the same group have. Groups are for lists and for this check:
they don't switch actions off while a menu is open.

`feed_input` supplies events manually for headless tests and replay. Live
keyboard, mouse and gamepad input updates the same action state automatically.
A press or a release is seen in one frame by frame systems and in one tick by
simulation systems ([Presses in simulation systems](input.md#presses-in-simulation-systems)).

## Input scenarios

To replay input by simulation tick, build an `InputScenario` with
`.at(tick, event)` and install it with `Game::input_scenario` (C++:
`ponko::input_scenario`, `game::input_scenario`). Before each tick's simulation systems run, the scenario feeds that tick's
events through `feed_input`, the same path as live input, so actions see
ordinary pressed, held and released states. The same seed and scenario
therefore give the same headless run. Nothing is injected unless a game calls
`input_scenario` (or a tool is explicitly allowed to, see below).

<div class="lang-pair">
<div>

```rust
# struct Jumps { count: u32 }
let scenario = ponko::scenario::InputScenario::new()
    .named("jump-once")
    .at(10, ponko::actions::InputEvent::Key(Key::Space, true)) // pressed on tick 10, held after
    .expect(10, ponko::scenario::ScenarioCheck::action("jump").pressed(true).down(true))
    .at(12, ponko::actions::InputEvent::Key(Key::Space, false))
    .expect(12, ponko::scenario::ScenarioCheck::action("jump").released(true))
    .expect(12, ponko::scenario::ScenarioCheck::resource("Jumps", "/count", 1)); // a reflected resource, by JSON pointer
let (world, report) = Game::new("test", 1, 1)
    .sim_system(|ctx: &mut Ctx| {})
    .run_headless_scenario(scenario);
report.assert_passed(); // or look at report.failure
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:input_scenario}}
```

</div>
</div>

- **Ticks.** The first tick of a run is 0. A step at tick `t` is fed before
  tick `t`'s systems run, and several steps on one tick keep the order they were
  added in, so a press and a release on the same tick keep both edges. A scenario
  started mid-run (`ctx.input.start_scenario`, or a tool) counts from the next
  tick. Pausing doesn't move a step, because a paused game doesn't advance the tick.
- **One tick per frame while a scenario runs.** Headless runs have one tick
  per frame. In a window the engine does the same while a scenario is running:
  a frame runs one tick at most, so frame systems and the UI see the same
  input in a window as they do headless. Ticks a tool asked for wait for the
  next frames; the clock's own extra ticks are dropped, so a window that draws
  slower than the simulation ticks runs the scenario slower than real time
  (and catches up on nothing when it ends).
- **Checks** run after the tick's systems: `ScenarioCheck::action` compares an
  action's `pressed`, `down` and `released` (an unbound name fails rather than
  passing), `resource` compares a reflected resource's JSON field, and `count`
  counts the entities with a reflected component. The first check that doesn't
  hold ends the run, and `ScenarioReport::failure` says which: its `step`, its
  `tick`, what was `expected` and what was `actual`, as data. In C++,
  `scenario_check::action`, `resource` and `count` build the same checks.
- **The report** is a `ScenarioReport` resource in the world (status `pending`,
  `running`, `passed`, `failed` or `cancelled`, ticks run, checks passed).
  `run_headless_scenario` runs exactly `scenario.ticks()` ticks, which is the
  bound on a run, and hands it back with the world. C++: `run.report` (a
  `ponko::scenario_report`: `status`, `passed()`, `ticks_run`,
  `checks_passed`, `failure_step`, `failure_tick`, ...) and
  `world.scenario_report_json()` for the whole report, failure included; C:
  `ponko_world_scenario_report` and `ponko_world_scenario_report_json`.
- **Releasing input.** `ctx.cancel_scenario()`, a scenario that replaces
  it, a failed check and a tool's disconnect release every key, button and axis
  the scenario still holds. A run in game code that simply finishes leaves its
  input as it was, unless the scenario says `.release_when_done()`; a run a tool
  loads releases it by default (see below). Only what the scenario itself left
  held is released, but the input state is one shared set of held keys with no
  record of which device holds one: a key a player also holds physically reads as
  up until its next key event.
- **Started from a system.** `ctx.input.start_scenario` called from a simulation
  system begins on the next tick; nothing of it (input or checks) happens on the
  tick that started it. C++: `ctx.start_scenario(s)`, `ctx.cancel_scenario()`
  (true if one was running).

### The scenario file

A scenario also has a small versioned JSON form, which tools send and tests can
keep next to their fixtures (`InputScenario::from_json`, `to_json`; C++
`input_scenario::from_json`, `to_json`; C `ponko_input_scenario_from_json`,
`ponko_input_scenario_to_json`):

```json
{
  "version": 1,
  "id": "jump-once",
  "duration": 120,
  "release_when_done": true,
  "steps": [
    { "tick": 10, "type": "key", "key": "Space", "down": true },
    { "tick": 10, "type": "expect_action", "action": "jump", "pressed": true },
    { "tick": 12, "type": "key", "key": "Space", "down": false },
    { "tick": 12, "type": "expect_resource", "resource": "Jumps", "pointer": "/count", "equals": 1 },
    { "tick": 12, "type": "expect_count", "component": "Coin", "equals": 2 }
  ]
}
```

Input steps are `key`, `mouse`, `gamepad_button`, `gamepad_axis`, `focus_lost`,
`gamepad_connected` (optional `info`: `{"name": "DualSense Wireless
Controller", "family": "PlayStation", "vendor_id": 1356, "motion": true}`,
with `product_id`, `rumble` and `trigger_rumble`; without it a generic pad),
`gamepad_disconnected`, `gamepad_motion` (`gyro` and
`accel`, `[x, y, z]` each), `mouse_move` (`position`, window pixels as `[x, y]`)
`mouse_wheel` (`delta`, in notches)
and `mouse_motion` (`delta`, in raw mouse units, for looking around); check steps are `expect_action`
(with `"player": 1` for one player's share), `expect_resource`
and `expect_count`. Steps may come in any order, and a step's number in a
failure report is its position in the file. Unknown fields, a `version` this
engine doesn't read, more than 100,000 steps and steps past `duration` are
errors, so a typo can't quietly weaken a test. The format is for reproducing
gameplay on one build; it isn't a promise of identical replays across engine
versions.

With [headless frames](headless.md#menus-and-the-ui-headless-frames),
scenarios also click and type into the retained UI by node name and check
its tree: `ui_click`, `ui_type` and `expect_ui` steps (`InputScenario::click`,
`type_text`, `ScenarioCheck::ui`).

### Recording live input

`ctx.input.start_recording()` records the input as it arrives, from the
window or fed by code, into a scenario that `ctx.input.stop_recording()`
returns: keys, mouse buttons, the pointer, the wheel, gamepad buttons and
axes, gamepads connecting (with their name, family, ids and capabilities,
so a replay shows the same prompts) and disconnecting, gamepad motion (gyro
and accelerometer), focus loss and IME events. Each event is stamped
with the simulation tick that first sees it, so replaying the scenario feeds
the same events before the same ticks and a deterministic game plays the
same game again. Compare the two worlds with
[`world_hash`](determinism.md#one-number-for-the-state):

```rust
use ponko::scenario::InputScenario;

struct Recorded(Option<InputScenario>);

/// Simulation system: F9 starts recording, F10 stops and keeps the scenario.
fn recorder(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::F9) {
        ctx.input.start_recording(); // its tick 0 is the next tick
    }
    if ctx.input.key_pressed(Key::F10) && ctx.input.is_recording() {
        let scenario = ctx.input.stop_recording();
        if let Some(scenario) = &scenario {
            // Keep it next to the bug report.
            let _ = std::fs::write("bug.scenario.json", scenario.to_json().to_string());
        }
        ctx.world.insert_resource(Recorded(scenario));
    }
}
```

- **Its tick 0** is the next simulation tick (from a system, the tick after
  this one). What is there when it starts (the pads connected, keys,
  buttons, the pointer, stick positions, each pad's last motion reading) is
  recorded at tick 0, and the scenario lasts the ticks it recorded.
- **Smaller than the events.** Pointer moves, stick readings and motion
  readings between two ticks keep only the last one, the value the next
  tick reads.
- **Pads replay without a pad.** A pad's connection is a
  `gamepad_connected` step with an `info` object (its `GamepadInfo`), so
  the replay needs no gamepad backend: the game sees the same controller,
  family and capabilities. `InputScenario::connect_gamepad` adds one by hand.
- **Not recorded:** text typed without an IME (the window turns key events
  into it, and the keys are recorded) and rumble (it is the game's output).
- **Presses replay on their tick.** A press between two ticks is recorded
  with the next one, the tick whose simulation systems see it, at any frame
  rate. What was pressed and let go again while the simulation was paused
  isn't recorded, because no tick saw it.
- **While recording** costs a push per event; off, a branch per event. A
  scenario played while recording is recorded too.

C++: `ctx.start_input_recording()` and `ctx.stop_input_recording()`, which
returns a `std::optional<ponko::input_scenario>`; C:
`ponko_ctx_start_input_recording` and `ponko_ctx_stop_input_recording`
(a scenario to free, or null).

`tests/input_recording.rs` records a game played through fed events,
replays the recording on a fresh game and checks the two worlds hash alike,
and that each event lands on the tick that first saw it; a pad plugged in,
moved and unplugged through `FakeGamepads` replays the same with no backend.

### From tools

With the [control endpoint](control.md) on, `input.scenario.load`,
`input.scenario.status` and `input.scenario.cancel` run a scenario in a live
game, and the MCP server's `run_input_scenario` steps a paused game through one
and returns the report (see [Working with AI agents](agents.md)). A game that
only opens the endpoint for inspection refuses to load scenarios: allow it with
`Game::input_injection(true)` or `PONKO_INPUT_INJECTION=1` (the MCP `launch`
tool sets it). A scenario loaded with `bind_connection` is cancelled, and its
input released, when the client that loaded it disconnects.

A tool's scenario releases the keys it holds when it ends, however it ends, so a
tool that dies mid-run leaves nothing pressed. With `keep_input_when_done` they
stay held (to look at the result, say), and stay owned by the scenario's owner:
`input.scenario.cancel`, or the owner's disconnect when it was bound, still
releases them, and the report's `still_held` says how many are left. With
`max_ticks` a too-long scenario is refused before the running one is touched, and
with `queue_ticks` a paused game gets the scenario's own ticks queued as steps; a
failed check or a cancel takes back only those that haven't run, never ticks
another client asked for with `sim.step`.

| Action | Rust sources | C++ sources |
| --- | --- | --- |
| `Action::button` / `action::button` | `ButtonBinding::Key`, `Mouse`, `Gamepad`, `Gesture` | `action_binding::key`, `mouse`, `button`, `gesture` |
| `Action::axis` / `action::axis` | `AxisBinding::Keys`, `Gamepad`, `Buttons`, `Gesture` | `action_binding::keys`, `axis`, `buttons`, `gesture_axis` |
| `Action::axis2` / `action::axis2` | `Axis2Binding::Keys`, `Gamepad`, `Buttons`, `Drag` | `action_binding::keys2`, `stick`, `dpad`, `drag` |

These are the full forms, which the short ones above make. A scalar key pair
takes the negative key followed by the positive key. Four-key vectors take
left, right, up, down, so WASD is A, D, W, S. Opposing keys cancel and keyboard
diagonals are normalized. Vectors use screen coordinates: positive Y is down.

Buttons combine with OR. `action_pressed` fires when the first source becomes
held; `action_released` fires when the last held source releases. Pressing a
second source or releasing one of two held sources produces neither edge.
A press and release within one frame are both seen.

Scalar and vector axes choose the source with the largest absolute value or
vector length; the first binding wins ties. Sources do not add together.
Sticks use a radial deadzone; scalar gamepad axes use a component deadzone.
Inside it the value is zero, and outside it the remaining range is rescaled
to reach one. A deadzone must be finite and in `0..1`; invalid values disable
that source. Non-finite analog input reads zero. Disconnection releases the
pad's buttons and centers its axes. An unconnected slot starts at zero.

Use `action_down`, `action_pressed`, `action_released`, `action_axis` and
`action_axis2` on `ctx.input`. Missing names and queries of the wrong kind
return false or zero. Names are case-sensitive. Queries borrow their names
and allocate nothing.

Resolve each name once and keep the `ActionId` (C++ `ponko::action_id`):
queries by id are an array index instead of a name lookup, and an unknown name
is an error when you resolve it, not a silent `false` every frame.
`ctx.input.action_id("jump")` resolves one, `ctx.input.action_ids(&["jump", "fire"])`
several, and the Rust `actions!` macro (as in the example above) declares the
names in one place. Ids stay valid when you rebind with `set_actions`. The
queries accept an id or a name, so both spellings work.

<div class="lang-pair">
<div>

```rust
struct Controls { jump: ActionId, fire: ActionId }

// Once, after set_actions: an unknown name is logged here, not every frame.
let [jump, fire] = ctx.input.action_ids(&["jump", "fire"]);
let controls = Controls { jump, fire };

let shoots = ctx.input.action_pressed(controls.fire) && !ctx.input.action_down(controls.jump);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:action_ids}}
```

</div>
</div>

Rust logs an unknown name and returns an id that reads false and zero; C++
`action_id` and `action_ids` throw `ponko::error` (kind `not found`, the
message lists the known names). C: `ponko_ctx_action_id` and
`ponko_ctx_action_ids` give `PONKO_ACTION_NONE` for an unknown name and return
`PONKO_NOT_FOUND`; `ponko_ctx_action_down_id`, `_pressed_id`, `_released_id`,
`_axis_id` and `_axis2_id` query by id.

To rebind, copy `ctx.input.actions()`, call `set` or `remove`, then install it with
`ctx.input.set_actions`. Rust uses `.clone()` to copy the map; C++ returns an owned
map. Installation resets action edges and uses currently held inputs as the
baseline. Rebinding a held key therefore does not generate a new press.

A map reads back: `get("jump")` gives one action's bindings, `iter()` every
action in name order (the order the JSON file stores them in), and `len()`
counts them. An `Action`'s `buttons()`, `axes()` and `axes2()` are its
sources as slices (empty for the other kinds). A settings screen can show
what `ctx.input.actions()` binds instead of keeping its own copy. To change
one action without rebuilding the map, `ctx.input.set_action("jump", action)`
replaces it in place. The name keeps its `ActionId`, the other actions keep
their state and edges, and held sources become the baseline as above:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# use ponko::actions::{Action, ButtonBinding};
# fn example(ctx: &mut Ctx) {
let mut jump = ctx.input.actions().get("jump").cloned().unwrap_or(Action::Button(vec![]));
if let Action::Button(sources) = &mut jump {
    sources.retain(|s| !matches!(s, ButtonBinding::Key(_)));
    sources.insert(0, ButtonBinding::Key(Key::K)); // the player's new key
}
ctx.input.set_action("jump", jump);
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:set_action}}
```

</div>
</div>

In C, `ponko_action_map_count`, `ponko_action_map_name` and
`ponko_action_map_get` read a map back (an unknown name or index is
`PONKO_NOT_FOUND`), and `ponko_ctx_set_action` changes one installed action.
C++ has `action_map::size`, `names` and `get` (a `std::optional<action>`),
and `ctx::set_action`.

### Saving a player's bindings

Save what the player changed, and lay it over the game's defaults at the next
start:

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
fn defaults() -> ActionMap {
    let mut map = ActionMap::default();
    map.move2d("move");
    map.button("jump", (Key::Space, GamepadButton::South));
    map.button("dash", Key::K); // new in this update: everyone has it
    map
}

fn load_bindings(ctx: &mut Ctx) {
    let mut map = defaults();
    if let Ok(saved) = ctx.storage.read_json::<ActionMap>("bindings.json") {
        map.apply_saved(&saved); // gives back the names the game no longer has
    }
    ctx.input.set_actions(map);
}

fn save_bindings(ctx: &mut Ctx) -> Result<(), Error> {
    let changes = ctx.input.actions().changes_from(&defaults());
    ctx.storage.write_json("bindings.json", &changes)
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:saved_bindings}}
```

</div>
</div>

An action the save doesn't have keeps its default, so an action added in an
update works for everybody. One the player unbound (`map.button("taunt", ())`)
stays unbound. One the game no longer has, or that is of another kind now, is
left out. Installing a loaded map alone instead of laying it over the defaults
would leave every new action without a key.

If the actions are in a file, or you would rather not keep the defaults at
hand, the input service does both: `ctx.input.changed_actions()` is what the
player bound otherwise than the game does, and
`ctx.input.change_actions(&saved)` lays it over the game's own bindings.
The game's own are those of the file, of `set_actions`, and of `set_action`
before the first frame. `ctx.input.default_actions()` has them for a button
"as it was", and `change_actions` with an empty map puts all of them back.

```rust
# use ponko::prelude::*;
fn load(ctx: &mut Ctx) {
    if let Ok(saved) = ctx.storage.read_json::<ActionMap>("bindings.json") {
        ctx.input.change_actions(&saved);
    }
}

fn save(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.storage.write_json("bindings.json", &ctx.input.changed_actions())
}
```

`map.actions_using(Key::K)` names the actions a key belongs to, also as part of
a movement action: ask it before a rebinding page gives the key away.
`map.shared_bindings()` lists every key, button and stick that several actions
of a [group](#groups) use, for instance a new default on the key a player chose for something else.
C++ has `actions_using`; C `ponko_action_map_apply_saved`,
`ponko_action_map_keep_changes` and `ponko_action_map_using`.

`to_json` and `from_json` are the same data as text, in both languages. Invalid
JSON fails before anything is changed: Rust returns an `Error` of
`ErrorKind::Json` with the place in the file, C++ throws. Button state is never
saved.

The C API uses an owned `PonkoActionMap`: create/free, set/remove,
load/save JSON, then `ponko_ctx_set_actions`. `ponko_action_map_set` takes
a kind (0 button, 1 scalar, 2 vector) and an array of `PonkoActionBinding`.
`PonkoActionSource` documents each source's fields; unused fields are zero.
Save follows the standard two-call buffer convention: query the length,
allocate length + 1 bytes, then save again. Context queries are named
`ponko_ctx_action_down`, `pressed`, `released`, `axis` and `axis2`.

This map has no action contexts, smoothing, interactive binding UI,
or device-specific profiles. Each gamepad binding names a stable controller
slot, the same slot used by the raw gamepad API.

## Rebinding screens: what was just pressed

A rebinding screen asks "which input did the player just press?". The input
service answers it: `ctx.input.pressed_this_frame()` yields every key, mouse
button, gamepad button and gamepad axis that went down this frame, as a
`PressedInput` that wraps the binding an `ActionMap` takes. The screen lists no
keys itself, so a key the game never thought of works too. Nothing is polled.

<div class="lang-pair">
<div>

```rust
# use ponko::prelude::*;
# fn example(ctx: &mut Ctx, waiting_for_jump: &mut bool) {
if *waiting_for_jump {
    // The first key, mouse button or gamepad button that went down this frame.
    let pressed = ctx.input.pressed_this_frame().find_map(|p| p.button().cloned());
    if let Some(binding) = pressed {
        for other in ctx.input.actions().actions_using(binding.clone()) {
            println!("{other} has it too"); // or refuse, or swap
        }
        // On whichever pad the player uses, not only the one it was pressed on.
        ctx.input.set_action("jump", Action::button(binding).for_pad(GamepadSelector::Any));
        *waiting_for_jump = false;
    }
}
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:pressed_this_frame}}
```

</div>
</div>

- **Edges.** An input appears on the frame it goes down, not while it is held,
  and a tap that goes down and up inside one frame still appears (like
  `key_pressed`). A stick or trigger counts when it was under the threshold
  at the start of the frame and reached it during the frame; flicking it out
  and back within one frame still counts. A simulation system sees each
  press in one tick, also when a frame runs several.
- **What comes back.** `PressedInput::Button` holds a `ButtonBinding` (key,
  mouse button, wheel step or gamepad button) for `Action::button`;
  `PressedInput::Axis` holds an `AxisBinding::Gamepad` for `Action::axis`,
  with a deadzone of `DEFAULT_DEADZONE` (0.15). `p.button()` and `p.axis()`
  pick one kind. To bind a stick to a vector action, wrap the axis's stick in
  `Axis2Binding::Gamepad` yourself. A gamepad's binding names the slot it was
  pressed on; `Action::for_pad` changes that to any pad, or the pad of a
  player.
- **Axis threshold.** `PRESS_THRESHOLD` is 0.5; `pressed_this_frame_with_threshold(t)`
  takes another.
- **Order.** Keys, then mouse buttons and steps of the wheel, then each gamepad slot's buttons, then
  its axes, each in the order of its enum: the same every run, so "the first
  press" is a stable answer, and a scenario can assert the whole list.
- **No allocation.** It scans fixed arrays. In Rust, collect the first
  answer before you call `set_action` (the iterator borrows `ctx.input`), as
  the example does.
- **Held when the prompt opens.** The press that opened the prompt (Enter on
  a focused button) is still "pressed this frame" in the frame the prompt
  opens: skip that frame, as the reference game's prompt does.

Native code: C's `ponko_ctx_pressed_this_frame(ctx, axis_threshold, out,
capacity, &count)` fills `PonkoActionBinding` descriptions (kinds
`PONKO_ACTION_KEY`, `_MOUSE`, `_WHEEL`, `_GAMEPAD_BUTTON` and `_GAMEPAD_AXIS`) that go
straight into `ponko_action_map_set`; `count` is the full number, so a call
with a null buffer and capacity 0 sizes it. A threshold of 0 means
`PONKO_PRESS_THRESHOLD`. C++ returns `std::vector<ponko::pressed_input>`,
each with `key()`, `mouse()`, `button()`, `axis()`, `pad()` and `binding()`.

The reference game's settings screen is built on it (see
[Packaging a game](packaging.md)), and `tests/pressed_this_frame.rs` drives the
query with an input scenario, tick by tick.

## What a binding is called

`ctx.binding_label` gives the name a player knows: the letter their keyboard
has on the key (Z for `Key::W` on a French one), the button's name on the
controller they use ("Cross" or "A"), and the rest in their language. The
engine's [key-binding field](ui-widgets.md#key-binding-fields) shows the same names.

```rust
# use ponko::prelude::*;
# fn example(ctx: &mut Ctx) {
if let Some(jump) = ctx.input.actions().get("jump").and_then(|a| a.buttons().first()) {
    println!("Press {} to jump", ctx.binding_label(jump.clone()));
}
# }
```

`Action`, `ButtonBinding`, `AxisBinding`, `Axis2Binding` and `InputEvent` are
non-exhaustive: a `match` on one needs a `_` arm, so that input sources can be
added.

`ActionMap` equality compares binding configuration only, ignoring cached
edges and context-local action ids. This lets a settings screen compare a
loaded map with its edited copy. Analog bindings use ordinary float equality.
The C/C++ ABI is unchanged: digital injection still accepts a held boolean,
and JSON errors keep the existing status and engine error kind.
