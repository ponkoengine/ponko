# Input: keyboard, mouse, gamepads

> **Maturity: [tested](maturity.md).** Game: Coin Dash and Ember Hop read
> keys, the mouse and gamepads, with scripted input. Tests:
> `tests/input_recording.rs`, `tests/pressed_this_frame.rs`,
> `tests/ui_fed_input.rs`. Platforms: Linux, macOS and Windows, headless (the
> workspace tests in the list of checks). Graphics: not involved. Missing: a
> recorded run with real devices: the smoke runs script their input.

Input is read from `ctx` in any system. Every kind works the same way:
`_down` while held, `_pressed` on the frame it went down, `_released` on the
frame it came up. A tap shorter than a frame still shows up as pressed and
released.

**Start with actions.** Name what the player can do and bind keys and
controller buttons to it once; the game then reads the name, works with a
controller from the first day and can offer rebinding later:

```rust
# use ponko::prelude::*;
fn setup(ctx: &mut Ctx) {
    let mut map = ActionMap::default();
    map.move2d("move"); // WASD, arrow keys, left stick and d-pad
    map.button("jump", (Key::Space, GamepadButton::South));
    ctx.input.set_actions(map);
}

fn walk(ctx: &mut Ctx) {
    let direction = ctx.input.action_axis2("move"); // at most 1 long, y down
    if ctx.input.action_pressed("jump") { /* ... */ }
#   let _ = direction;
}
```

[Named input actions](actions.md) has the rest. This chapter is about the
devices themselves, for tools, prototypes and what actions don't cover.

### Presses in simulation systems

[Simulation systems](systems.md) run on their own clock: a frame runs no tick
on a 144 Hz screen now and then, and several on a slow one. A press or a
release is still **one** event: simulation systems see it in exactly one
tick, frame systems in exactly one frame. So a jump can be read right where
it happens, in a simulation system, at any frame rate:

```rust
# use ponko::prelude::*;
fn jump(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Space) {
        // once per press
    }
}
```

The same holds for everything that means "since last time": actions,
gamepads, joysticks, gestures, the wheel, `mouse_delta()`, `mouse_motion()`
and `typed_text()`. In a simulation system, "this frame" in their
documentation reads "since the last tick".

- **After a pause** (`ctx.time.pause()`), the next tick sees how the pause
  ended: a key still held is pressed, one let go is released. What was
  pressed and let go in between belonged to the pause menu and isn't seen, so
  a click on "Resume" doesn't fire a shot. Frame systems see it all.
- **A press the UI used** is not the game's too. The Space, the gamepad
  button or the click that chose "Resume" or closed a dialog reads as up in
  simulation systems until it is let go and pressed again, so the hero
  doesn't jump when the menu closes, however the game paused. Frame systems
  see the button as it is: ask `ctx.ui.wants_keyboard()` and
  `ctx.ui.wants_pointer()` there. What the UI had no use for (a direction
  that is held, a key no screen reads) goes on to the game.
