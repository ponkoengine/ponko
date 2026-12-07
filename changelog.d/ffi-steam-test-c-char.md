### Fixed
- The C library's tests with the `steam` feature (`cargo test -p ponko_ffi --features steam`,
  `cargo clippy -p ponko_ffi --all-features`) compile on Arm Linux, where `c_char` is unsigned.
