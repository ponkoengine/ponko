### Breaking changes
- `ButtonBinding::Gamepad`, `AxisBinding::Gamepad` and `Axis2Binding::Gamepad` take a `GamepadSelector` as `pad`.
  Saved action maps load as before.
  Instead: use `GamepadSelector::Any` in a single-player game,
  `GamepadSelector::Player(n)` in local multiplayer, or `pad.into()` for one
  slot as before.
  Before:
  ```rust
  ButtonBinding::Gamepad { pad: Gamepad::from_slot(0).unwrap(), button: GamepadButton::South }
  ```
  After:
  ```rust
  ButtonBinding::Gamepad { pad: GamepadSelector::Any, button: GamepadButton::South }
  ```

### Added
- Gamepad bindings can read any connected pad (`GamepadSelector::Any`, C
  `PONKO_PAD_ANY`, C++ `ponko::any_gamepad`) or the pad a player holds
  (`GamepadSelector::Player`, C `PONKO_PAD_PLAYER + n`, C++
  `ponko::player_gamepad(n)`). `Action::for_pad` takes them too.

### Fixed
- A single-player game keeps its gamepad input when the player swaps to
  another controller: the examples and the guide bind any pad, not slot 0.
