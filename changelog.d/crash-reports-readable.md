<!-- area: Development and releases -->
### Added
- `ponko package` keeps the program's symbols in `<package>-symbols/` beside the
  package (a dSYM, the program and its PDB, or the unstripped program): they
  turn the offsets in a player's crash report into functions, files and lines.
  The program that ships is stripped as before. `--no-symbols` leaves them out;
  the guide shows how to read a report with them.
### Fixed
- Every frame of a panic's crash report has its module and offset, as those of
  native crashes do. In a stripped game all frames used to read
  `__mh_execute_header` on macOS, which nobody could translate.
- The 2D and 3D templates set an app id and the game's version, so a packaged
  game saves its crash reports. A windowed game with crash reports on and no
  app id says once that they can't be saved.
