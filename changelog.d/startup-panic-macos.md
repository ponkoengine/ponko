### Fixed
- A panic in setup in a window (a `load_*` call that finds no file in
  `assets/`, for example) no longer aborts the process on macOS with "panic
  in a function that cannot unwind" and a backtrace. The windowed loop
  catches a panic at the edge of each event-loop callback, stops the loop
  and carries the panic on from `Game::run`: the game's message is printed
  once and the process exits with code 101, as on Linux and Windows
  (issue #939).
