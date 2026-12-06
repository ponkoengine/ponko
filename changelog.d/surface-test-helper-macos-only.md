### Fixed
- The lint and test builds with `-D warnings` (`cargo clippy --workspace --all-targets`,
  `cargo test --workspace`, the MSRV check) compile on Linux and Windows again: the
  GPU tests' surface helper, used only by a macOS test, is now compiled on macOS alone.
