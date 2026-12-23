### Fixed
- A crossfade that interrupts another one starts from the pose on screen, in
  2D and 3D alike. 2D skeletons snapped to one of the two clips of the running
  fade. The 3D `Animator` started from the finished pose, so an additive layer
  (and what a game adds after the update) counted twice for a moment; it now
  starts from the base pose, also for morph weights.
- 2D attachments, visibility, colors, draw order and IK bend directions change
  over half way through a crossfade, as the guide says, not on its first frame.
