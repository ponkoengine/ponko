### Fixed
- A press or a release read in a simulation system is seen in exactly one tick,
  at any mix of frame and tick rate. On a screen faster than the simulation
  some presses were lost, on a slower one a press was seen several times.
  `key_pressed`, `mouse_pressed`, gamepad, joystick and action queries,
  `pressed_this_frame`, gestures, the wheel, mouse movement and typed text all
  count from the last tick there. Frame systems see them in one frame, as
  before.
- Input a frame system feeds reaches the next tick's simulation systems, in
  headless runs too, and a recording puts it on that tick.
- The keys an input scenario lets go when it ends read as released in the next
  tick.
- A rollback session that waits for the other players keeps the presses made
  meanwhile for the next tick, and a tick it runs again doesn't see them a
  second time. A waiting tick no longer counts as one of an input scenario's.

### Changed
- After `ctx.time.pause()`, the next tick sees what is different from the last
  one: a key still held is pressed, one let go is released. What was pressed and
  let go during the pause isn't seen, so a click on "Resume" is no click in
  the world.
