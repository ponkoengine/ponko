### Fixed
- Animation events at the edges of a clip are no longer lost, in 3D
  (`Animator`) and 2D (`skeleton2d::Skeleton`). An event at time 0 fires as the
  clip or state is entered at its start, not only when a loop wraps, so it also
  works in a clip played once. The events a state crosses up to a transition's
  exit time arrive before the events of the state it moves to, where the last
  ones were dropped depending on the frame rate. 2D physics keys that reset the
  springs at a clip's start work the same way.
