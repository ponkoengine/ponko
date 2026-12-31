# Stability

What to expect of a Ponko release: what may change, how proven each part is,
how calls fail, and which platforms are covered.

## Versions

Ponko is at **0.x** and still being shaped. Any release may rename, move or
remove anything: Rust items, cargo features, C functions and layouts, MCP
tools, file formats and network protocols. A better shape wins over an old
one, so there are no aliases for old names, no migration notes and no
readers for old engine formats. The [changelog](CHANGELOG.md) says what each
release brings.

A game therefore names the version it was written for (`ponko = "=0.2.0"`, or
a commit of this repository), and moves on when it has a reason to. All
peers of a network session, and a replay and its player, run the same build.

What a game keeps through its *own* changes is the game's: a save written
before a component was renamed or split is carried over by the game's
migration steps (the guide's [Saves and settings](book/src/storage.md)).

Enums that grow are `#[non_exhaustive]` (`ErrorKind`, `Key`, `MouseButton`,
`GamepadButton`, `LockstepState`, `BodyKind`, ...), and so are structs that the
engine fills in, such as reports: matches need a `_` arm. Settings are written
with `..default()` (`ThirdPersonCamera { distance: 4.0, ..default() }`), so
they can grow, too.

## Maturity levels

A maturity level says how much
evidence stands behind a feature: every chapter of the guide opens with its
level and what the level rests on (which reference game, platforms and
graphics backends), the rustdoc of every top-level module repeats it, and
the guide's "Maturity levels" page lists them all. The levels are defined
here, once:

<!-- maturity-levels:start -->
| Level | Criteria | What it promises |
|---|---|---|
| **proven** | A reference game uses it, and the list of checks (`scripts/checks.yml`) has jobs that play that game on Linux, macOS and Windows: today Coin Dash and Ember Hop, from their packages, headless and in a window. The feature also has automated tests of its own there. What has run so far: the list on macOS, with both packages played headless (the guide's "Check results: macOS"); parts of it on Windows; most of it in a Linux container with software drivers, not on a Linux desktop ("Check results: Linux"). | The reference games' runs guard it: a regression that breaks them shows up in the list of checks before a release. |
| **tested** | Automated tests in the list of checks (headless, or the offscreen GPU tests) cover it, on at least one platform, but no reference game that the list of checks plays rests on it yet. | What is missing is evidence: it may fail in a game, on a platform or a GPU its tests don't reach, and such a failure is a bug. |
| **experimental** | Its chapter calls it a prototype, a report or experimental, or the part that matters was never checked (on a device, a display, in a browser), whatever tests it has. | The least: it may change shape or go. Rely on it only with the gaps its chapter names in mind. |

- A level is assigned from what the repository records: the tests in the list
  of checks, which reference games use the feature, and the platforms and
  backends those runs cover. A platform or backend no run covers is not
  claimed; when the evidence is unclear, the lower level is chosen and the
  chapter says what is missing.
- A page that describes no feature of its own (the introduction,
  the contributing notes) says it is not a feature.
- A level changes in a pull request that adds the evidence (a test, a
  reference game that uses the feature, a platform in the list of checks) or
  finds it missing, and edits the chapter's first lines.
  `python3 scripts/maturity.py` fails when a chapter or a top-level module
  has no level, and regenerates the list and the module docs (`--write`).
<!-- maturity-levels:end -->

Experimental items keep their ordinary names, without an `unstable_`
prefix. Today they are:

- HDR output (the guide's "HDR displays"): `Game::hdr_output`,
  `ponko::render::HdrOutput`, `HdrStatus`, `HdrEncoding`, `HdrOffReason`,
  `HdrMetadata`, `Graphics::hdr_output`, `set_hdr_output` and `hdr_status`,
  and their C functions (`ponko_*hdr_output*`, `ponko_ctx_hdr_status`) and
  types (`PonkoHdr*`).
- WebRTC (the `webrtc` feature, "Peer to peer over WebRTC"):
  `ponko::net::rtc`, `NetMessages::host_rtc`, `join_rtc` and
  `rtc_signal_peer`, `LobbyClient::signaling`, and
  `ponko_net_messages_rtc_host`, `_join` and `_peer`.
- The threaded web build ("Threads on the web"): `Game::web_threads` and
  `ponko::web::threads`.
- Rollback (the guide's "Rollback"): `ponko::net::Rollback`, `GameRollback`
  and their types, `ctx.net.start_rollback` and the calls around it, and
  `ponko_ctx_rollback_*`.
- What replication is built from ("Parts for your own protocol"):
  `ponko::net::parts` and its C functions (`ponko_prediction_*`,
  `ponko_input_queue_*`, `ponko_snapshot_stream_*`, `ponko_interest_*`,
  `ponko_authority_*`, `ponko_latest_wins_*`, `ponko_seq_*`,
  `ponko_stamp_newer`).
- Hot patching (the `hotpatch` feature) has no API of its own, and VR and
  XR is a report and an offscreen prototype, with no public API.

## Plugins

The `Plugin` trait is the extension point for other people's crates:
`build`, `setup`, `try_setup`, `name` and `dependencies`. A plugin adds
through `Game::add` and the other builder calls, `Game::has_plugin`,
`Game::debug_toggle`, `Game::control_method`, and the `Ctx` services.

- **The simple path stays.** A game that adds no plugin is written as
  before (`Game::new`, systems, `run`): plugins need no registration step,
  no feature and no cost when unused.
- **The rules**: a plugin's name is its type's
  path unless it says otherwise; adding a name twice, or before a
  dependency it lists, fails startup with `ErrorKind::Invalid` before any
  setup runs; a dependency's setup runs before its dependent's, and its
  systems first in every phase they share.
- **Control methods a game adds** are its own contract, not Ponko's: the
  endpoint lists them as `"added": true`, and their names never use the
  engine's namespaces, so an engine release adds methods without
  colliding with them.
- **For plugin crates**: name the engine version the plugin was written for.
  The guide's "Plugins for other crates" has the naming and versioning
  rules.

## Unstable

What moves the most, and what isn't meant to be relied on at all:

- `#[doc(hidden)]` items, among them `ponko::__ffi` (the engine internals that
  `ponko_ffi` builds on), test helpers such as `Lockstep::loopback_lossy`, and
  macro internals.
- The `bench-internals` cargo feature and what it turns on (benchmark
  drivers for `crates/ponko_bench`, which is not published).
- `ponko::ui::unstable_taffy`, a re-export of the `taffy` layout crate for
  advanced UI layout, and the `UiLayout` methods that hand out or accept its
  types: `UiLayout::unstable_custom`, `UiLayout::unstable_style`,
  `UiLayout::unstable_style_mut` and `UiLayout::into_unstable_style`. They sit next to the stable
  presets (`UiLayout::row`, `column`, ...), but their signatures follow
  Taffy's and change with it.
- `ponko::net::unstable_steamworks`, a re-export of the `steamworks` crate
  (feature `steam`), and the two `SteamClient` methods that hand out or take
  its client: `SteamClient::unstable_steamworks` and
  `SteamClient::from_unstable_steamworks`, and the `From` conversions
  between Ponko's Steam ids and its ids (`SteamLobbyId` and
  `steamworks::LobbyId`, `SteamUserId` and `steamworks::SteamId`, both
  ways). Ponko's own Steam types
  (`SteamClient`, `SteamLobbyId`, `SteamUserId`, `SteamLobby`, ...) don't
  change with it.
- **Experimental items** (see [Maturity levels](#maturity-levels)), and the
  cargo features `webrtc` (peer to peer over WebRTC) and `hotpatch`
  (changing code while the game runs). In C, an unstable function says so in
  `ponko.h`, `/* Unstable: ... */` right above its declaration, and the C++
  wrapper's doc comment repeats it; the types only those functions use
  (`PonkoHdrOutput`, ...) are unstable with them.
- Error message text, log output, the inspector's look, and the exact
  frames rendered: tests should check behavior, not strings or pixels.
- Performance. Regressions are bugs, and benchmark numbers go in PRs, but
  timings are not part of the API. A pull request that touches the engine
  compares the instruction counts of a few workloads with its base
  (`crates/ponko_bench/README.md`, "Tracking results over time").

## Errors and panics

Fallible calls follow one convention, built on `ponko::error::Error`:

- `load_x` / `create_x` are for setup code, where a missing file is a bug.
  They panic with the `Error`'s message (which starts with `ponko:`).
- `try_load_x` / `try_create_x` return `Result<T, ponko::error::Error>`. Match on
  `Error::kind()` (a `#[non_exhaustive]` `ErrorKind`), never on the message.
- Operations that fail in normal play (scene loads, prefab spawns, network
  joins) return a `Result` under their plain name and have no panicking twin.

Every setup loader follows it: collision meshes
(`Ctx::load_collision_mesh`, `load_collision_mesh_with`), string tables
(`Assets::load_strings`) and typed data files (`Assets::load_resource`) panic
under the plain name and have a `try_` twin. Runtime operations (scene,
world and level loads, `Assets::load_with`'s custom decoder, and the reflected
JSON loaders `load_reflected_resource_json` and
`load_reflected_component_json`, which merge into existing data and fail for a
dead entity or an unreflected type) return `Result` under their plain name.
There is one name per loader.

Callbacks a game hands the services (`Assets::load_with`'s decoder,
`Assets::scene_asset_field`'s loader) return `ponko::error::Error` too.
`String: From<ponko::error::Error>` lets `?` turn an `Error` into a `String`
(its message, without the prefix).

## The crate root and globs

The crate root holds only modules: every item has one path, in its module,
and the prelude re-exports the common ones as the same items. Games start from `use ponko::prelude::*;`
and import modules as needed; `use ponko::*;` brings in the modules, not the
prelude.
`ponko::ecs_core` is the one way into the ECS crate beyond the prelude, and
`d2`/`d3` are the one path of the types named after a dimension.
`scripts/check-naming.py` fails on an item with a second public path.

`tests/first_game_imports.rs` lists what the tutorials and reference games
import beyond the prelude, with the reason for each.

The root glob also brings in the root modules (`audio`, `input`, `net`,
`render`, `ui`, ...). For a game that writes it and depends on a crate of the
same name, a path in code then means the Ponko module, and a
`use name::...;` declaration is ambiguous (E0659); the way out is to spell
the crate `::name::...` or to import `ponko::prelude::*` instead.

## Re-exported crates

Some of Ponko's API is another crate's types, re-exported as they are, so
values pass between Ponko and code that uses the crate directly:

| Crate | Ponko's names | Decision |
|---|---|---|
| `glam` | `ponko::math` (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`, `UVec2`, `EulerRot` and the constructors `vec2`, ...), its home; the prelude re-exports the common ones as the same items | used as they are |
| `serde_json` | `ponko::reflect::JsonValue` and `JsonMap` (its `Value` and `Map<String, Value>`), `ponko::reflect::json` (the crate), `json!` in the prelude; `ponko_mcp::JsonValue`, `JsonMap` and `json!` | used as they are |
| `steamworks` | `ponko::net::unstable_steamworks` (feature `steam`); the Steam API is Ponko's own types | wrapped, raw crate [unstable](#unstable) |
| `taffy` | `ponko::ui::unstable_taffy`; the layout API is `UiLayout`'s presets | wrapped, raw crate [unstable](#unstable) |

Ponko picks the version of each. A game that also depends on `glam` or
`serde_json` directly names the same version range as Ponko (`cargo tree -i
glam` shows it), or uses Ponko's names and no direct dependency at all.

Why these two stay: math types are in every game's code, and glam's are the
ones the Rust game ecosystem passes around (physics, audio, mesh and
animation crates). Own math types would cost every game that interop, with a
conversion at each boundary, for no runtime gain: Ponko's types would be the
same `f32` lanes and SIMD as glam's. The cost of keeping glam is an API
question, not a speed one, so it was decided without a benchmark. `serde_json`
has been on 1.x for years, and `JsonValue` is the common currency of JSON in
Rust.

**Wrapped** (`steamworks`, `taffy`). Ponko's own API names only Ponko's
types. For Steam those are `SteamClient` (started with
`SteamClient::init_app`), `SteamLobbyId`, `SteamUserId`, `SteamLobby` and
`SteamLobbyVisibility`, taken and returned by `Lockstep::steam_*`,
`NetMessages::steam_*` and the invite helpers; ids pass to and from the raw
crate as `u64` (`from_raw`, `raw`), or with the unstable `From` conversions
(see [Unstable](#unstable)). The raw crate stays reachable at an `unstable_`
path for what Ponko doesn't wrap (achievements, stats).

## Minimum Rust version (MSRV)

Ponko builds with **Rust 1.95** and newer (`rust-version` in Cargo.toml;
the `msrv` job of `scripts/checks.yml` checks it). It follows the dependencies
(wgpu, egui, rapier) and stays at least a few releases behind stable.

## C ABI

The C ABI has its own version, `ponko_abi_version()` and `PONKO_ABI_VERSION`
in `ponko.h` (currently **3**). It goes up when an existing function, struct
layout or enum value changes. Rebuild a program when it gets a new
library. Programs that load the library dynamically check the version at
startup:

```c
if (ponko_abi_version() != PONKO_ABI_VERSION) { /* built against another version */ }
```

A failing call returns its `PonkoStatus`, and `ponko_last_error()` has its
message. `ponko_last_error_kind()` says what kind of failure it was, as a
`PonkoErrorKind` that mirrors Rust's `ponko::error::ErrorKind` (`PONKO_ERROR_NOT_FOUND`,
`_IO`, `_DECODE`, `_SHADER`, `_INVALID`, ..., `_OTHER`); a `switch` needs a
`default:` for the kinds to come. The C++ wrapper
throws `ponko::error`, a `std::runtime_error` with `kind()`.

New statuses can arrive like new kinds, so treat any status but `PONKO_OK`
as a failure. `PONKO_UNSUPPORTED` means this machine or build can't do it:
`ponko_game_run` returns it when the game can't start here (no usable GPU
or graphics device, no window or event loop, a build without the `window`
feature), so a launcher can show its own message or fall back.

### Versioned descriptors

Plain settings structs (`PonkoMaterialDesc`, `PonkoNavBakeSettings`,
`PonkoLighting`, `PonkoCollider`, ...) have fixed layouts. Settings that will grow are versioned descriptors
(those that hold a plain struct are named `...Ex`), taken by calls of their own
(`ponko_ctx_create_material_ex`, `ponko_ctx_bake_navmesh_ex`,
`ponko_ctx_set_lighting_ex`, `ponko_set_collider_ex`, the
`ponko_ctx_*_ex` queries taking a `PonkoQueryFilterEx`,
`ponko_ctx_set_post_ex`, `ponko_ctx_set_particle_emitter3d_ex`,
`ponko_ctx_set_camera3d_ex`, `ponko_ctx_set_target_cameras_ex`). Every
descriptor follows these rules:

- **Header first.** It starts with `uint32_t struct_size` and
  `uint32_t version`. The caller sets them to `sizeof` the struct and its
  `PONKO_..._VERSION` from the header it compiled against, then fills the
  fields with the struct's `..._defaults` (or `..._from`) call, which writes
  only what that version has:

  ```c
  PonkoLightingEx l = {.struct_size = sizeof l, .version = PONKO_LIGHTING_EX_VERSION};
  ponko_ctx_lighting_ex(ctx, &l);
  l.shadow_sun_size_degrees = 1.5;
  ponko_ctx_set_lighting_ex(ctx, &l);
  ```

- **Fields only grow at the end.** A new version appends fields after the
  last one and bumps `PONKO_..._VERSION`; existing fields never move or
  change meaning. A plain struct embedded in a descriptor (its first field
  after the header) stays that struct.
- **Old callers get defaults.** The library reads and writes only the
  fields of the caller's `version`: fields added later get their defaults
  when it reads (the engine's default, or for a `set` call the current
  value, as each call documents), and are left alone in the caller's memory
  when it writes. A newer caller's larger struct is fine: the library
  ignores the fields past the versions it knows.
- **Refused, not guessed.** `version` 0 (the header wasn't set), no header
  at all, a version newer than the library knows (the program needs a newer
  library), a
  `struct_size` smaller than its version's fields, and null fail with
  `PONKO_INVALID_ARGUMENT` and a message saying which; nothing changes.
- **No retained pointers.** A descriptor, and anything it points to, only
  has to live for the call: the library copies what it keeps.
- **A list is a list of pointers.** An array of descriptors would need a
  stride every caller agrees on, so a call that takes several
  (`ponko_ctx_set_target_cameras_ex`) takes an array of pointers to them. A
  plain struct that only holds one (`PonkoPostVolume`) points at it.
- **Every new Rust settings field gets a C counterpart, or a reason.**
  `scripts/check-settings-fields.py` fails for a public field of a listed Rust
  settings struct (`scripts/settings-fields.txt`) that has no field of the
  same name in its C struct or descriptor, no line naming where C sets it, and
  no row in the "Still Rust-only" table of the guide's C and C++ chapter.
- **Defaults through a pointer.** A descriptor's `..._defaults` call fills the
  caller's memory; a struct that can grow is not returned by value.

### Names

The C and C++ names stay flat (`ponko_ctx_cast_ray_filtered`,
`ctx.graphics_quality()`, ...) even where the Rust API groups things into
modules and services. The guide's [The C ABI](book/src/c-abi.md) has the
naming rules.

## Shaders

A game's WGSL (material, sprite and sky shaders, screen and target effects,
compute passes) is compiled as one module with the engine's code around it,
and WGSL has one namespace per module. Every name the engine declares there
is one the game's code can't declare too, so the engine reserves the prefix
**`ponko_`**:

- Every name it adds starts with `ponko_` (helpers such as
  `ponko_terrain_height`, internal functions and bindings, and hooks such as
  `ponko_drawn_position`). A few short names are older than the rule; the
  test `crates/ponko_render/src/render/gpu3d/shader_namespace_test.rs` holds their list, which
  doesn't grow.
- A game's shader doesn't declare names that start with `ponko_`, other
  than the hooks documented under the prefix. Any other name is the game's.
- An opt-in directive may bring the names it documents: a material shader
  whose first line is `// ponko: material inputs` also gets `custom_extra`
  and `custom_globals` (and with `+ textures`, `custom_texture2`,
  `custom_texture3` and `custom_array3`).

The guide's [Names the engine reserves](book/src/3d-shaders.md#names-the-engine-reserves)
has the details.

## Determinism

What gives the same world from the same seed and inputs:

| | Same machine, same build | Other OS or CPU, same build | Other engine version |
|---|---|---|---|
| ECS, scheduling, `ctx.random()` | yes | yes, see below | not promised |
| Your sim code with `+ - * /` and `sqrt` on `f32`/`f64` | yes | yes | yes |
| `sin`, `cos`, `powf`, `exp`, ... | yes | **may differ** | — |
| Physics (`physics`) | yes | **no** | not promised |
| Physics (`physics-determinism`) | yes | yes | not promised |

- IEEE-754 makes basic arithmetic and `sqrt` bit-identical everywhere, but
  the standard library's `sin`, `cos`, `powf` and friends call the platform's
  math library, which may round differently. For lockstep between
  different platforms, keep them out of the simulation or use a pure-Rust
  implementation such as the `libm` crate. With `physics-determinism` the
  vectors and the engine's systems around physics do
  (`book/src/determinism.md`, "Between a Mac and a PC").
- Lockstep peers, and replays, must use the same game build and engine
  version. Lockstep packets carry a protocol version, and a peer with
  another version is ignored and times out.
- Iteration order of queries is deterministic but not part of the API: it
  can change between versions. A world loaded from a save visits its
  entities in another order than the one saved, and gives the next spawns
  other ids, unless its arrangement comes with it
  (`World::save_arrangement`, `World::restore_arrangement`, same build
  only): that is how a lockstep joiner continues exactly as the host.
- `Game::parallel_systems` doesn't change any of this: a simulation gives
  the same world with it on or off and on any number of threads, so
  lockstep peers may differ in that setting.
- Values read back from the GPU (`Graphics::read_gpu_buffer`,
  `read_render_target`, `readback`) are not deterministic: GPU floating
  point differs between adapters and drivers, and the frame an answer
  arrives on varies with the GPU's load. They must not feed a
  `sim_system`, replays, rollback or lockstep networking; use them for
  presentation and single-player rules only.
- Entity ids are part of that world, also the ones `commands.spawn`
  reserves: the same spawns in the same order get the same ids, with the
  scheduler on or off and on any number of threads. Not inside a parallel
  query (`par_for_each`): spawns recorded from its threads get distinct
  ids and are all applied, but which item gets which id depends on timing.
  To keep ids deterministic there, collect with `par_collect_into` and
  spawn in its order.

## Platforms

The list of checks (`scripts/checks.yml`, run locally by maintainers; there
is no CI) covers Linux x86-64, macOS (Apple Silicon) and Windows x86-64, and
builds the web (wasm32, WebGPU with a WebGL2 fallback); small web builds (2D,
3D and the complete-game reference) are also run in headless Chromium and
WebKit with WebGL2 (`web/smoke/`). Firefox runs the 2D and 3D builds with
WebGL2 on a Mac's GPU (recorded in the guide's "Check results: macOS",
2026-11-26); headless Firefox on a GPU-less Linux machine has no WebGL2, so
there it is reported, not verified. WebGPU is gated on a real GPU: the list's `web-gpu` job runs the
2D and 3D builds in headless Chromium on a Mac's GPU (Metal) and fails when
WebGPU is unsupported, falls back to WebGL2, or runs on a software renderer
(SwiftShader) or a fallback adapter; it also records the 3D build's frame
times on WebGPU and WebGL2 (`book/src/web.md`, "Frame times"). WebGPU on
Windows and Linux GPUs, and in Firefox and Safari, is still checked by hand.
Other targets that wgpu and winit support usually work but aren't tested.
