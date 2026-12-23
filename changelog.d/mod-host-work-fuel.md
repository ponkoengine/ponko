### Breaking changes
- `CodeLimits` has two more fields, `entities_per_call` and `entities_alive`.
  They limit the entities a code mod spawns (1000 and 10 000 by default);
  past them `spawn_prefab` answers `REFUSED_LIMIT` (-4).
  Instead: end a `CodeLimits` literal with `..CodeLimits::default()`.
  Before:
  ```rust
  let limits = CodeLimits { fuel_per_call: 1_000_000, memory_bytes: 1 << 20 };
  ```
  After:
  ```rust
  # use ponko::mods::CodeLimits;
  let limits = CodeLimits { fuel_per_call: 1_000_000, memory_bytes: 1 << 20, ..CodeLimits::default() };
  ```

### Changed
- Code mods: a host function costs fuel for the work it does (bytes logged,
  values read or written, entities spawned), so `CodeLimits::fuel_per_call`
  limits a call's time whatever the mod spends it on. A mod that calls the
  host thousands of times in one call may need more fuel.
- The prefabs a code mod's call spawned go again when the call fails.
