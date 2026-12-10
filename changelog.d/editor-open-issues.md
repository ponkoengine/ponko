### Fixed
- Editor: **Add component** adds a component that isn't a struct with
  fields (a unit struct, or a newtype such as `struct Hp(f32)`) with an
  empty value, instead of refusing it with "invalid type: map" (#988).
- Editor: undoing a parent link puts the child's transform back to the
  bit, and the parents' children lists as they were: no float drift, no
  empty `Children` left on the parent, and a child unlinked and brought
  back keeps its place among its siblings (#983).
