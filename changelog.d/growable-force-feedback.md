### Added

- `PeriodicForce::new(waveform, strength, hz)` and `ForceRamp::new(start, end, seconds)` describe a force feedback request's repeating force and its ramp. A ramp's length is in seconds, like the other gameplay durations.
- `PeriodicForce`, `ForceRamp`, `origin::OriginShifted` and `terrain::LargeTerrainTile` are `#[non_exhaustive]`, so they can gain fields in a minor release.
