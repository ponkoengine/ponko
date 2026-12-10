<!-- area: Development and releases -->
### Added
- The checks lint the Windows-only code from a Mac or Linux machine: the
  `clippy-windows-cross` job runs `cargo xwin clippy --target
  x86_64-pc-windows-msvc` with `-D warnings` on the workspace, the `3d`,
  `accessibility` and no-default-features builds and the C library, and is
  skipped with the reason when cargo-xwin or the LLVM tools aren't installed.

### Fixed
- The library's test build for Windows (and Linux) no longer warns about the
  surface test helper only the macOS paced-presentation test uses.
