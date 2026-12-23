<!-- area: Development and releases -->
### Fixed
- A game made with `ponko package` no longer holds the path of the home folder
  it was built in, and so the account's name (over a thousand times in the 2D
  template). Cargo's home, the toolchain, the project and local crates get
  short names (`/cargo`, `/rust`, `/my_game`); panics and crash reports still
  name files and lines. The command's flags are added to those in `RUSTFLAGS`
  and `.cargo/config.toml`, also with `--web --threads`, which used to drop
  `build.rustflags`.
