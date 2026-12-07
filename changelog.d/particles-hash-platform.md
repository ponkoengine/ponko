### Fixed
- The 3D particles' "defaults change nothing" test passes on Linux: it compares the settings
  with the default's run on every platform and checks the hash recorded before directions
  and turbulence existed only on macOS on Apple silicon, where it was recorded.
