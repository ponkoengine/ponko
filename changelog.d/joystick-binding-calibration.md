### Added

- The controllers guide pairs the wheel example with C++: a throttle pedal bound through `ponko::joystick_binding` and a kerb effect through `ponko::force_feedback`, compiled and run by the native guide check.

### Fixed

- `AxisBinding::Joystick::saturation` documents that a saturation above 1, or one that does not exceed the dead zone, makes the binding read zero (it always did).
