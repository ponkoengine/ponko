<!-- area: API and crate layout -->
### Breaking changes
- The statistics and report structs the engine fills in are `#[non_exhaustive]`: `net::ClientStats`, `PeerStats`, `PredictionStats`, `InputStats`, `MessageStats`, `LockstepStats` and `net::lobby::RoomInfo`; `perf::PerfReport`, `FrameStats`, `RenderReport`, `SystemReport`, `ScopeReport`, `AllocReport` and `PassReport`; `render::RenderStats`; `scenario::ScenarioReport`; and `ponko_unity::Report`.
  A report that gains a number is the most common kind of growth, and without the attribute every such addition would break. Games only read these: reading fields and matching with `..` work as before. Only code that builds one by hand (a test, a fake) changes. A saved `PerfReport` (`PONKO_BENCH_REPORT`, `PerfReport::to_json`) now loads even when it lacks fields a later release added: those take their defaults.
  Instead: start from `default()` and assign the fields you need. A lobby server or a test makes a room with `RoomInfo::new(code, members, size)` and `with_meta`. `ScenarioReport` is only made by the engine.
  Before:
  ```rust
  # use ponko::perf::{PassReport, RenderReport};
  let render = RenderReport { gpu_passes: vec![PassReport { name: "opaque".into(), ms: 3.0 }], ..Default::default() };
  ```
  After:
  ```rust
  # use ponko::perf::{PassReport, RenderReport};
  let mut pass = PassReport::default();
  pass.name = "opaque".into();
  pass.ms = 3.0;
  let mut render = RenderReport::default();
  render.gpu_passes = vec![pass];
  ```
