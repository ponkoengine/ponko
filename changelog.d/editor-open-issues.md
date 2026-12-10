### Fixed
- Editor: **Add component** adds a component that isn't a struct with
  fields (a unit struct, or a newtype such as `struct Hp(f32)`) with an
  empty value, instead of refusing it with "invalid type: map" (#988).
