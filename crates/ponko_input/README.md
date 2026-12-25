# ponko_input

The input of the [Ponko](https://ponko.dev/) engine. A game doesn't depend on
this crate: `ponko` has everything in it at `ponko::input`, `ponko::actions`,
`ponko::scenario` and `ponko::ui::touch`.

- `src/input.rs` and `src/input/` are `Input`: what is held and what changed
  for keys, mouse, touch, gamepads and joysticks, typed text and IME, the names
  of the keys on the player's layout, and who plays with which device.
- `src/actions.rs` and `src/actions/` are the named actions, their bindings and
  the file they are saved in.
- `src/gamepad.rs` (gilrs), `src/gamepad_sdl.rs` (SDL 3) and
  `src/gamepad_web.rs` (the browser) read controllers and rumble them.
- `src/scenario.rs` and `src/scenario/` are input by simulation tick: scripted,
  recorded, and its file.
- `src/ui.rs` and `src/ui/` are what the UI and the input tell each other, and
  which on-screen controls a touch screen has and where they sit.

It knows no window, world of a game or UI tree. Drawing the on-screen controls
and the button prompts, running a scenario's checks and the player's words for a
key are the engine's: [src/input](../../src/input),
[src/ui/touch.rs](../../src/ui/touch.rs) and [src/scenario.rs](../../src/scenario.rs).
