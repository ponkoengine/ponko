<!-- area: C and C++ -->
### Fixed
- On macOS, a C or C++ game linked to a library from `cargo build -p
  ponko_ffi` loads the copy shipped next to it. The library named its own
  path inside `target/`, so the game ran only on the machine that built it.
  It is `@rpath/libponko_ffi.dylib` now, as in the release archives.
