### Fixed
- Things attached to a 3D physics body (`Attached3D`: a turret, a weapon, a
  hat) are drawn with the body's blend between two physics steps. They no
  longer jitter against it by up to one step of travel.
- A 3D body that falls asleep is at its stepped pose in that tick, not at the
  blend it was last drawn at.
