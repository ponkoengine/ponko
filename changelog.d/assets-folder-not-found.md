### Changed
- A missing asset's message says why each folder is searched (next to
  `Cargo.toml`, next to the program, in the app bundle, in the working
  directory) and which of them don't exist. When none exists, a hint says
  the game was likely started from another folder and how to fix it (start
  it where `assets/` is, put `assets/` next to the program, or, under
  `cargo run`, make it next to `Cargo.toml`).
