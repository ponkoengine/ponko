### Fixed
- Root motion follows a clip that turns while it moves. The clip's turn was
  applied twice, once through its bent path and once through the entity, so a
  "walk and turn left" went round a curve twice as sharp, sliding sideways.
  `RootMotion::position` is now relative to the way the model faced at the
  start of the update, also across loops and when a clip's root starts at
  another yaw than the rest pose. Yaw is measured from the rest pose too, so
  it is right for root joints whose own z axis points up and through a roll.
