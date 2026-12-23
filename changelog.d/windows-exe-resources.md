<!-- area: Development and releases -->
### Added
- `ponko package` puts the game's icon, name and version into a Windows
  `.exe`: Explorer, the taskbar, the window and the file's Properties show
  them. An icon or version the game's own build script made is kept. The loose
  `icon.png` is no longer in Windows packages.
### Fixed
- A game made with the 2D or 3D template no longer opens a console window
  beside it on Windows (release builds). It still prints in the terminal it is
  started from, or into a file or pipe, and its crash reports keep the log when
  it is started from Explorer. `ponko package` says when a windowed game would
  open one, and the line that stops it.
