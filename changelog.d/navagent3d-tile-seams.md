### Fixed
- A `d3::NavAgent` without avoidance no longer stands still when its route
  crosses a navmesh tile border at a point that falls exactly on the seam,
  for example a straight route along X or Z through a border, or one whose
  corner or destination lies on it (#797). The route now steps to that point
  on the polygon it is on. Routes that worked before are unchanged.
