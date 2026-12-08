### Changed

- `ForceFeedbackEffects`, `ExtendedForceFeedbackSupport`, `PeriodicForce`, `ForceRamp`, `origin::OriginShifted` and `terrain::LargeTerrainTile` are `#[non_exhaustive]`, so they can gain fields in a minor release. Build a force feedback request with `ForceFeedbackEffects::new(base).with_periodic(..).with_ramp(..).with_gain(..)`, `PeriodicForce::new(waveform, strength, hz)` and `ForceRamp::new(start, end, seconds)`. A custom gamepad backend builds `ExtendedForceFeedbackSupport::default().with_waveform(..).with_ramp().with_gain()`.
- A force feedback ramp's length is in seconds, like the other gameplay durations: `ForceRamp::duration_ms: u32` is now `ForceRamp::seconds: f32`, and in C `PonkoForceFeedback::ramp_ms` is now `float ramp_seconds` (same size and offset).
- These types are new since v0.2.0-rc.1 and no release has them, so this changes API that has not shipped yet. Everything in v0.2.0-rc.1 is unchanged.
