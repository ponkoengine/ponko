<!-- area: Development and releases -->
### Fixed
- `ponko package` looks for what it needs before it builds: a missing Rust
  target (with the `rustup target add ...` line to run), `wasm-bindgen` or its
  wrong version, the nightly toolchain of `--threads`, the iPhone SDK, the
  `--sign` program and the DX12 shader compiler's download. It used to compile
  for a minute first, and a missing target ended in compiler errors.
