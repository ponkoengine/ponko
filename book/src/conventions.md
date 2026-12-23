# Conventions

<!-- Maturity: not a feature. What names and numbers mean everywhere. -->

These hold in the whole engine, in Rust, C and C++, in levels and in the
editor, so what you learn in one place is true in the next.

| | 2D | 3D |
|---|---|---|
| Units | pixels | meters |
| Axes | x right, **y down** | x right, **y up**, forward is -z |
| A positive turn | clockwise on the screen | counter-clockwise, looking against the axis |
| Position of a body or a picture | its middle | its middle; the feet of a `d3::Character` |

- **Time is in seconds**, speeds are per second. A softness is a half-life: after
  that long, half of the way is left. What counts milliseconds ends in `_ms`.
- **Angles are in radians.** Where degrees are the usual measure (the size of the
  sun in the sky), the name ends in `_degrees`. A place on a planet (`LatLon`) is
  in degrees, as on any map.
- **Sizes are whole**: a box of `size` 2 is 2 wide, and a `height` is from end to
  end, round ends included. What is measured from the middle says so: a `radius`,
  a `range` (how far a light reaches), a cone's `outer_angle` (from its middle to
  its edge).
- **`scaled(2.0)`** is twice as large, **`stretched(size)`** has its own factor for
  each axis. Both set the scale, and `rotated` the turn; they don't add to it.
- **Window sizes are in logical pixels**, as large on every display. The few
  numbers in real pixels say `physical`.
- **Order of arguments**: where, then which way, how far, what may be hit
  (`cast_ray(origin, direction, max_distance, filter)`), and `(height, radius)`.
- **The same thing has the same name** in `ponko::d2` and `ponko::d3`: `Transform`,
  `Collider`, `Character`, `Physics`. In C they end in nothing and in `3d`.
- **`None` is "not there"**, an `Error` is "it failed" and says what to do.
