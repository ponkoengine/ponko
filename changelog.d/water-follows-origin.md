### Fixed
- Water bodies follow a world origin shift (`ponko::origin::shift`, #738).
  At its next `update` a `Water` moves its centre and keeps its Gerstner
  waves, spectrum field, ripples, wind detail, foam and caustics where they
  were on the ground, so the shifted water draws as the same water at the
  origin. It builds its surface and underwater shaders again once. Before,
  a water body stayed at its old coordinates.
