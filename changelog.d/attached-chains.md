### Fixed
- What hangs from a joint of an attached model (`AttachToJoint` on
  `AttachToJoint`: a lance in the hand of a rider on a horse) is placed in the
  same frame, whatever order they were spawned in; each link trailed one frame
  behind. Entities attached to each other in a loop stay where they are, with
  one warning.
