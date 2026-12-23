### Added
- An action is bound in one line, without naming an enum's fields:
  `map.button("jump", (Key::Space, GamepadButton::South))`,
  `map.axis("walk", ([Key::A, Key::D], GamepadAxis::LeftStickX))`,
  `map.axis2("aim", GamepadStick::Right)` and `map.move2d("move")` (WASD, the
  arrow keys, the left stick and the d-pad). Gamepad sources read any
  controller. `Action::button`, `axis`, `axis2` and `move2d` make the same for
  `ctx.input.set_action`, and `ButtonBinding`, `AxisBinding` and
  `Axis2Binding` convert from keys, buttons, sticks and gestures. C++ has the
  same four methods on `action_map` (#1323).
- Gamepad buttons can drive an axis: `AxisBinding::Buttons` and
  `Axis2Binding::Buttons`, for the d-pad. C: `PONKO_ACTION_GAMEPAD_BUTTONS` and
  `PONKO_ACTION_GAMEPAD_BUTTONS2`; C++: `action_binding::buttons` and `dpad`.

### Changed
- Projects from `ponko new` read named actions instead of keys, so a new game
  works with a controller from the start.
