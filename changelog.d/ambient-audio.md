<!-- area: Audio -->
### Added
- Ambient emitters for large worlds (feature `3d`): `ctx.audio.add_ambient(AmbientEmitter::new(sound, shape))`
  registers a looping sound at absolute `DVec3` positions, as a point, a line or polyline (a river, a
  coast) or a box (a forest, a town). It takes no voice and no decoding until the listener is within its
  `max_distance`; the voice limits then rank it with the other sounds. A 256 m grid lists each emitter in
  the cells it is heard from, so a frame's cost follows the emitters near the listener, not the total:
  10,000 emitters over 40 x 40 km cost 0.00046 ms a frame (0.70 ms as entity sources), 100,000 cost
  0.0027 ms (18 ms). Areas are heard from their nearest point; the listener is placed through the world
  origin, so emitters stay exact 1,000 km out and need nothing on an origin shift. With
  `remove_ambient`, `set_ambient_shape`, `set_ambient_settings`, `set_ambient_priority`, `ambient`,
  `ambient_heard` (nearest point, distance, gain, pan and voice) and `ambient_stats`.

### Fixed
- A voice going virtual (over the voice limits) or stopped with `stop` ended at once, with a click: its
  track was dropped before its fade-out ran. It now fades out over 10 ms, and a voice heard again from
  the middle of its sound (back from virtual, or stealing a voice) fades in over 10 ms.