- **A system that runs every n ticks** ([`.every(n)`](sim-clock.md#doing-work-less-often))
  sees only the presses of the ticks it runs in. Read presses in a system
  that runs each tick.

So the rules of a game can ask for its [actions](actions.md) themselves, and a
test plays them by pressing keys ([Headless runs and testing](headless.md)).
Nothing has to be read in a frame system and kept for the next tick. A
resource (or a component) with the player's wishes in between is worth having
when they don't always come from this machine's keys:

- **over a network:** every player's input is sent and arrives for a tick. The
  [rollback](rollback.md) session has an input type for exactly that;
- **a computer player:** its system writes the same `Wish { walk, jump }` on
  its character that yours writes from the actions, and the rules move
  both characters alike;
- **a recording of your own**, such as the ghost of the best lap.

## Keyboard

```rust
# use ponko::prelude::*;
# fn update(ctx: &mut Ctx, pos: &mut Vec2) {
if ctx.input.key_down(Key::Right) { pos.x += 200.0 * ctx.time.dt(); }
if ctx.input.key_pressed(Key::Space) { println!("jump"); }
# }
```

Keys are named by their **position** on a US keyboard: `Key::W` is the key
above `S` on every layout, so WASD controls stay in place for AZERTY and
Dvorak players too. In C++: `ctx.key_down(PONKO_KEY_RIGHT)`.

Prompts should show what is printed on the key instead: `Key::W` reads `Z`
on a French keyboard. `ctx.input.key_labels().label(Key::W)` gives that
label and `ctx.input.key_labels_changed()` says when to redraw. The labels
follow the player's layout on Windows and macOS, on Linux under X11 and
Wayland (the active xkb layout, as the player switches), and in browsers
with the Keyboard Layout Map (Chromium-based, secure pages); elsewhere in a
browser they are learned from the keys pressed. From C:
`ponko_ctx_key_label`; C++: `ctx.key_label(PONKO_KEY_W)`. The controllers
chapter has the details: [Key labels follow the keyboard
layout](controllers.md#key-labels-follow-the-keyboard-layout).

## Mouse

- `ctx.input.mouse_pos()`: in window pixels; `ctx.mouse_world()`: through the
  [camera](camera-ui.md), in world units.
- `ctx.input.mouse_down(MouseButton::Left)` (and `_pressed`, `_released`).
- `ctx.input.mouse_delta()` since the last frame (or tick), and `ctx.input.mouse_wheel()`.
- `ctx.ui.wants_pointer()`: `true` over a UI panel or the
  [inspector](inspector.md), and through a drag that began on one, so a
  click on a button doesn't also act in the world; `ctx.ui.wheel_consumed()`
  when the wheel went to the UI, and `ctx.ui.wants_keyboard()` while a text
  field types (see [who has the pointer](ui.md#who-has-the-pointer-the-keyboard-and-the-wheel)).

### Looking around

A camera the player turns needs two lines: ask for the mouse once, and let the
[camera rig](3d-camera.md#camera-rigs) read whatever the player uses.

```rust
use ponko::d3::FirstPersonCamera;
# ctx.world.insert_resource(FirstPersonCamera::default());

ctx.input.capture_mouse(true); // once, in setup

// every frame:
ctx.world.resource_mut::<FirstPersonCamera>().look_input(&ctx.input);
```

`look_input` takes the mouse, the action `"look"` (the right stick, if the
game has no such action), a finger dragged over the screen, and the
controller's gyro if the player turned it on. A stick turns by time, so it is
as fast at 30 frames a second as at 144; it is fine near the middle, and held
at its edge for a moment it turns faster, to look behind. `look_input_for`
takes one player's devices only, for a split screen.

`capture_mouse(true)` is a wish. While a screen of the UI is open (a menu, an
inventory; not a HUD), the console or the inspector is open, or the window is in
the background, the cursor is free and the rig stands still. When the last one
closes, the mouse is caught again. `ctx.input.mouse_captured()` says which. A
browser gives the mouse only for a click, so there the first click on the game
catches it.

How fast it turns, and which way, is up to the player. With [player
settings](player-settings.md) it is kept with the rest:

```rust
use ponko::input::LookSettings;

ctx.settings.set_look(LookSettings {
    mouse: 1.4,           // 1 is the rig's own speed
    invert_stick_y: true, // the mouse has its own switch
    ..ctx.input.look
});
```

`ctx.input.look` is what holds now: the player's, or the game's own that was put
there. It is plain data, for a game that saves its settings itself.

A shot moves the view with `rig.kick(up, back_seconds)`: half of it comes back by
itself, the player brings back the rest.

For a camera of your own, `ctx.input.mouse_motion()` is how far the mouse moved in
raw device units (+y is down), also while it is captured. Give a stick to the
rigs' `look_rate(rate, dt)`, in radians per second.

C++: `ctx.capture_mouse(true)`, `rig.look_input(ctx)`, `ctx.set_look(...)`,
`rig.kick(...)`. [3D physics](physics3d.md) has a walker that uses them.

## Touch

Fingers on a touch screen, the gestures they make (taps, swipes, pinches)
and on-screen sticks and buttons have their own chapter:
[Touch: gestures and on-screen controls](touch.md).

## Gamepads

Xbox, PlayStation, Switch and most other controllers work, plugged in or
over Bluetooth, and can come and go while the game runs.
`ctx.input.gamepads()` lists the connected ones. Each keeps its **slot** while
connected (`pad.slot()`: 0 is player one). A pad that is unplugged gets the
same slot back when it returns, and a new pad takes the lowest free slot
nobody is waiting for. Rumble, button prompts, gyro and assigning players
are in [Controllers](controllers.md).

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/gamepad.rs:gamepad}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:gamepad}}
```

</div>
</div>

Buttons are named by position, so a game's controls mean the same on every
brand:

| `GamepadButton` | Xbox | PlayStation | Nintendo |
|---|---|---|---|
| `South` | A | Cross | B |
| `East` | B | Circle | A |
| `North` | Y | Triangle | X |
| `West` | X | Square | Y |
| `LeftBumper` / `RightBumper` | LB / RB | L1 / R1 | L / R |
| `LeftTrigger` / `RightTrigger` | LT / RT | L2 / R2 | ZL / ZR |
| `Select` / `Start` | View / Menu | Share / Options | Minus / Plus |
| `LeftStick` / `RightStick` | stick clicks | L3 / R3 | stick clicks |
| `DPadUp`, `DPadDown`, `DPadLeft`, `DPadRight` | d-pad | d-pad | d-pad |

Sticks and triggers are axes:

- `ctx.input.gamepad_stick(pad, GamepadStick::Left)` is a `Vec2` from `-1` to `1`,
  **y down** like screen coordinates, so adding it to a position moves that
  way. Small wobbles around the center read as zero.
- `ctx.input.gamepad_axis(pad, GamepadAxis::RightTrigger)` goes from `0` (released)
  to `1` (fully pulled): use it for throttles and charge-ups. The triggers
  also count as buttons once pulled past halfway.

`examples/gamepad.rs` gives every connected pad its own crab:
`cargo run --example gamepad`.

Gamepads need the `gamepad` cargo feature, on by default. Without it, or in
[headless runs](headless.md), `ctx.input.gamepads()` is empty unless a test
installs a backend such as `FakeGamepads` ([Controllers](controllers.md)). On Linux, building
it needs the udev headers (`sudo apt-get install libudev-dev`).

## What was just pressed

`ctx.input.pressed_this_frame()` lists every key, mouse button, gamepad button
and gamepad axis that went down this frame, as bindings an `ActionMap`
accepts: the query behind a rebinding screen. See
[Named input actions](actions.md#rebinding-screens-what-was-just-pressed).

## Feeding synthetic button input

Use the named held state when feeding headless tests or replay input:

```rust
# use ponko::prelude::*;
use ponko::actions::{ButtonState, InputEvent};
use ponko::input::{Gamepad, GamepadButton};
# fn example(ctx: &mut Ctx) {
ctx.input.feed(InputEvent::key(Key::Space, ButtonState::Held));
ctx.input.feed(InputEvent::mouse(MouseButton::Left, ButtonState::Released));
let pad = Gamepad::from_slot(0).unwrap();
ctx.input.feed(InputEvent::gamepad_button(pad, GamepadButton::South, ButtonState::Held));
# }
```

`Held` persists until `Released` (or focus/device loss). The transition to
held generates one press; repeated `Held` events do not repeat it. A frame
system sees the press in that frame, a simulation system in the next tick,
while held state remains. A press and release within one frame are both seen. The existing boolean event variants
remain available (`true` means held). `InputEvent` supports `PartialEq` for
sequence assertions; axis values use ordinary float equality, so NaN is unequal
to itself. In C/C++, the existing input injection calls keep their boolean
held arguments and behave the same.
