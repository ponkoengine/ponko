<!-- area: UI, text and input -->
### Breaking changes
- `ForceFeedbackEffects` is folded into `ForceFeedback`, and `Input::set_force_feedback_effects` is removed.
  `ForceFeedback` now holds the repeating force, the ramp and the gain (`periodic`, `ramp`, `gain`) next to the directional effects, so one request and one setter cover everything a joystick plays, as before 0.2.1. `GamepadBackend::set_force_feedback_effects` is removed too: a backend gets the whole request in `set_force_feedback`. `ForceFeedback::OFF` also resets the gain, as `ForceFeedbackEffects::OFF` did. A spring centre without a spring is now dropped by `ForceFeedback::clamped`, as the effects request already did.
  Instead: build a `ForceFeedback` from `ForceFeedback::OFF` and its setters (`spring`, `damper`, `periodic`, `ramp`, `gain`, ...) and pass it to `Input::set_force_feedback`.
  Before:
  ```rust
  use ponko::input::{ForceFeedback, ForceFeedbackEffects, ForceRamp, ForceWaveform, PeriodicForce};
  let kerb = ForceFeedbackEffects::new(ForceFeedback { spring: 0.3, ..ForceFeedback::OFF })
      .with_periodic(PeriodicForce::new(ForceWaveform::Square, 0.15, 20.0))
      .with_ramp(ForceRamp::new(0.0, 0.4, 0.25))
      .with_gain(0.5);
  ctx.input.set_force_feedback_effects(wheel, kerb);
  ```
  After:
  ```rust
  use ponko::input::{ForceFeedback, ForceRamp, ForceWaveform, PeriodicForce};
  # let wheel = ponko::input::Joystick::from_slot(0).unwrap();
  let kerb = ForceFeedback::OFF
      .spring(0.3, 0.0)
      .periodic(PeriodicForce::new(ForceWaveform::Square, 0.15, 20.0))
      .ramp(ForceRamp::new(0.0, 0.4, 0.25))
      .gain(0.5);
  ctx.input.set_force_feedback(wheel, kerb);
  ```
- `ExtendedForceFeedbackSupport` is folded into `ForceFeedbackSupport`, and `Input::extended_force_feedback_support` and `GamepadEvents::joystick_extended_force_feedback` are removed.
  `ForceFeedbackSupport` now has the waveform, ramp and gain flags (`sine`, `square`, `triangle`, `sawtooth_up`, `sawtooth_down`, `ramp`, `gain`), and `supports_waveform`. A backend reports all of them once, in `JoystickInfo::force_feedback` when the joystick connects. `ForceFeedbackSupport::any` counts the waveforms and the ramp as effects.
  Instead: read `joystick_info(joystick).force_feedback`; a backend builds it with `ForceFeedbackSupport::default()` and the `with_*` methods.
  Before:
  ```rust
  # use ponko::input::ForceWaveform;
  let square = ctx.input.extended_force_feedback_support(wheel).supports_waveform(ForceWaveform::Square);
  ```
  After:
  ```rust
  # use ponko::input::ForceWaveform;
  # let wheel = ponko::input::Joystick::from_slot(0).unwrap();
  let square = ctx
      .input
      .joystick_info(wheel)
      .is_some_and(|info| info.force_feedback.supports_waveform(ForceWaveform::Square));
  # let _ = square;
  ```
- `ForceFeedback`, `ForceFeedbackSupport`, `Vibration`, `JoystickInfo`, `GamepadInfo`, `Rumble` and `MotorLevels` are `#[non_exhaustive]`.
  They shipped with public fields and no room to grow: force feedback already outgrew itself once (the `Extended`/`Effects` twins above), and device info and rumble will take more fields (a battery level, haptic patterns). Reading fields works as before; struct literals and `..Default::default()` outside Ponko no longer compile. `Vibration::new`, `MotorLevels::new` and `MotorLevels::triggers` and one setter per `ForceFeedback` effect are new. The names stay: `Rumble` is a gamepad's request, `MotorLevels` its read-back, and `Vibration` a joystick's force-feedback shake with a rate. The C structs (`PonkoForceFeedback`, `PonkoJoystickInfo`, ...) and C++ are unchanged.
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
