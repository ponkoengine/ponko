<!-- area: Assets, scenes and saves -->
### Fixed
- Moving a type to another module no longer breaks the saves that name it
  inside another type: `State<my_game::screens::Screen>` is now reflected as
  `State<Screen>`. Saves, scenes and migrations with the old name keep working.

### Breaking changes
- Reflected names have no module paths inside generics.
  Two types that differ only in an inner path clash when both are reflected.
  Instead: use the short name where code spells one out; the old one is still
  found.
  Before:
  ```rust
  world.reflected_resources().contains(&"State<my_game::screens::Screen>");
  ```
  After:
  ```rust
  world.reflected_resources().contains(&"State<Screen>");
  ```
