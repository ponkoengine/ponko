<!-- area: Rendering -->
### Changed
- Direct3D 12: when no `dxcompiler.dll` is beside the program or on `PATH`,
  the engine loads DXC from the installed Windows SDK (the newest one for the
  program's CPU at version 1.8.2502 or newer) instead of falling back to FXC,
  so `cargo run` and the render tests on a machine with the MSVC build tools
  compile shaders several times faster. Only without any DXC is FXC used, and
  a window opening on Direct3D 12 then says so on stderr. `WGPU_DX12_COMPILER`
  still decides when set; packages are unchanged (`windows-dxc`).
