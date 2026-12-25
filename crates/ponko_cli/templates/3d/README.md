# {{project-name}}

A 3D game made with [Ponko](https://ponko.dev/).

```sh
ponko editor           # edit the levels, and play them
cargo run              # in a window
HEADLESS=1 cargo run   # without one
cargo test             # the headless tests
ponko clip             # a video of it, without a window
ponko package          # the download for players (zip, app, tar.gz)
```

On Windows with Direct3D 12, `ponko package` bundles `dxcompiler.dll` (DXC).
Set `"package": { "windows_dxc": false }` in `assets/project.json` to leave it out.
Development builds (`cargo run`, the tests) find DXC the same way, beside
the executable or on `PATH`, and otherwise load it from the Windows SDK that
the Rust MSVC tools install. Without either they use FXC, several times
slower. Set `WGPU_DX12_COMPILER=fxc` to force FXC.
See the [Windows shader compilation notes](https://ponko.dev/guide/packaging.html#windows-shader-compilation)
for the measured renderer startup times.

- The guide: <https://ponko.dev/guide/>
- The API: <https://docs.rs/ponko/>
- AI agents: `AGENTS.md`, and `.mcp.json` for the `ponko-mcp` server
  (`cargo install ponko_mcp`).
