<!-- area: Rendering -->
### Added
- `LargeTerrain::cast_ray(origin, direction, max_distance)`: a ray against
  the terrain as it is drawn (at each place the finest tile loaded there, a
  coarser one until it loads), giving a `TerrainHit` with the point where
  it's drawn and in double precision (`world`), the normal, the distance
  and the level that answered. About a microsecond a ray on a 256 km
  terrain (`terrain/pick-*` in `ponko_bench`).
- `LargeTerrain::ground_at(x, z)` (a `TerrainSample`: point, world point,
  normal, level) and `LargeTerrain::profile(from, to, &mut samples)`, the
  exact ground along a segment, with a point wherever it crosses a
  triangle's or a tile's edge, by the same rule.
- `LargeTerrain::request_region(ctx, min, max)` loads the finest tiles over
  a rectangle whether the view needs them or not, and
  `LargeTerrain::is_region_ready(min, max)` says when the answers there come
  from the finest level with no refresh on the way.
- With `physics3d`, `LargeTerrain::with_colliders(LargeTerrainColliders)`
  keeps heightfield colliders on the finest tiles round every
  `ColliderFocus` and `SquareColliderFocus`: made from the coarser tile
  until the fine one loads, made again in the update a `refresh_region`
  swaps new heights in, gone beyond every focus's keep radius.
  `LargeTerrain::collider_at(x, z)` and `LargeTerrainStats::colliders`.
- The `large_terrain` example shows a marker on the ground under the mouse
  and levels the ground with a left drag; `ponko_bench` has the
  `terrain/pick-*`, `terrain/profile-1km`, `terrain/drag-flatten`,
  `terrain/drag-flatten-colliders`, `terrain/collision-mesh-65` and
  `terrain/fly-fast` benchmarks.

### Changed
- `LargeTerrain::refresh_region` rebuilds only the tiles that read a height
  (with the ring beyond their edges) or a colour pixel inside the rectangle,
  instead of every loaded tile over it at every level: a 40 m crater on the
  guide's 256 km terrain builds 7 tiles instead of 12, and swaps in after
  6.3 ms instead of 11.4 ms (p50, headless, M4 Max).
- `LargeTerrain` colour images carry their mipmaps, made on the worker
  threads in linear light, so uploading a tile makes no mipmap passes on
  the game's thread: in the example's fast flight (6.8 km/s, four uploads a
  frame) the terrain update dropped from 1.84 to 1.22 ms (p50) and from
  2.48 to 1.81 ms (p99).
