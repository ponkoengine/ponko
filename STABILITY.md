# Stability

What a Ponko release may change, and what it keeps. Ponko is at **0.x**: the
API is still settling, and the rules below say how breaking changes happen
while it does.

Ponko was formerly Crabby Engine. 0.1.0 removed every old name; the
[naming chapter](book/src/naming.md) maps them to the new ones.

## Versions

The crates follow [semver as Cargo applies it to 0.x](https://doc.rust-lang.org/cargo/reference/semver.html):

- **Patch releases (0.2.x)** are compatible with each other: bug fixes and
  additions only. `ponko = "0.2"` in Cargo.toml picks up the newest one, and
  your code keeps compiling and behaving as documented.
- **Minor releases (0.2.0, 0.3.0, ...)** may break things: rename, move or
  remove items, change signatures, behavior or defaults. Every break is
  listed in the CHANGELOG under **Breaking changes** with what to use
  instead, so the CHANGELOG is the migration guide.
- Removing something does not wait for a deprecation period. Where it is
  cheap, a patch release marks the item `#[deprecated]` (Rust) or adds a note
  in the header (C) first, pointing at its replacement.

1.0 will come when the API has stopped moving; from then on, only major
releases break. [Releases](#releases) says when each kind of release happens.

What the versions cover:

| Crate | What is covered |
|---|---|
| `ponko` | Every public item that is not `#[doc(hidden)]`, and the cargo features, except the [unstable surfaces](#unstable) |
| `ponko_ecs` | Every public item that is not `#[doc(hidden)]` |
| `ponko_macros` | The derives (`#[derive(Component)]`) and the attributes they accept, used through `ponko` or `ponko_ecs`. The code they generate is not covered. |
| `ponko_ffi` | The C ABI in `include/ponko.h` and the C++ wrapper `include/ponko.hpp` (see [C ABI](#c-abi)) |
| `ponko_mcp` | The MCP tool names and their parameters |
| `ponko_unity` | Its Rust API. The files it writes (the imported scenes, meshes and materials) are not a stable format: re-import after upgrading. |

Enums and structs that will grow are `#[non_exhaustive]` (`ErrorKind`, `Key`,
`MouseButton`, `GamepadButton`, `LockstepState`, `BodyKind`, the render
descriptors and settings, ...): matches need a `_` arm and such structs are
built through their constructors or `Default`, so new variants and fields
can arrive in a patch release.

The image-format features (`image-jpeg`, `image-webp`, `image-bmp`, `image-tga`,
`image-gif`, `image-tiff`, `image-ico`, `image-qoi`, `image-pnm`, `image-dds`,
`image-hdr`, `image-exr` and `image-formats` for all of them) are covered like
every cargo feature: they stay, and keep the formats they name. `image-jpeg`
is a default feature, and `3d` turns on `image-jpeg`, `image-hdr` and
`image-exr`. PNG is always built in. A new format arrives as a new feature,
never as a change to what the existing ones turn on.

## Maturity levels

The versions say what a release may change. A maturity level says how much
evidence stands behind a feature: every chapter of the guide opens with its
level and what the level rests on (which reference game, platforms and
graphics backends), the rustdoc of every top-level module repeats it, and
the guide's "Maturity levels" page lists them all. The levels are defined
here, once:

<!-- maturity-levels:start -->
| Level | Criteria | What it promises |
|---|---|---|
| **proven** | A reference game uses it, and the list of checks (`scripts/checks.yml`) has jobs that play that game on Linux, macOS and Windows: today Coin Dash and Ember Hop, from their packages, headless and in a window. The feature also has automated tests of its own there. What has run so far: the list on macOS, with both packages played headless (the guide's "Check results: macOS"); parts of it on Windows; nothing on Linux yet. | Everything the versions promise, and the reference games' runs guard it: a regression that breaks them shows up in the list of checks before a release. |
| **tested** | Automated tests in the list of checks (headless, or the offscreen GPU tests) cover it, on at least one platform, but no reference game that the list of checks plays rests on it yet. | Everything the versions promise. What is missing is evidence, not a promise: it may fail in a game, on a platform or a GPU its tests don't reach, and such a failure is a bug. |
| **experimental** | Its chapter calls it a prototype, a report or experimental, or the part that matters was never checked (on a device, a display, in a browser), whatever tests it has. | Less: its public items are outside the versions' promise (STABILITY.md, "Unstable"): they may change or be removed in any release, without a deprecated step first. Rely on it only with the gaps its chapter names in mind. |

- A level is assigned from what the repository records: the tests in the list
  of checks, which reference games use the feature, and the platforms and
  backends those runs cover. A platform or backend no run covers is not
  claimed; when the evidence is unclear, the lower level is chosen and the
  chapter says what is missing.
- A page that describes no feature of its own (the introduction, a
  migration guide, the contributing notes) says it is not a feature.
- A level changes in a pull request that adds the evidence (a test, a
  reference game that uses the feature, a platform in the list of checks) or
  finds it missing, and edits the chapter's first lines.
  `python3 scripts/maturity.py` fails when a chapter or a top-level module
  has no level, and regenerates the list and the module docs (`--write`).
<!-- maturity-levels:end -->

Experimental items keep their ordinary names, without an `unstable_`
prefix, and are outside the versions' promise: they belong under
[Unstable](#unstable). `scripts/experimental-api.txt` lists them, chapter
by chapter, each with the reason; the semver check doesn't count a break of
them, and the API snapshots list them apart (`api/<crate>/experimental.txt`).
Today they are:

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

`python3 scripts/experimental-api.py check` keeps the list and the levels
together: it fails when an experimental chapter has no section in the list,
when a listed chapter is no longer experimental, when a listed item is gone,
or when a stable item takes or hands out an experimental type. A feature
that becomes tested or proven leaves the list in the same pull request, and
its items are covered from then on.

## Plugins

The `Plugin` trait is the extension point for other people's crates, and
it is covered like every public item: `build`, `setup`, `try_setup`,
`name` and `dependencies` keep their meaning, and a method added to it
comes with a default, so a plugin written for a minor release keeps
compiling in its patch releases. So do what a plugin adds through:
`Game::add` and the other builder calls, `Game::has_plugin`,
`Game::debug_toggle`, `Game::control_method`, and the `Ctx` services.

- **The simple path stays.** A game that adds no plugin is written as
  before (`Game::new`, systems, `run`): plugins need no registration step,
  no feature and no cost when unused.
- **The rules are part of the promise**: a plugin's name is its type's
  path unless it says otherwise; adding a name twice, or before a
  dependency it lists, fails startup with `ErrorKind::Invalid` before any
  setup runs; a dependency's setup runs before its dependent's, and its
  systems first in every phase they share. Error message text is not
  covered ([Unstable](#unstable)).
- **Control methods a game adds** are its own contract, not Ponko's: the
  endpoint lists them as `"added": true`, and their names never use the
  engine's namespaces, so an engine release adds methods without
  colliding with them. ponko-mcp's `call_game_method` tool and its
  parameters are covered like its other tools.
- **For plugin crates**: depending on `ponko = "0.y"` is compatible across
  that minor's patch releases; a new minor may break them, as it may any
  code. The guide's "Plugins for other crates" has the naming and
  versioning rules.

## Releases

| Release | When | Contains |
|---|---|---|
| Patch (0.2.1, 0.2.2, ...) | As needed: within days for a regression or a security fix, otherwise when there are fixes to ship | Bug fixes and additions. Nothing that breaks code written for the same minor. |
| Minor (0.2.0, 0.3.0, ...) | When the P1 scope of its [milestone](https://github.com/ponkoengine/ponko/milestones) is done, roughly every 8 to 12 weeks. 0.2.0 is the exception: it is a larger release and has no fixed interval | New features and breaking changes, each break with its migration entry. |
| 1.0 | When the readiness checklist (#480) is complete | The last 0.x release with the compatibility promise attached. It breaks nothing. |

- **A release is scope, not a date.** P1 issues define a minor; what is not
  ready moves to the next one instead of delaying or rushing the release.
- **What each minor holds.** 0.2.0 (released 2026-12-07) carried
  everything planned after 0.1.0 (2D, 3D production and text, multiplayer
  and platforms, and the research that was waiting) except the 1.0 freeze
  work. 0.3.0 comes next, with no 0.2.1 in between: it has what `main` added
  since then, removes what 0.2.0 deprecated and makes the types that will
  grow non-exhaustive. The roadmap ([ROADMAP.md](ROADMAP.md)) names each
  release's scope, and the milestones have the live lists.
- **Release candidates.** From 0.2.0 on, a minor is published as
  `0.y.0-rc.1` at least a week before the release. Cargo never selects a
  release candidate unless the version is written out
  (`ponko = "0.2.0-rc.1"`). A regression found in one is fixed and a new
  candidate follows; the release is the last candidate, unchanged. Patch
  releases have no candidates.
- **Support.** The newest minor gets patch releases. The minor before it
  gets fixes for security problems, crashes and data loss for four weeks
  after a new minor, so there is time to migrate. Older ones get none.
- **Patch releases come from a release branch** (`release-0.2`, ...), so
  `main` can take breaking changes for the next minor right after a
  release. Fixes land on `main` first and are carried over (the `backport`
  label marks them; RELEASING.md, "Patch releases and backports", has the
  procedure).
- **Deprecation.** Where it is cheap, a replaced item stays as
  `#[deprecated]`, naming its replacement, until the next minor removes it.
  Where it is not, it goes at once, with its migration entry. That holds for
  an item deprecated in a patch release too: the next minor removes it.
  0.3.0 is the last release that may break
  before 1.0, and 1.0 breaks nothing, so an item 0.3.0 kept would stay,
  deprecated, for all of 1.x.
- **Yanking.** A release is yanked only if it loses data, fails to build or
  has a security problem, and a fixed patch release goes out with it.
- **After 1.0.** Minor releases only add, major releases break, and majors
  are at most yearly. [After 1.0](#after-10) has the rules for each
  surface and the support periods.

## After 1.0

What each kind of release may change once Ponko is at 1.0, surface by
surface. Until 1.0 the sections above hold; from the 1.0.0 tag on, this
section does, and where it is stricter than a section above, it wins. Each
promise names the check that holds a pull request to it
([Compatibility checks](#compatibility-checks)); where none exists yet, it
says so.

| Release | Example | May |
|---|---|---|
| Patch | 1.2.3 | Fix bugs. No new public API, no change of behavior a game could rely on other than the fix, no new required dependency. |
| Minor | 1.3.0 | Add: items, enum variants of `#[non_exhaustive]` enums, fields of `#[non_exhaustive]` structs, cargo features, C functions and enum values, fields at the end of versioned C descriptors, MCP tools and optional parameters. Deprecate. Raise the MSRV. |
| Major | 2.0.0 | Break, with a migration entry for every break. At most one a year. |

### Rust

- Semver as Cargo applies it from 1.0: within a major (`ponko = "1"`),
  code that compiled against an earlier release keeps compiling and behaving
  as documented. The covered items are the ones [Versions](#versions)
  lists. A minor release may add to a public trait only with a default, and
  to the prelude only names that don't clash with the standard prelude; as
  in any Rust crate, a new item can still make a game's glob import or
  method call ambiguous, and that is not a break.
- Checked by: the `semver` job (`scripts/semver-checks.py`). From the 1.0.0
  tag on, a break on `main` fails unless `main`'s version is already the
  next major, whatever the label; a break on a `release-*` branch always
  fails. The `api-snapshots` job shows every added item in review.

### Deprecation

- A public item, C function, C++ member, cargo feature or MCP tool is
  removed only in a major release, and only after a released minor of the
  major before it marked it deprecated (`#[deprecated]` naming the
  replacement in Rust, a `/* Deprecated: use ... */` note in `ponko.h` and
  `[[deprecated]]` in `ponko.hpp`). So a deprecated item stays for the rest
  of its major, and at least one minor release.
- A deprecation never changes what the item does.
- [Unstable](#unstable) items are excepted: they may go at any time.

### `unstable_`

An item whose name, or the name of a module on its path, starts with
`unstable_` is outside every promise of this page, in every release,
patches included: it may change or go without a deprecation. It is how Ponko
hands out what it can't keep stable, mostly another crate's types
(`ponko::ui::unstable_taffy`, `ponko::net::unstable_steamworks`), so stable
items never take or return its types (`tests/third_party_api.rs` and
`scripts/experimental-api.py check` fail when one does). Experimental items
and `#[doc(hidden)]` items have the same standing without the prefix
([Unstable](#unstable)). An unstable item becomes stable by getting a name
without the prefix in a minor release; the prefixed name may then stay as a
deprecated alias.

### C ABI

- The ABI version (`PONKO_ABI_VERSION`, `ponko_abi_version()`) changes only
  in a major release. Within a major, a program built against any earlier
  release's `ponko.h` runs against a later library: functions keep their
  signatures, struct layouts and enum values stay, versioned descriptors
  grow only at the end ([Versioned descriptors](#versioned-descriptors)).
  The functions `ponko.h` marks `/* Unstable: ... */` are excepted.
- 1.0 itself breaks nothing, so ABI 3 ([Planned for ABI 3](#planned-for-abi-3))
  ships in a 0.x minor before it, or waits for 2.0.
- Checked by: `crates/ponko_ffi/tests/abi_compat.rs` against the retained
  ABI 2 layouts and against the `ponko.h` every release shipped
  (`tests/fixtures/releases/<tag>/ponko.h`), and `examples/cpp/abi_baseline.c`
  (a C program built against the old header, linked to the new library).

### C++ wrapper

- `ponko.hpp` is source compatible within a major: a program that compiled
  against an earlier release's header compiles against a later one and
  behaves the same. A minor release may add classes, members and overloads
  (rarely, a new overload can make a call ambiguous, as a new Rust method
  can); it never changes a signature or removes a name. The wrapper is
  header-only on top of the C ABI, so it carries no binary promise of its
  own.
- Checked by: only partly. `scripts/check-cpp-api.py` keeps the wrapper
  complete, and the native job compiles and runs the current C++ programs
  against it; nothing yet compiles an earlier release's C++ program against
  a later header.

### Files: saved worlds, scenes, prefabs and asset packs

- A saved world (`World::save`, JSON or binary), a scene (the same format),
  a prefab (`Ctx::save_prefab`) or an asset pack (`ponko pack`,
  `ponko package`) written by any release from 0.1.0 on loads, with the
  same meaning, in every later release of the 1.x line. A release that
  changes a format writes a new format version and keeps reading the old
  ones.
- A major release may stop reading a format version only if no release of
  the major before it wrote that version, and its CHANGELOG says so.
- A slot saved by region (`Ctx::save_world_by_region`) is a folder: a
  manifest (`ponko-world-regions`, version 1) and region files, each a
  saved world in the same formats. The manifest follows the same rule.
  The bytes of a `SaveSection` are the game's own.
- Your own components and resources are yours to migrate
  ([Saved worlds](#saved-worlds)).
- Not covered: the files tools write for themselves (the editor's settings,
  `ponko_unity`'s imported scenes, cooked caches).
- Checked by: `tests/release_compat.rs` over the files every release wrote
  (`tests/fixtures/releases/`), next to the format fixtures in
  `tests/fixtures/saves/`.

### Network protocols

- **Messages** (`NetMessages`, the lobby relay and Steam carriers): a
  host and a client of the same minor release (1.3.0 and 1.3.4) connect and
  exchange messages; a patch release never changes the protocol version.
  Peers of different minors may speak different versions.
- **Lockstep, rollback and replays** need the same engine version and game
  build on every peer ([Determinism](#determinism)): a patch release may
  change their packets. Lockstep speaks protocol 5 since 0.3.0 (joining a
  running session, vacant slots, rejoin tokens, resyncs after a desync,
  servers that order the inputs, joiners that prove their address);
  peers of protocol 2 (0.2.x) and 5 ignore each other. The state a joiner downloads (the
  world save, its arrangement, a game's `JoinState`) only has to be read
  by the same build that wrote it.
- **Replication** (on top of messages) needs the same engine version on
  host and clients.
- In every case a peer of another protocol version is refused, never
  misread: a message host answers with a refusal the client reports as
  `version mismatch` (its layout stays the same in every version, so any
  client can read it), and lockstep packets of another version are ignored
  until the join times out.
- Checked by: the release protocol tests in `src/net` over the datagrams
  every release sent (`tests/fixtures/releases/`): a hello of this version
  is answered, any other version is refused or ignored, a release of the
  current minor speaks the current version, and every release's refusal is
  read.

### MCP

- Tool names and parameters follow the Rust rules: a minor release adds
  tools and optional parameters, only a major removes or changes one.
- Checked by: `crates/ponko_mcp/tests/contract.rs`.

### MSRV

- The minimum Rust version rises only in a minor or major release, never in
  a patch, and the CHANGELOG says so. When it rises, the new minimum is at
  least two stable Rust releases old (about twelve weeks).
- Checked by: the `msrv` job, which builds with the version in
  `rust-version`.

### Support

- The newest minor gets patch releases.
- The minor before it gets fixes for security problems, crashes and data
  loss for four weeks after the next minor.
- After a new major, the last minor of the major before it gets fixes for
  security problems, crashes and data loss for twelve weeks.
- Older releases get none.

### Platform tiers

| Tier | Platforms | What "supported" promises |
|---|---|---|
| 1 | macOS on Apple silicon, Windows x86-64, Linux x86-64 | Every release runs the whole list of checks on it, and the C library archive is built and its programs run there. A regression found there blocks the release, or is fixed in a patch release. |
| 2 | The web (wasm32 with WebGPU or WebGL2), macOS x86-64, Linux arm64, Windows on Arm, iOS (simulator), Android (emulator) | Every release builds for it and runs its smoke check (the web smokes, the C library smokes, `scripts/ios-simulator.sh`, `scripts/android-emulator.sh`). A regression there is a bug fixed in a later release, but doesn't block one. |
| 3 | Everything else wgpu and winit support | Nothing: not built, not tested. Fixes are welcome. |

A platform moves up a tier in a minor release that adds the checks, and
down only in a major one. [Platforms](#platforms) says what the checks cover
today, run by run.

## Unstable

Not covered by the versions, and allowed to change in any release:

- `#[doc(hidden)]` items, among them `ponko::__ffi` (the engine internals that
  `ponko_ffi` builds on), test helpers such as `Lockstep::loopback_lossy`, and
  macro internals.
- The `bench-internals` cargo feature and what it turns on (benchmark
  drivers for `crates/ponko_bench`, which is not published).
- `ponko::ui::unstable_taffy`, a re-export of the `taffy` layout crate for
  advanced UI layout, and the `UiLayout` methods that hand out or accept its
  types: `UiLayout::unstable_custom`, `UiLayout::unstable_style`,
  `UiLayout::unstable_style_mut` and `UiLayout::into_unstable_style` (0.3.0
  removed their old names `UiLayout::custom`, `UiLayout::style`,
  `UiLayout::style_mut` and `UiLayout::into_style`). They sit next to the stable
  presets (`UiLayout::row`, `column`, ...), but their signatures follow
  Taffy's, so a Ponko release may change them, and the Taffy version behind
  them, when Taffy changes. Use the presets in code that must keep compiling.
- `ponko::net::unstable_steamworks`, a re-export of the `steamworks` crate
  (feature `steam`), and the two `SteamClient` methods that hand out or take
  its client: `SteamClient::unstable_steamworks` and
  `SteamClient::from_unstable_steamworks`, and the `From` conversions
  between Ponko's Steam ids and its ids (`SteamLobbyId` and
  `steamworks::LobbyId`, `SteamUserId` and `steamworks::SteamId`, both
  ways). Ponko's own Steam types
  (`SteamClient`, `SteamLobbyId`, `SteamUserId`, `SteamLobby`, ...) are
  stable and don't change with it.
- **Experimental items** (see [Maturity levels](#maturity-levels)): every
  item `scripts/experimental-api.txt` lists, and the cargo features
  `webrtc` (peer to peer over WebRTC) and `hotpatch` (changing code while
  the game runs). They may change or go in any release, patch releases
  included, without a deprecated step first. In C, an unstable function
  says so in `ponko.h`, `/* Unstable: ... */` right above its declaration,
  and the C++ wrapper's doc comment repeats it; the types only those
  functions use (`PonkoHdrOutput`, ...) are unstable with them. Such a
  function may change or go within an ABI version.
- **Which version of a re-exported crate** (`glam`, `serde_json`) stands
  behind Ponko's names, before 1.0: see
  [Re-exported crates](#re-exported-crates).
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
There is one name per loader: 0.2.0 removed `load_resource_json` and
`load_component_json` in favor of the `load_reflected_*_json` names, and
changed the plain collision-mesh and string-table loaders from `Result` to
panicking (migration entries in the changelog).

### Loader policy inventory

This table covers every public Rust `load_*` method across engine features
(the API snapshots omit hidden FFI helpers). `Error` means `ponko::error::Error`.
Panicking setup loaders print the engine error, starting with `ponko:`.
Runtime entries describe load failures, not panics from user callbacks or
unrelated programmer invariants. Available methods depend on cargo features.

<!-- loader-policy-table:start -->
| Service and `load_*` method | Plain return | Load failure / fallible form |
|---|---|---|
| `Graphics::load_texture` | `Texture` | Panics; `try_load_texture` returns `Result<Texture, Error>` |
| `Graphics::load_font`, `load_system_font` | `Font` | Panics; matching `try_load_*` returns `Result<Font, Error>` |
| `Graphics::load_mesh` | `Mesh` | Panics; `try_load_mesh` returns `Result<Mesh, Error>` |
| `Graphics::load_mesh_levels` | `MeshLevels` | Panics; `try_load_mesh_levels` returns `Result<MeshLevels, Error>` |
| `Graphics::load_mesh_data` | `MeshData` | Panics; `try_load_mesh_data` returns `Result<MeshData, Error>` |
| `Graphics::load_skeleton` | `Skeleton` | Panics; `try_load_skeleton` returns `Result<Skeleton, Error>` |
| `Graphics::load_clip` | `AnimationClip` | Panics; `try_load_clip` returns `Result<AnimationClip, Error>` |
| `Graphics::load_clips` | `Vec<AnimationClip>` | Panics; `try_load_clips` returns `Result<Vec<AnimationClip>, Error>` |
| `Graphics::load_cameras` | `Vec<ModelCamera>` | Panics; `try_load_cameras` returns `Result<Vec<ModelCamera>, Error>` |
| `Graphics::load_lights` | `Vec<ModelLight>` | Panics; `try_load_lights` returns `Result<Vec<ModelLight>, Error>` |
| `Graphics::load_shader` | `Shader` | Panics; `try_load_shader` returns `Result<Shader, Error>` |
| `Graphics::load_sky_shader` | `SkyShader` | Panics; `try_load_sky_shader` returns `Result<SkyShader, Error>` |
| `Graphics::load_sprite_shader` | `SpriteShader` | Panics; `try_load_sprite_shader` returns `Result<SpriteShader, Error>` |
| `Graphics::load_effect` | `Effect` | Panics; `try_load_effect` returns `Result<Effect, Error>` |
| `Graphics::load_compute` | `Compute` | Panics; `try_load_compute` returns `Result<Compute, Error>` |
| `Graphics::load_texture_array` | `TextureArray` | Panics; `try_load_texture_array` returns `Result<TextureArray, Error>` |
| `Graphics::load_baked_lighting` | `BakedLighting` | Panics; `try_load_baked_lighting` returns `Result<BakedLighting, Error>` |
| `Graphics::load_environment`, `load_environment_cube` | `EnvironmentMap` | Panics; matching `try_load_*` returns `Result<EnvironmentMap, Error>` |
| `Graphics::load_reflection_probe` | `()` | Panics; `try_load_reflection_probe` returns `Result<(), Error>` |
| `Ctx::load_skeleton2d` | `Arc<SkeletonData>` | Panics; `try_load_skeleton2d` returns `Result<Arc<SkeletonData>, Error>` |
| `Audio::load_mixer` | `()` | Panics; `try_load_mixer` returns `Result<(), Error>` |
| `Audio::load_sound` | `Sound` | Panics; `try_load_sound` returns `Result<Sound, Error>` |
| `Audio::load_stream` | `Sound` | Panics; `try_load_stream` returns `Result<Sound, Error>` |
| `Assets::load_resource` | `()` | Panics; `try_load_resource` returns `Result<(), Error>`; replaces the whole resource |
| `Assets::load_strings` | `()` | Panics; `try_load_strings` returns `Result<(), Error>` |
| `Assets::load_behavior_tree` | `()` | Panics; `try_load_behavior_tree` returns `Result<(), Error>` |
| `Assets::load_reflected_resource_json`, `load_reflected_component_json` | `Result<(), Error>` | Reflection edits; no panic on load failure; object fields merge |
| `Assets::load_with` | `Result<T, Error>` | Custom decoder operation; propagates source/decoder errors (a user decoder can panic) |
| `Graphics::load_aseprite` / `try_load_aseprite` | `Aseprite` / `Result<Aseprite, Error>` | Named sprite atlas and timeline, cached and hot reloaded |
| `Assets::load_level`, `Assets::load_ldtk_worlds` | `Result<Level, Error>`, `Result<Vec<LdtkWorld>, Error>` | Runtime level operations; no panic on load failure |
| `Ctx::load_scene`, `load_world` | `Result<(), Error>` | Runtime world operations; no panic on load failure |
| `Ctx::load_collision_mesh`, `load_collision_mesh_with` | `CollisionMesh` | Panics; matching `try_load_*` returns `Result<CollisionMesh, Error>` |
<!-- loader-policy-table:end -->

`tests/loader_convention.rs` walks all API snapshots: a `load_x` that returns
`Result` must be one of the runtime operations in its short closed list, and
every other `load_x` must have a `try_load_x` twin returning
`Result<_, ponko::error::Error>`. It also checks that every `load_*` appears
in this table and in the data-files chapter, and that the two tables are
identical. A new conforming pair needs only a table row, and every setup
`load_*` has its twin (0.3.0 removed the twinless `Ctx::load_texture` and
`load_sound` shortcuts; `ctx.gfx.load_texture` and `ctx.audio.load_sound` are the
calls). Data reload failures preserve the previous
value and report the error; they do not invoke the setup panic path. Native
bindings: C returns a status with `ponko_last_error_kind()`, C++ throws
`ponko::error` from `load_x` and returns `ponko::result` from `try_load_x`.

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
`scripts/check-naming.py --paths` fails on an item with a second public
path; a `#[deprecated]` alias of a moved item stays for one minor.

The prelude's contents are API too: removing a name breaks code that used
it through the glob, and adding one can make a game's own glob import of
the same name ambiguous. Both happen only in minor releases, and the
CHANGELOG names every name the prelude gains or loses.
`tests/first_game_imports.rs` lists what the tutorials and reference games
import beyond it, with the reason for each.

The root glob also brings in the root modules (`audio`, `input`, `net`,
`render`, `ui`, ...). For a game that writes it and depends on a crate of the
same name, a path in code then means the Ponko module, and a
`use name::...;` declaration is ambiguous (E0659); the way out is to spell
the crate `::name::...` or to import `ponko::prelude::*` instead. A new root
module is therefore a source change for such games, so the CHANGELOG names
every root module a release adds.

## Re-exported crates

Some of Ponko's API is another crate's types, re-exported as they are, so
values pass between Ponko and code that uses the crate directly. Each such
crate has one of two places, decided for 1.0:

| Crate | Ponko's names | Decision |
|---|---|---|
| `glam` | `ponko::math` (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`, `UVec2`, `EulerRot` and the constructors `vec2`, ...), its home; the prelude re-exports the common ones as the same items | kept and pinned |
| `serde_json` | `ponko::reflect::JsonValue` and `JsonMap` (its `Value` and `Map<String, Value>`), `ponko::reflect::json` (the crate), `json!` in the prelude; `ponko_mcp::JsonValue`, `JsonMap` and `json!` | kept and pinned |
| `steamworks` | `ponko::net::unstable_steamworks` (feature `steam`); the stable Steam API is Ponko's own types | wrapped, raw crate [unstable](#unstable) |
| `taffy` | `ponko::ui::unstable_taffy`; the stable layout API is `UiLayout`'s presets | wrapped, raw crate [unstable](#unstable) |

**Kept and pinned** (`glam`, `serde_json`). Ponko promises that these names
are those crates' types, not the types' behavior: their methods and trait
implementations (`Vec2::length`, `Quat::from_euler`, `JsonValue::as_object`,
...) are the crate's and are documented there. Ponko picks the version:

- **A compatible release** of the crate, one Cargo may select by itself, can
  come with any Ponko release, patch releases too. It may add methods and
  trait implementations, which can rarely make a method call ambiguous with
  a game's own extension trait, as any dependency update can.
- **An incompatible release** (glam 0.34 to 0.35, serde_json 1 to 2) is a
  breaking change. Before 1.0, a Ponko minor release may make it, and the
  CHANGELOG lists it under Breaking changes. **From 1.0 on, an incompatible
  `glam` or `serde_json` comes only with a Ponko major release.** The
  dependency's major version becomes part of Ponko's.
- A game that also depends on the crate directly names the same version
  range as Ponko (`cargo tree -i glam` shows it), or uses Ponko's names and
  no direct dependency at all.
- The re-export decides only the Rust types: saved worlds and other files
  keep their own compatibility rules ([Saved worlds](#saved-worlds)),
  whatever version of `serde_json` writes them.

Why these two stay: math types are in every game's code, and glam's are the
ones the Rust game ecosystem passes around (physics, audio, mesh and
animation crates). Own math types would cost every game that interop, with a
conversion at each boundary, for no runtime gain: Ponko's types would be the
same `f32` lanes and SIMD as glam's. The cost of keeping glam is an API
question, not a speed one, so it was decided without a benchmark. `serde_json`
has been on 1.x for years, and `JsonValue` is the common currency of JSON in
Rust.

**Wrapped** (`steamworks`, `taffy`). Ponko's stable API names only Ponko's
types. For Steam those are `SteamClient` (started with
`SteamClient::init_app`), `SteamLobbyId`, `SteamUserId`, `SteamLobby` and
`SteamLobbyVisibility`, taken and returned by `Lockstep::steam_*`,
`NetMessages::steam_*` and the invite helpers; ids pass to and from the raw
crate as `u64` (`from_raw`, `raw`), or with the unstable `From` conversions
(see [Unstable](#unstable)). The raw crate stays reachable at an
`unstable_` path for what Ponko doesn't wrap (achievements, stats), so a new
`steamworks` or `taffy` release, compatible or not, can come with any Ponko
release without breaking the stable API. `tests/third_party_api.rs` checks
the API listing (`api/ponko/docs-rs.txt`) for `steamworks` and `taffy` types
on items without an `unstable_` name, apart from the unstable items it lists
with their reason.

## Minimum Rust version (MSRV)

Ponko builds with **Rust 1.95** and newer (`rust-version` in Cargo.toml;
the `msrv` job of `scripts/checks.yml` checks it). The MSRV may rise in a minor release (0.y.0), never in a
patch release, and the CHANGELOG says so. It follows the dependencies
(wgpu, egui, rapier) and stays at least a few releases behind stable.

## C ABI

The C ABI has its own version, `ponko_abi_version()` and `PONKO_ABI_VERSION`
in `ponko.h` (currently **2**). It changes whenever an existing function,
struct layout or enum value changes incompatibly, which only happens in a
minor release (0.y.0), never in a patch release; the CHANGELOG says so.
Within an ABI version, releases only add functions and enum values, and
existing struct layouts never change, except for the functions `ponko.h`
marks `/* Unstable: ... */` and the types only they use
([Unstable](#unstable)). Programs that load the library
dynamically check the version at startup:

```c
if (ponko_abi_version() != PONKO_ABI_VERSION) { /* built against another version */ }
```

A failing call returns its `PonkoStatus`, and `ponko_last_error()` has its
message. `ponko_last_error_kind()` says what kind of failure it was, as a
`PonkoErrorKind` that mirrors Rust's `ponko::error::ErrorKind` (`PONKO_ERROR_NOT_FOUND`,
`_IO`, `_DECODE`, `_SHADER`, `_INVALID`, ..., `_OTHER`); new kinds can arrive
in any release, so a `switch` needs a `default:`. Statuses don't change
with it: a call that returned `PONKO_INVALID_ARGUMENT` for a missing file
still does, and says `PONKO_ERROR_NOT_FOUND` as its kind. The C++ wrapper
throws `ponko::error`, a `std::runtime_error` with `kind()`.

New statuses can arrive like new kinds, so treat any status but `PONKO_OK`
as a failure. `PONKO_UNSUPPORTED` means this machine or build can't do it:
`ponko_game_run` returns it when the game can't start here (no usable GPU
or graphics device, no window or event loop, a build without the `window`
feature), so a launcher can show its own message or fall back. Releases
before it returned `PONKO_INVALID_ARGUMENT` there; that is the one status
that changed, and only for those startup failures.

### Versioned descriptors

ABI 2 settings structs (`PonkoMaterialDesc`, `PonkoNavBakeSettings`,
`PonkoLighting`, `PonkoCollider`, ...) have fixed layouts, so a release can't
add a field to them. Settings that will grow get a versioned descriptor
next to them, named `...Ex`, and their own entry points
(`ponko_ctx_create_material_ex`, `ponko_ctx_bake_navmesh_ex`,
`ponko_ctx_set_lighting_ex`, `ponko_set_collider_ex`, the
`ponko_ctx_*_ex` queries taking a `PonkoQueryFilterEx`,
`ponko_ctx_set_post_ex`, `ponko_ctx_set_particle_emitter3d_ex`,
`ponko_ctx_set_camera3d_ex`, `ponko_ctx_set_target_cameras_ex`). The ABI 2 structs
and calls stay as they are, and the layout checks keep them that way. Every
descriptor follows these rules:

- **Header first.** It starts with `uint32_t struct_size` and
  `uint32_t version`. The caller sets them to `sizeof` the struct and its
  `PONKO_..._VERSION` from the header it compiled against, then fills the
  fields with the struct's `..._defaults` (or `..._from`) call, which writes
  only what that version has:

  ```c
  PonkoLightingEx l = {.struct_size = sizeof l, .version = PONKO_LIGHTING_EX_VERSION};
  ponko_ctx_lighting_ex(ctx, &l);
  l.shadow_sun_size = 1.5;
  ponko_ctx_set_lighting_ex(ctx, &l);
  ```

- **Fields only grow at the end.** A new version appends fields after the
  last one and bumps `PONKO_..._VERSION`; existing fields never move or
  change meaning. An ABI 2 struct embedded in a descriptor (its first field
  after the header) stays that struct.
- **Old callers get defaults.** The library reads and writes only the
  fields of the caller's `version`: fields added later get their defaults
  when it reads (the engine's default, or for a `set` call the current
  value, as each call documents), and are left alone in the caller's memory
  when it writes. A newer caller's larger struct is fine: the library
  ignores the fields past the versions it knows.
- **Refused, not guessed.** `version` 0 (the header wasn't set), a version
  newer than the library knows (the program needs a newer library), a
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
  no entry on `scripts/rust-only.txt`.

ABI 3 makes the `...Ex` forms the only ones and keeps their names, suffix
included ([Planned for ABI 3](#planned-for-abi-3)); until then both stay.

### Planned for ABI 3

What the next C ABI version changes is decided and written down before it
ships, so programs can prepare: the guide's
[The 1.0 C ABI](book/src/c-abi-1.0.md) has the full list, the naming rules,
the versioning rules after it and the migration (#390). In short:

- **Handle ids carry their kind.** Ids grow to 64 bits: the engine's id in
  the low 32 bits, `PonkoHandleKind` plus one in the top 8, 0 there meaning
  "not tagged" (so `{0}` keeps meaning the built-in font, texture and
  material). Calls check the kind of the ids they are given. The handles
  chapter of the guide, "The kind in the id, from ABI 3", has the details
  and why the kind doesn't fit in 32 bits.
- **The 50 ABI 2 settings calls that have a versioned `_ex` successor go**;
  the `_ex` calls stay, under their `_ex` names.
- **Three old names go**: `ponko_get_collider_ex` (now `ponko_collider_ex`),
  `ponko_gltf_scene_load` (now `ponko_ctx_load_gltf_scene`) and
  `ponko_ctx_ui_push_screen` (use `ponko_ctx_ui_push_screen_with_mode`).

`ponko.h` marks every function ABI 3 removes with
`PONKO_DEPRECATED_WITH_NOTE("...")`, which names the replacement. In 0.3.0
the marks warn by default; on `main` they are still silent unless a program
defines `PONKO_WARN_DEPRECATED` (#1110). ABI 3 ships in the first minor
release after 0.3.0, and 1.0's ABI is ABI 3.

The C and C++ names stay flat (`ponko_ctx_cast_ray_filtered`,
`ctx.graphics_quality()`, ...) even where the Rust API groups things into
modules and services.

## Shaders

A game's WGSL (material, sprite and sky shaders, screen and target effects,
compute passes) is compiled as one module with the engine's code around it,
and WGSL has one namespace per module. Every name the engine declares there
is one the game's code can't declare too, so a new engine name could stop a
game's shader from compiling. To keep patch releases compatible for shader
authors, the engine reserves the prefix **`ponko_`**:

- The names the engine had in scope of a game's shader at 0.2.0-rc.1 stay;
  every name it adds after that starts with `ponko_` (helpers such as
  `ponko_terrain_height`, internal functions and bindings, and new hooks
  such as `ponko_drawn_position`).
- A game's shader doesn't declare names that start with `ponko_`, other
  than the hooks documented under the prefix. Any other name is the game's,
  and no later 0.x release takes it.
- An opt-in directive may bring the names it documents: a material shader
  whose first line is `// ponko: material inputs` also gets `custom_extra`
  and `custom_globals` (and with `+ textures`, `custom_texture2`,
  `custom_texture3` and `custom_array3`).

The guide's [Names the engine reserves](book/src/3d.md#names-the-engine-reserves)
has the details. 0.2.0-rc.1 itself did not state this rule; it holds from
0.3.0 on, and nothing that release had in scope was renamed for it.

## Saved worlds

`World::save` writes JSON tagged `"format": "ponko-world"` and a save version
(currently 1). A release reads every save version that earlier 0.x releases
wrote; a release that changes the format says so in the CHANGELOG and still
loads the older versions. Your own components are yours to migrate: give a
component `#[serde(default)]` and saves written before you added a field
still load.

The binary save format (`SaveFormat::Binary`) holds the same save, so the
same promise covers it, and it starts with a layout number of its own
(currently 1): a release reads every layout earlier 0.x releases wrote. JSON
saves keep loading next to it.

`World::load` refuses entity ids whose index is far beyond what the save
needs (the exact bound is in its docs), so a corrupt or hostile file can't
make the world allocate a huge entity table. Saves the engine writes stay
within it unless the world once had over 4 million entities alive and was
saved with under an eighth of them; such a save still loads back into the
world that wrote it.

## Compatibility checks

The promises above are tested against retained baselines, not only against
what the current revision generates. A baseline is a small fixture recorded at
a named engine revision with its provenance next to it; it is never edited to
make a test pass.

| Contract | Baseline | Check |
|---|---|---|
| Saved worlds, scenes and prefabs | `tests/fixtures/saves/` | `tests/save_compat.rs`, `tests/prefab_compat.rs` |
| MCP tools and parameters | `crates/ponko_mcp/tests/fixtures/` | `crates/ponko_mcp/tests/contract.rs` |
| C ABI header and layouts | `crates/ponko_ffi/tests/fixtures/abi/` | `crates/ponko_ffi/tests/abi_compat.rs`, `examples/cpp/abi_baseline.c` |
| Names in scope of a game's shaders ([Shaders](#shaders)) | `tests/fixtures/shaders/engine-names-0.2.0-rc.1.txt` | `src/render/gpu3d/shader_namespace_test.rs` |
| Files every release wrote: saved worlds (JSON and binary), scenes, prefabs, asset packs | `tests/fixtures/releases/<tag>/` | `tests/release_compat.rs` |
| Datagrams every release sent: message and lockstep hellos, a message host's version refusal | `tests/fixtures/releases/<tag>/*.bin` | `every_releases_*` tests in `src/net/messages.rs` and `src/net/lockstep_conformance.rs` |
| The `ponko.h` every release shipped | `tests/fixtures/releases/<tag>/ponko.h` | `crates/ponko_ffi/tests/abi_compat.rs` |
| Rust API breaks, by branch and, from 1.0 on, by major | the newest release on crates.io | `scripts/semver-checks.py` (the `semver` job) |

`scripts/release-fixtures.py generate <tag>` records a release's folder by
building the tag's own engine, once per release (RELEASING.md, step 8);
`release-fixtures.py check` fails when a tag has no folder or a recorded
file changed. The `compat` job of `scripts/checks.yml` runs all of the
release checks.

Additions pass: new MCP tools and optional parameters, new C functions and enum
constants. So do changes to the experimental C items that
`scripts/experimental-api.txt` lists ([Unstable](#unstable)). A removed or changed tool, parameter, function or struct layout, a
new required MCP parameter, or a parameter that accepts fewer values fails with
a message naming it. Each fixture folder's README says how to retain a new
baseline after an intentional breaking change.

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
  implementation such as the `libm` crate.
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
