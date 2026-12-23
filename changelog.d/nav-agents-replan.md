### Changed
- 3D navigation agents plan again only when an obstacle change can affect their
  route: a polygon on it closed or was carved again, or one opened that could
  make it shorter. Before, any change of any obstacle made every agent plan.

### Fixed
- 3D navigation agents keep their speed when they plan again. An agent whose
  destination moved every tick, or any agent while an obstacle anywhere in the
  level moved, crawled at a tick's worth of acceleration; crowd agents
  (`avoidance`) also stopped when an obstacle changed or the crowd grew.
- Crowd agents go back to where a rolled-back world has them; the crowd went on
  from where they were before the rollback.
