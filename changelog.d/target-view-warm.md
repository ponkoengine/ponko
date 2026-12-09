<!-- area: Rendering -->
### Added
- `TargetCamera::collect_only` (and `with_collect_only`): a target camera pushed with it set is
  collected but not drawn, so its view stays up to date with the world. A
  game whose target camera switches on later (a planar reflection whose
  surface comes into view) keeps it warm this way from loading on, and the
  frame it shows no longer collects its view from scratch.

### Changed
- Target cameras' model collections follow the world's changes as the main
  view's does (they look only at the models written since their last frame),
  also across the few frames a camera on a cadence skips: a target camera
  drawing every frame or every few frames costs less on the CPU.
