### Changed
- A plugin added before a plugin it depends on fails startup with a message
  that says whether the game adds the dependency later ("move the
  `.plugin(...)` call that adds `Physics` above the one that adds
  `Vehicles`") or never ("add `Physics` with `.plugin(...)` before the call
  that adds `Vehicles`"), instead of "add `Physics` first" for both.
