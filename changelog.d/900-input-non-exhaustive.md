<!-- area: UI, text and input -->
### Breaking changes
- `ForceFeedback`, `ForceFeedbackSupport`, `Vibration`, `JoystickInfo`, `GamepadInfo`, `Rumble` and `MotorLevels` are `#[non_exhaustive]`.
  They shipped with public fields and no room to grow: force feedback gains a repeating force, a ramp and a gain in this release, and device info and rumble will take more fields (a battery level, haptic patterns). Reading fields works as before; struct literals and `..Default::default()` outside Ponko no longer compile. `Vibration::new`, `MotorLevels::new` and `MotorLevels::triggers` and one setter per `ForceFeedback` effect are new. The names stay: `Rumble` is a gamepad's request, `MotorLevels` its read-back, and `Vibration` a joystick's force-feedback shake with a rate. The C structs (`PonkoForceFeedback`, `PonkoJoystickInfo`, ...) and C++ are unchanged.
  Instead: build them with their constructors and setters: `ForceFeedback::OFF.spring(..)`, `ForceFeedbackSupport::default().with_spring()`, `Vibration::new(strength, hz)`, `JoystickInfo::new(name)`, `GamepadInfo::new(name)`, `Rumble::new(strong, weak)`, `MotorLevels::new(strong, weak).triggers(left, right)`.
  Before:
  ```rust
  use ponko::input::{ForceFeedback, ForceFeedbackSupport, MotorLevels};
  let ff = ForceFeedback { spring: 0.6, damper: 0.2, ..ForceFeedback::OFF };
  let support = ForceFeedbackSupport { spring: true, ..Default::default() };
  let levels = MotorLevels { strong: 1.0, ..Default::default() };
  ```
  After:
  ```rust
  use ponko::input::{ForceFeedback, ForceFeedbackSupport, MotorLevels};
  let ff = ForceFeedback::OFF.spring(0.6, 0.0).damper(0.2);
  let support = ForceFeedbackSupport::default().with_spring();
  let levels = MotorLevels::new(1.0, 0.0);
  # let _ = (ff, support, levels);
  ```

### Added
- `ForceFeedback` holds a repeating force, a ramp and a gain (`periodic`, `ramp`, `gain`) next to the directional effects, so one request to `Input::set_force_feedback` covers everything a joystick plays. `ForceFeedback::OFF` resets the gain too.
- `ForceFeedbackSupport` has the waveform, ramp and gain flags (`sine`, `square`, `triangle`, `sawtooth_up`, `sawtooth_down`, `ramp`, `gain`) and `supports_waveform`. A backend reports them in `JoystickInfo::force_feedback` when the joystick connects, and `ForceFeedbackSupport::any` counts the waveforms and the ramp as effects.

### Changed
- `ForceFeedback::clamped` drops a spring centre without a spring.
