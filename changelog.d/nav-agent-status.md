### Breaking changes
- `NavMesh::find_path` returns a `Result`.
  Its error is a `ponko::nav::NavPathError`: `NoRoute`, or `SearchLimit` when
  the search gave up at 8192 polygons and there may be a way.
  Instead: match on the `Result`, or call `.ok()` for the `Option` it was.
  Before:
  ```rust
  if let Some(corners) = nav.find_path(from, to) {
      walk(corners);
  }
  ```
  After:
  ```rust
  if let Ok(corners) = nav.find_path(from, to) {
      walk(corners);
  }
  ```

### Added
- 3D navigation agents say how they are getting on: `NavAgent::status()`
  (idle, moving, arrived, no route or invalid settings), `velocity()` and
  `remaining_distance()`; `ctx::nav_state` in C++ and
  `ponko_ctx_nav_agent_state` in C.
- C and C++ path searches tell "no route" from "the search gave up": the
  `result` argument of `ctx::navmesh_find_path` and `nav_view::find_path`,
  and `ponko_ctx_navmesh_find_path_ex` and `ponko_nav_view_find_path_ex`.
