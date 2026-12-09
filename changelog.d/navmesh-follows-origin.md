### Fixed
- Nav meshes follow a world origin shift (`ponko::origin::shift`, #738). The
  `NavMesh` resource keeps the coordinates it was baked in and turns
  positions at every query (`find_path`, `sample_position`,
  `set_obstacles`, the agents' step, the debug view). The shift moves every
  `NavAgent`'s destination and path and every `NavObstacle`, so agents walk
  on without planning again and nothing is baked again. Before, a nav mesh
  and its agents' plans stayed at the old coordinates.
