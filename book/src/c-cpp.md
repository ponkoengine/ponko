# C and C++

> **Maturity: [tested](maturity.md).** Game: Coin Dash in C++
> (`examples/cpp/coin_dash`), played headlessly by its scenario test. Tests:
> the C and C++ test programs (`native` job) and the `ponko_ffi` tests.
> Platforms: Linux, macOS and Windows (the `native` job). Graphics: not
> involved. Missing: the C++ game is not packaged or played in a window by a
> check.

Games can be written in C++ (or plain C) as well as Rust. They use the same
engine: the same ECS, game loop, renderer, spatial grid and control endpoint
for agents. Wherever a feature exists in the C API, the chapters of this guide
show the C++ version of its examples next to the Rust one; where it doesn't,
the chapter says so.

- `include/ponko.hpp`: the C++17 wrapper, header-only. `ponko::game`,
  `ponko::ctx` and `ponko::world_view` mirror Rust's `Game`, `Ctx` and
  `World`.
- `include/ponko.h`: the C API underneath, generated from the `ponko_ffi`
  crate with cbindgen.
- One shared library, `ponko_ffi` (`libponko_ffi.dylib`/`.so`,
  `ponko_ffi.dll`).

Loops over entities run in your C++ code, over **whole component arrays**,
so a million entities never mean a million calls across the language
boundary, and `each_par` runs them on all cores.

## Get the library

**From a release.** Each release has an archive per platform, on the
[releases page](https://github.com/ponkoengine/ponko/releases), named like
`ponko-v0.2.0-macos-arm64.tar.gz`, with a `SHA256SUMS` file to check the
download against. 0.1.0 had the first three below. The plan from 0.2.0 on is
all six, but the [0.2.0 release](https://github.com/ponkoengine/ponko/releases/tag/v0.2.0)
has only `macos-arm64`, `macos-x86_64` and `windows-x86_64` so far; on Linux
and Windows on Arm, build the library from source (below) until theirs are
attached.

| Archive | Rust target | Runs on |
|---|---|---|
| `linux-x86_64.tar.gz` | `x86_64-unknown-linux-gnu` | 64-bit Intel and AMD Linux |
| `linux-arm64.tar.gz` | `aarch64-unknown-linux-gnu` | 64-bit Arm Linux, glibc 2.28 or newer |
| `macos-arm64.tar.gz` | `aarch64-apple-darwin` | Apple silicon Macs |
| `macos-x86_64.tar.gz` | `x86_64-apple-darwin` | Intel Macs |
| `windows-x86_64.zip` | `x86_64-pc-windows-msvc` | 64-bit Intel and AMD Windows |
| `windows-arm64.zip` | `aarch64-pc-windows-msvc` | Windows on Arm |

The Linux libraries also need ALSA (`libasound2`) and udev (`libudev1`),
which desktop distributions have. The Linux archives are built for glibc 2.28
(Debian 10, Ubuntu 18.10, RHEL 8 and newer); each release runs the C and C++
test programs against the `linux-arm64` one on glibc 2.28 itself, and
the Windows on Arm one on a Windows on Arm machine. The two macOS archives are separate: for a
universal library, join them with `lipo -create`. Each archive holds

- `include/`: `ponko.h` and `ponko.hpp`, matching the library next to them;
- `lib/`: `ponko_ffi` as a shared library (`libponko_ffi.so`,
  `libponko_ffi.dylib`, or `ponko_ffi.dll` with its import library
  `ponko_ffi.dll.lib`);
- `lib/cmake/ponko/`: the CMake package, for `find_package(ponko)`;
- the licenses, `NOTICE`, and `THIRD-PARTY-NOTICES.txt` with the license of
  every library linked into `ponko_ffi`. Ship that file with your game.

**A first program from the archive.** Unpack the archive, then make a
folder for the game with three things in it: `main.cpp`, an `assets/`
folder with a picture saved as `assets/crab.png` (any PNG, for example
[the engine's own](https://raw.githubusercontent.com/ponkoengine/ponko/main/assets/crab.png)),
and a `CMakeLists.txt`. `main.cpp` is the first game of
[Getting started](getting-started.md#your-first-game), with the header and a
`main` around it:

```cpp
{{#include ../../examples/cpp/first_game.cpp:program}}
```

`CMakeLists.txt` finds the archive's CMake package:

```cmake
cmake_minimum_required(VERSION 3.18)
project(my_game CXX)
find_package(ponko REQUIRED)
add_executable(my_game main.cpp)
target_link_libraries(my_game PRIVATE ponko::ponko)
ponko_bundle(my_game ASSETS assets)
```

`ponko::ponko` brings the headers, the library, threads and C++17.
`ponko_bundle` copies the library next to the program, where it looks for it,
and `assets/` next to both, where the engine looks for that: the folder
the program is in is the one you ship.

Build and run it, with `CMAKE_PREFIX_PATH` the absolute path of the unpacked
archive:

```sh
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=/path/to/ponko-v0.2.0-macos-arm64
cmake --build build --config Release
./build/my_game          # Visual Studio: .\build\Release\my_game.exe
```

A window opens with the crab; the arrow keys move it and Escape quits.
Without CMake, one compiler line does the same on macOS and Linux
(`$PONKO_DIR` as above; on Linux add `-pthread` and use `'$ORIGIN'`-style
rpaths when you ship it, see below):

```sh
c++ -std=c++17 main.cpp -I"$PONKO_DIR/include" -L"$PONKO_DIR/lib" -lponko_ffi -Wl,-rpath,"$PONKO_DIR/lib" -o my_game
```

That rpath is for running the program where it was built. To ship it, put
the library next to the program and use the relative rpath in
[Build and run the examples](#build-and-run-the-examples), as `ponko_bundle`
does.

`ponko.hpp` needs C++17 with exceptions and RTTI on, as compilers have them by
default: errors are exceptions, and components are found by their C++ type. It
stops with one `#error` under `-fno-exceptions` or `-fno-rtti` (`/EHs-c-` and
`/GR-` with Visual Studio). A game that must build without them can use the C
API, `ponko.h`.

**From source.** `cargo build -p ponko_ffi --release` builds the same library
into `target/release/`; the headers are in `include/`, and
`-Dponko_DIR=<ponko>/crates/ponko_ffi/cmake` in place of `CMAKE_PREFIX_PATH`
finds both for the `CMakeLists.txt` above. Build both from the same commit. The release libraries have `ponko_ffi`'s default features; turn other
optional parts on with `ponko_ffi`'s features (for example
`--features accessibility`, or `--features compressed-textures` for
`.ktx2` files through `ponko_ctx_load_texture`, see
[Compressed textures](drawing.md#compressed-textures)).

## Build and run the examples

From the repository root, with Rust, CMake, a C11 compiler and a C++17 compiler:

```sh
cargo build -p ponko_ffi --release
cmake -S examples/cpp -B target/native -DCMAKE_BUILD_TYPE=Release -DPONKO_LIBRARY_DIR="$PWD/target/release"
cmake --build target/native --config Release
ctest --test-dir target/native -C Release --output-on-failure
./target/native/ponko_cpp_boids                                  # window
HEADLESS=1 BOIDS=1000000 TICKS=300 ./target/native/ponko_cpp_boids
./target/native/ponko_cpp_battle                                 # the battle demo
HEADLESS=1 UNITS=1000000 TICKS=600 ./target/native/ponko_cpp_battle
```

In PowerShell, replace `$PWD` with the repository's absolute path, using
forward slashes; Visual Studio builds use `--config Release` and put programs
in `target/native/Release/`.

For the browser, `web/build-cpp.sh` builds a C or C++ game with the WASI
SDK: see [Web builds](web.md#c-and-c).

Your own game needs only the short `CMakeLists.txt`
[above](#get-the-library). With another build system: include the two headers,
link `ponko_ffi`, ship its shared library next to your executable, and put your
textures in an `assets/` folder next to it. Rebuild against the matching
header when you update the engine. Windows finds the library next to the
executable by itself. On macOS and Linux, give the program an rpath to it:
`-Wl,-rpath,@executable_path` on macOS (the library's install name is
`@rpath/libponko_ffi.dylib`, from a release or your own build) and
`-Wl,-rpath,'$ORIGIN'` on Linux.

Both headers work before or after `windows.h`, with or without `NOMINMAX`: no
name in them is one of its lowercase macros (`near`, `far`, `min`, `max`,
`small`). The camera's clipping planes are `near_plane` and `far_plane` for
that reason.

### The ABI version

`ponko_abi_version()` returns `3`, and `ponko.h` defines `PONKO_ABI_VERSION` as
`3`: the first is the loaded library, the second the header your program was
compiled against. They differ when a program is built against one release's
headers and runs with another's `ponko_ffi`. `ponko.hpp` compares them the first
time a `ponko::game` or `ponko::world` is made and throws a `ponko::error`
(kind `PONKO_ERROR_UNSUPPORTED`) that names both numbers. In C, or when you load
the library yourself, make the same check at startup:

```c
{{#include ../../examples/cpp/guide.c:abi_check}}
```

Until 1.0 a minor release may change the ABI, so rebuild a program when you take a
new library. [The C ABI](c-abi.md) has the rules for names, structs and the
version.

## A C++ game

```cpp
{{#include ../../examples/cpp/guide.cpp:first_game_full}}
```

- Systems are anything callable as `void(ponko::ctx&)`. Lambdas can capture
  your game state by reference: the game runs inside `run()`, so it outlives
  nothing it captures.
- `run(setup)` opens the window; `run_headless(ticks, setup)` runs the
  simulation alone and returns the world (see [Headless runs](headless.md)).
  Startup code can also go on the builder with `setup(fn)`, followed by
  `run()` or `run_headless(ticks)` (see
  [Setup on the builder](getting-started.md#setup-on-the-builder)); in C,
  `ponko_game_setup`.
- Errors become exceptions. An exception thrown by your system stops the game
  and comes out of `run()`; it never crosses into the engine.

## Components

C++ components are plain structs: standard-layout, trivially copyable and
trivially destructible. No `std::string`, `std::vector` or owning pointers in
components; store ids or indices and keep other objects outside the ECS.

```cpp
{{#include ../../examples/cpp/main.cpp:cpp_components}}
```

There's nothing to register: calls find a component by its C++ type, and
the engine learns about the type the first time it sees one. It's named
after the type, namespaces included (`game::Health`), which is how tools and
saves show it; `world.reflect<T>("Name", fields)` picks another name.

The built-ins are C++ types too: `ponko::transform2d` is `Transform2D`
(the same bytes as Rust), `ponko::attached` is `Attached`,
`ponko::animation` is `Animation`, `ponko::velocity` is `Velocity`, and
`ponko::sprite` is `Sprite` (spawn, get and set, but not a query parameter,
since the engine stores sprites in a Rust layout; the compiler tells you).
[Physics](physics.md) bodies and colliders, `ponko::rigid_body` and
`ponko::collider`, work like sprites.

```cpp
{{#include ../../examples/cpp/main.cpp:cpp_world}}
```

## Resources

A [resource](ecs.md#resources), the score or the player's settings, is a plain
struct too. `ctx.edit` changes it, `ctx.resource` reads a copy:

```cpp
{{#include ../../examples/cpp/guide.cpp:resources}}
```

`ctx.edit<Health>(enemy, [](Health& h) { h.value -= 10; })` changes a component
of one entity the same way. If the function throws, nothing changes; if there
is nothing to change, `edit` throws and `try_edit` returns `false`.

Text goes into a `char` array: `ponko::set_text(door.to, "cellar")`.

The usual helpers are there for `ponko::vec2`, `vec3` and `color`: `length`,
`distance`, `dot`, `normalize_or`, `lerp`, `clamp`, `clamp_length`,
`move_towards`, and `ponko::hex(0xE8D5A3)`, `parse_color("#e8d5a3")`,
`with_alpha`.

## Queries and threads

`world.each(fn)` calls your function for every entity with the components
it takes (see [Queries](ecs.md#queries)); `world.query<A, B>(fn)` hands you
whole arrays instead. While a loop runs, the world and context are busy:
other world or context calls throw (C: return `PONKO_BUSY`), except

- commands: `despawn_later`, `despawn_recursive_later`, `spawn_later`,
  `set_later`, `remove_later`, applied when the system returns (in `each` and `query`, not in the `_par`
  versions);
- events: `send` and `read` (also not in the `_par` versions; see
  [Events](events.md));
- debug shapes (`debug()`, but not `frustum`), the 2D draw calls `draw`,
  `draw_rect`, `draw_line` and `draw_circle`, and `play_sound` (also not in
  the `_par` versions), so a loop can draw a bar or play a step for each
  entity it visits;
- 2D and 3D physics queries (`cast_ray` and the other casts, overlaps,
  `closest_point`, `penetrations`, and their `3d` forms such as `cast_ray3d`
  and `overlap_sphere3d`) and a third-person camera's `update_physics` (not
  in the `_par` versions), so a loop can check the ground under each body or
  have the camera follow the character. Anything that changes physics
  (gravity, impulses, bodies) is still refused inside a loop;
- reads that hand a whole array or a view once per system, so a loop needs
  no call per item (not in the `_par` versions, except the navigation view):
  `collisions_started()` and `collisions_stopped()` (C
  `ponko_ctx_collisions`, 2D and 3D contacts of this tick), `net_events()`
  (C `ponko_ctx_net_events`, replication events), and `nav_view()` (C
  `ponko_ctx_nav_view`), taken before the loop, whose `sample_position`,
  `sample_positions` and `find_path` work in `each_par` too. Read each once
  per system: a second read of the events gives only newer ones;
- world brains: `ai::each` and `ai::query` visit each entity's brain and
  blackboard with its components, and their rows are read and written in
  the `_par` versions too (C: the brain and blackboard query columns,
  `ponko_chunk_ai_brain` and the `ponko_ai_brain_*` and
  `ponko_ai_blackboard_*` calls; see [Game AI](ai.md));
- spatial queries, and the clock values `dt()`, `sim_tick()`, `random()`.

```cpp
{{#include ../../examples/cpp/guide.cpp:loop_reads}}
```

`each_par` and `query_par` split archetypes into slices and run your function
on all cores at once. It must only touch its own entity and read shared
data; that is the same rule as Rust's `par_for_each`.

To visit only the entities whose component changed, name a filter:
`world.each<ponko::changed<Health>>(fn)`. A parameter taken as `T&` counts
as a change, `const T&` doesn't; see
[Change detection](ecs.md#change-detection).

To visit only the entities that have or lack components, name `with`,
`without`, `or_` and `all_of` the same way, the C++ spelling of Rust's
`With`, `Without`, `Or` and tuples of filters:
`world.each<ponko::with<Player>, ponko::without<Dead>>(fn)`. C builds the
same filters from component ids (`ponko_filter_*`, `ponko_query_filtered`); see
[Queries](ecs.md#queries).

`each` is as fast as a hand-written loop over the arrays: 1M entities,
`position += velocity`, take 0.15 ms either way
(`examples/cpp/bench.cpp`).

Everything else stays on the thread that runs the game.

## Speed

The battle demo is a whole game, written twice: `examples/battle.rs` and
`examples/cpp/battle.cpp`. Both have flow fields, per-team grids, combat on
all cores, reinforcements and rounds. Same seed, same map, same armies
(the C++ `rng` gives the same numbers as Rust's), release builds,
`HEADLESS=1 UNITS=… TICKS=1200`:

| Units | Rust | C++ |
|---:|---:|---:|
| 20k | 0.57 ms/tick | 0.57 ms/tick |
| 200k | 4.04 ms/tick | 4.24 ms/tick |
| 1M | 18.85 ms/tick | 19.97 ms/tick |

The hot loops use views (`grid.view()`, `flow.view()`) that the header reads
inline, so nothing crosses into the engine per unit. The gap for big armies
is in rebuilding the per-team grids: Rust feeds them straight from the
units, C++ copies each team's units into an array first.

`HEADLESS=1 BOIDS=… ./ponko_cpp_boids` and `HEADLESS=1 BOIDS=… cargo run
--release --example boids` run the same flocking, release builds, on the
development Mac (arm64, 2026-11-03):

| Boids | Rust | C++ |
|---:|---:|---:|
| 100k | 3.5 ms/tick | 3.9 ms/tick |
| 1M | 31.3 ms/tick | 34.5 ms/tick |

The remaining gap is mostly the C++ version copying velocities into its own
array each tick before rebuilding its grid. Plain column updates (one million
`p += v`, `cargo run --release --example ffi_bench` vs `ponko_cpp_bench`,
which times `each` and `query`) run at the same speed in both: about 0.15 ms.

Grid queries in hot loops should use views (`ctx.spatial_view()`,
`grid.view()`): the header walks the grid inline, as Rust does. Through the
query functions, C++ boids took 41.5 ms/tick at 1M.

## Plain C

C uses the same functions without the wrapper: status codes instead of
exceptions, a `user` pointer instead of captures.

```c
{{#include ../../examples/cpp/main.c:c_world}}
```

```c
{{#include ../../examples/cpp/main.c:c_columns}}
```

A headless game in C:

```c
{{#include ../../examples/cpp/main.c:c_game}}
```

```c
{{#include ../../examples/cpp/main.c:c_run}}
```

Every call returns `PonkoStatus`; on failure `ponko_last_error()` has the
message and `ponko_last_error_kind()` its kind, a `PonkoErrorKind` that
mirrors Rust's `ponko::error::ErrorKind` (`PONKO_ERROR_NOT_FOUND`, `PONKO_ERROR_SHADER`,
..., per thread, until the next failed call). C++ throws `ponko::error`, a
`std::runtime_error` whose `kind()` is that kind. Null arguments, wrong
sizes, unknown ids, duplicate query columns and busy worlds are rejected.
Pointers you pass must still be valid: the library can't recognize a
dangling pointer or a buffer smaller than you say. Callbacks must return
normally; never let a C++ exception or `longjmp` cross them.

## Constructors and destructors

Two shapes exist, and one rule says which a new function uses.

- **New functions: a status and an out-pointer.** `enum PonkoStatus
  ponko_thing_new(args, struct PonkoThing **out)`. The status carries
  `ponko_last_error_kind()` for the failure, a null pointer can't be mistaken
  for success, and the call looks like every other. Follow this for anything
  added from now on. Today: `ponko_clip_new`, `ponko_snapshot_stream_new`,
  `ponko_interest_new`, `ponko_steam_lobby_create`, and the functions that make
  something inside a game or context and write back an id
  (`ponko_ctx_create_*`, `ponko_ctx_load_*` and `ponko_ctx_try_load_*`).
- **Older standalone objects: the pointer, null on failure.** `struct PonkoThing
  *ponko_thing_new(args)` returns null and sets `ponko_last_error()`.
  `ponko_world_new`, `ponko_game_new`, `ponko_access_new`, `ponko_action_map_new`,
  `ponko_nav_new`, `ponko_flow_new`, `ponko_grid_new`, `ponko_nav_sources_new`,
  `ponko_latest_wins_new`, `ponko_input_scenario_new`, `ponko_cells_new`,
  `ponko_memory_source_new`, `ponko_ui_access_new`, `ponko_heightfield_new`,
  `ponko_far_terrain_new`, `ponko_terrain_tile_data_new`,
  `ponko_animation_graph_builder_new` and the mesh-data and filter builders
  work this way. They keep their shape: changing
  it would break the ABI.

Destructors of owned objects are `void ponko_thing_free(struct PonkoThing *)`.
(`ponko_ctx_handle_free` is not one: it frees an engine handle by id inside a
context and returns a status like the other `ponko_ctx_*` calls.) The exception
is `ponko_world_free`, which returns a status: a world can be busy (a query is
running) or borrowed (it belongs to a game or a context), and then it is *not*
freed. `PONKO_BUSY` tells you the handle is still live and still yours, so you
don't treat it as freed. The C++ `ponko::world` destructor ignores the status
(it can't throw); its move assignment throws it.

## Errors and the `try_` loaders

Rust's `ponko::error::Error` has a kind, the asset path it is about (if any) and a
message. C has the same three for the last failure on the thread:
`ponko_last_error_kind()`, `ponko_last_error_path()` (empty when the failure
names no asset) and `ponko_last_error()`. Both texts are whole, however long,
and valid until the next failed call on the thread; copy one to keep it.
`ponko_error_kind_name(kind)` gives
a short name for logs ("not found", "decode", ...). C++ throws
`ponko::error`, with `kind()`, `path()` and `what()`, and `ponko::kind_name`.

The `try_` loaders return the error instead of panicking (Rust) or throwing
(C++): `try_load_texture`, `try_load_font`, `try_load_sound`,
`try_load_stream` and `try_load_mesh`, plus `try_load_shader`,
`try_load_effect` and `try_load_compute` in C++. C++ returns a
`ponko::result<T>`: test it like a bool, `*` or `value()` for the value (which
throws the error if it failed), `value_or(fallback)`, `error()` and `kind()`.

<div class="lang-pair">
<div>

```rust
fn gold_skin(ctx: &mut Ctx) -> Option<Texture> {
    match ctx.gfx.try_load_texture("skins/gold.png") {
        Ok(skin) => Some(skin),
        Err(e) => {
            eprintln!("{} ({:?}): {}", e.path().unwrap_or(""), e.kind(), e.message());
            None
        }
    }
}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:try_load}}
```

</div>
</div>

C: `ponko_ctx_try_load_texture`, `_font`, `_sound`, `_stream` and `_mesh`
return `PONKO_NOT_FOUND` for a missing file and `PONKO_INVALID_ARGUMENT` for
any other error, with the kind and path set, and leave the output untouched.
The older `ponko_ctx_load_texture` and friends keep their status codes; the
C++ `load_*` calls now use the `try_` functions, so the `ponko::error` they
throw has the real kind and path.

`PONKO_UNSUPPORTED` means this machine or build can't do it.
`ponko_game_run` returns it when the game can't start here: no usable GPU or
graphics device, no window or event loop, or a library built without the
`window` feature. A launcher can then show its own message or fall back to
another mode; `ponko_last_error()` says what was missing. (Earlier releases
returned `PONKO_INVALID_ARGUMENT` there.) C++'s `game::run` throws a
`ponko::error` of kind `PONKO_ERROR_UNSUPPORTED` as before. Treat any status
but `PONKO_OK` as a failure: new ones can arrive in any release.

## Settings that can grow

A C struct can't gain a field without breaking programs built against the
older header, so plain structs (`PonkoMaterialDesc`,
`PonkoNavBakeSettings`, `PonkoLighting`, `PonkoCollider`, ...) stay as they
are. Settings that grow are **versioned descriptors**: they start with
`struct_size` and `version`. Those named `...Ex` then hold a plain struct
and the fields added since; newer ones have no suffix. Set the two header fields, fill it with its
`_defaults` call (or read the current values), change what you need:

```c
{{#include ../../examples/cpp/guide.c:versioned_descriptor}}
```

The library reads only the fields of the version you compiled against, so a
program built today keeps working with a library that has added fields: they
get their defaults. It refuses a descriptor whose header wasn't set, or that
comes from a newer `ponko.h` than the library, and it never keeps a pointer
to it. The full rule is in
[STABILITY.md](../../STABILITY.md) ("Versioned descriptors").

| Descriptor | Calls | What it has beyond the plain struct |
|---|---|---|
| `PonkoMaterialDescEx` | `ponko_ctx_create_material_ex`, `ponko_ctx_update_material_ex` | the stencil state, in the same description; `masked_tint` (version 2); `unlit` and `layers` (version 3: `PonkoMaterialLayers`); `transmission` (version 4: `PonkoMaterialTransmission`, glass and diffuse transmission); shared and per-map texture transforms (version 5); custom material inputs (version 6, not in 0.2.0: on `main`, for 0.3.0) |
| `PonkoMaterialGlobals` | `ponko_ctx_set_material_globals` | sixteen shared vectors for the 3D material shaders that opt in (not in 0.2.0: on `main`, for 0.3.0) |
| `PonkoNavBakeSettingsEx` | `ponko_ctx_bake_navmesh_ex` | nothing yet: the place new bake settings go |
| `PonkoLightingEx` | `ponko_ctx_lighting_ex`, `ponko_ctx_set_lighting_ex` | `shadow_sun_size_degrees` (the sun's size for contact-hardening shadows), `shadow_sun_step` and, in version 2, `shadow_strength` |
| `PonkoLevelOptionsEx` | `ponko_ctx_spawn_level_ex` | one-way ledges, saved objects, LDtk's placement and component mappings, and what an entered level forgets, for any level |
| `PonkoColliderEx` | `ponko_set_collider_ex`, `ponko_collider_ex` | a 2D collider's collision groups and polygon corners, in one call |
| `PonkoQueryFilterEx` | the `ponko_ctx_*_ex` 2D and 3D queries | one filter for both, collision groups included |
| `PonkoPostEx` | `ponko_ctx_post_ex`, `ponko_ctx_set_post_ex`, `ponko_post_ex_lerp`, `ponko_post_blend_volumes` | split toning, depth of field and the sample count (`msaa`); version 2: `ssr_thin_objects` (thin things whole in reflections); version 3: `upscaler` (a `PonkoUpscaler`: temporal, the default, or the stretch); version 4: `auto_exposure` and its `auto_exposure_*` settings; version 5: `ssr_transparent` (reflections on transparent surfaces); version 6: auto exposure neutral band, correction and proportional speed; blending two looks, and post volumes (`PonkoPostVolume` boxes) |
| `PonkoParticleSettings3DEx` | `ponko_particle_settings3d_ex_defaults`, `ponko_ctx_set_particle_emitter3d_ex` | `softness`: soft particles; version 2 (not in 0.2.0: on `main`, for 0.3.0): `direction` (a `PonkoParticleDirection3D`), `direction_axis` and `turbulence_*` ([ambient effects](3d-effects.md#ambient-effects-directions-turbulence-and-live-changes)); `ponko_ctx_particle_set_rate`, `_set_gravity`, `_set_color_keys` and `_set_turbulence` change a live emitter |
| `PonkoCamera3DEx` | `ponko_ctx_camera3d_ex`, `ponko_ctx_set_camera3d_ex`, `ponko_camera3d_ex_from` | `occlusion_culling` and `particles` (whether it draws particles, trails and lines) |
| `PonkoTargetCameraEx` | `ponko_ctx_set_target_cameras_ex`, `ponko_ctx_target_camera_ex`, `ponko_target_camera_ex_from` | `particles`, `debug_draw`, culling box and background (version 3), per target camera |
| `PonkoDrawParams`, `PonkoTextParams` | `ponko_draw_params_defaults`, `ponko_ctx_draw_ex`, `ponko_ctx_draw_styled`; `ponko_text_params_defaults`, `ponko_ctx_draw_text_ex` | the options of drawing a texture and a text (no plain struct) |
| `PonkoIcon` | `ponko_icon_defaults`, `ponko_ctx_render_icon` | size, view direction, field of view, exposure, background and colour of an item icon; part materials are arguments |
| `PonkoWindowModeEx`, `PonkoWindowVideoModeEx` | `ponko_ctx_window_mode_ex`, `ponko_ctx_window_set_mode_ex`, `ponko_ctx_window_video_mode_ex` | new in this release (no plain struct): the [window](window.md#c-and-c) mode and a monitor's exclusive modes |
| `PonkoWindowPropertiesEx`, `PonkoWindowStateEx`, `PonkoWindowMonitorEx`, `PonkoWindowImageEx`, `PonkoWindowEventEx` | `ponko_ctx_window_properties_ex`, `ponko_ctx_window_state_ex`, `ponko_ctx_window_monitor_ex`, `ponko_ctx_window_set_icon_ex`, `ponko_ctx_window_set_cursor_image_ex`, `ponko_ctx_window_event_ex` | new in this release: requested and reported window state, monitors, icon and cursor images, window events |
| `PonkoCrashReports`, `PonkoTouchControlsDesc`, `PonkoSliceLoader` | `ponko_game_crash_reports`, `ponko_ctx_set_touch_controls_ex`, `ponko_asset_group_add_sliced` | new in this release: [crash report](crash-reports.md#c-and-c) settings and hook, touch controls with their [styles and places](touch.md#c-and-c), [sliced loaders](loading.md#sliced-loaders-from-c) |
| `PonkoCrowdDesc`, `PonkoNavCrowdStats` | `ponko_ctx_create_crowd_ex`, `ponko_ctx_navmesh_crowd_stats` | new in this release: a crowd with [crossfading levels](crowds.md#c-and-c), the [navmesh crowd's counts](navigation3d.md#counting-the-crowds-work) |
| `PonkoWaterDesc` version 2 | `ponko_ctx_spawn_water` | `has_spectrum` and `spectrum`: a [sea from a wave spectrum](water.md#from-c-and-c) |
| `PonkoWaterDesc` version 3 | `ponko_ctx_spawn_water` | (not in 0.2.0: on `main`, for 0.3.0) `glint` and `glint_sharpness`: the [sun's glint](water.md#the-suns-glint) of the surface |
| `PonkoWaterDesc` version 4 | `ponko_ctx_spawn_water` | (not in 0.2.0: on `main`, for 0.3.0) `wind_ripple_strength`: how strong the [fine wind ripples](water.md#from-c-and-c) are |
| `PonkoWaterDesc` version 5 | `ponko_ctx_spawn_water` | (not in 0.2.0: on `main`, for 0.3.0) `bottom_shows`: how deep the [bottom can be seen](water.md#from-c-and-c) |
| `PonkoLoopbackLink` | `ponko_loopback_link_defaults`, `ponko_net_messages_loopback_link` | new in this release: an in-memory link that [loses and delays datagrams](replication.md#test-it), for native tests |
| `PonkoBuoyancyDesc` | `ponko_buoyancy_desc_box`, `_sphere`, `_points`, `ponko_ctx_set_buoyancy`, `ponko_ctx_buoyancy` | new in this release: a [floating body's](water.md#from-c-and-c) sample points, the water's density, drag and the ripple switch |
| `PonkoSweepOptions` | `ponko_mesh_sweep_defaults`, `ponko_mesh_data_sweep` | (not in 0.2.0: on `main`, for 0.3.0) the [mesh sweep's](3d-models.md#sweep-a-road-over-terrain) options (C++: `sweep_options`, which sets its own header) |
| `PonkoTerrainHeightMapDesc` | `ponko_terrain_height_map_desc`, `ponko_ctx_create_terrain_height_map` | (not in 0.2.0: on `main`, for 0.3.0) what a [terrain height map](terrain.md#terrain-height-in-a-shader) covers (C++: `terrain_height_map_of`) |
| `PonkoUploadStatsEx` | `ponko_ctx_upload_stats_ex` | the upload counters with the GPU's own time for [made textures](loading.md#c-and-c) (`gpu_created_ms`) and for the latest upload step (`gpu_upload_ms`) |

In C++ the same types are `ponko::material_desc_ex`,
`nav_bake_settings_ex`, `lighting_ex`, `collider_ex`, `query_filter_ex`,
`post_ex`, `camera3d_ex` and `target_camera_ex`.
`material_desc_ex_of(desc)`, `nav_bake_ex_defaults()`,
`lighting_ex_defaults()`, `collider_ex_of(collider)`,
`query_filter_ex_of(filter)`, `post_ex_defaults()`, `camera3d_ex_of(camera)`
and `target_camera_ex_of(camera)` fill the header for you; `ctx::lighting_ex`,
`ctx::set_lighting`, `ctx::create_material`, `ctx::update_material`,
`ctx::bake_navmesh`, `world_view::set`, `world_view::get_collider_ex`,
`ctx::post_ex`, `ctx::set_post`, `ctx::camera3d_ex`, `ctx::set_camera3d`,
`ctx::target_camera_ex` and `ctx::set_target_cameras_ex` take them. The C++
query methods keep taking `filter2d` and `filter3d`, which carry the
collision groups already, and `particle_settings` has `softness`, `direction`, `direction_along` and `turbulence` (its
`ctx::set_particle_emitter3d` calls the versioned entry point). The 3D picture's
descriptors are shown in [3D: split toning and depth of
field](3d-picture.md#split-toning-and-depth-of-field), [soft particles](3d-effects.md#soft-particles) and
[render targets](3d-shaders.md#render-targets):

```c
{{#include ../../examples/cpp/guide.c:versioned_post}}
```

An array of descriptors can't have a stride that older callers agree on, so a
list of them is passed as an array of pointers (`ponko_ctx_set_target_cameras_ex`),
and a struct that is only a plain box around one (`PonkoPostVolume`) points at
its descriptor.

`scripts/check-settings-fields.py` (part of `check-ffi-coverage.py`) keeps
this complete: every public field of a Rust settings struct (`Post`,
`ParticleSettings`, `Camera`, `Lighting`, `MaterialDesc`, ...) has a field of
the same name in its C struct or descriptor, or a line in
`scripts/settings-fields.txt` that names where C sets it, or a Rust-only entry
with its reason.

## Unstable functions

A few C functions belong to experimental features (the guide's
[maturity levels](maturity.md)): HDR output and WebRTC today. They are outside
the ABI's promise and may change or go in any release, even within an ABI
version. The header says so on the line above each one, and the C++ wrapper's
doc comment repeats it:

```text
/* Unstable: experimental (book/src/hdr.md) */
enum PonkoStatus ponko_ctx_hdr_status(struct PonkoCtx *ctx,
                                      struct PonkoHdrStatus *out_status);
```

The types only they use (`PonkoHdrOutput`, `PonkoHdrStatus`, ...) are unstable
with them. The names keep the `ponko_` prefix: when a feature becomes tested or
proven, its functions lose the note, without a rename.
`grep -n "Unstable:" ponko.h` lists them.
In Rust the same items keep their names too; STABILITY.md, "Unstable", lists
them.

## C functions without a C++ wrapper

Every C function in `ponko.h` has a C++ wrapper in `ponko.hpp`, except these,
where C++ does the same thing another way:

| C function | In C++ |
|---|---|
| `ponko_ctx_load_texture`, `ponko_ctx_load_mesh`, `ponko_ctx_load_sound`, `ponko_ctx_load_stream`, `ponko_ctx_load_font` | `ctx::load_*` call the `ponko_ctx_try_load_*` functions, so the `ponko::error` they throw has the kind and path |
| `ponko_query`, `ponko_query_par` | `world_view::each` and `query` (and the `_par` versions) call `ponko_query_with`, `ponko_query_filtered` or `ponko_query_cached`, which also take change filters |
| `ponko_filter_check` | `with`, `without`, `or_` and `all_of` are C++ types; the query checks them when it runs |
| `ponko_quat_mul`, `ponko_quat_rotate` | `quat * quat` and `quat * vec3`, inline, with the same results |
| `ponko_entity_bits` | `ponko::bits(entity)`, inline |
| `ponko_ctx_spawn_level`, `ponko_ctx_spawn_level_without_saved_objects`, `ponko_ctx_spawn_ldtk_level` | `ctx::spawn_level` and `ctx::spawn_ldtk_level` call `ponko_ctx_spawn_level_ex`, which has every option |
| `ponko_ui_sounds_default` | `ponko::ui::sounds` starts with the same values |
| `ponko_text2d_default`, `ponko_text3d_default` | `ponko::text2d{}`, `ponko::text3d{}`: their member initializers are the same defaults |
| `ponko_game_plugin` | `game::plugin(object)`, for any object with `build(ponko::game&)` and an optional `setup(ponko::ctx&)` |
| `ponko_ctx_spawn_later` | `ctx::spawn_later` calls `ponko_ctx_spawn_later_entity`, so it can return the new entity |
| `ponko_ctx_cast_ray_filtered`, `ponko_ctx_overlap_ball` (2D) | `ctx::cast_ray_filtered` and `ctx::overlap_ball` call `ponko_ctx_cast_ray2d_ex` and `ponko_ctx_overlap_circle2d_ex`, which also take the `filter2d`'s collision groups |
| `ponko_ctx_navmesh_find_path`, `ponko_nav_view_find_path` | `ctx::navmesh_find_path` and `nav_view::find_path` call the `_ex` forms, which also say why there is no path |

`scripts/check-cpp-api.py` keeps this true: it fails when a C function has no
C++ wrapper and isn't on this list (`scripts/cpp-c-only.txt`, with the reasons).
The same check requires a `///` doc comment on every public declaration in
`ponko.hpp`, which is the C++ API reference: what each call does, its units,
who owns what, and what it throws. The C and C++ snippets in this guide come
from `examples/cpp` (`guide.cpp`, `guide.c` and the examples), which the native
check builds and runs.

## Reading game state and extending loading

- `ponko_game_state_hud` (`game::state_hud`) shows a HUD from a UI file while
  a state is on the stack, `ponko_ctx_go_to_level` (`go_to_level`) goes to a
  level that is as it was left, and `ponko_ctx_forget_levels`
  (`forget_levels`) begins a new game.
- `ponko_ctx_bake_nav_grid` (`nav_grid::bake_level`) makes the 2D grid for
  flow fields from the walls of the level that is in the world.
- Camera rigs expose the active target, an entity's held-item offset, and the
  view-model lens. These are optional in C++; pass an empty option to clear a
  held item or lens. In C, set the lens descriptor’s size and version before
  calling `ponko_view_model_defaults`. Pass a null descriptor to clear it.
- Retained UI exposes the screen's mode, the number field's range and step,
  the list's total length, and the tooltip text. Read individual visible
  rows with the list-item accessor after a rows-shown event.
- Register named draw flags on the game builder. Read or change a registered
  flag from the debug context. A flag is effective only when debug drawing
  is enabled.
- Use `ponko_ctx_visit_ldtk_levels` to read each level's world, position, and
  pixel dimensions. Copy text you need after the callback returns.
  The C++ `ponko::ldtk_levels` helper returns a vector with owning strings.
- Register custom methods on the control endpoint with
  `ponko_game_control_method` or C++ `game::control_method`. The callback
  runs through the existing authenticated endpoint and receives JSON-RPC
  parameters for the duration of the call. It can return a result or report
  an error for that request.
- Register a one-shot asset decoder with `ponko_asset_group_add_decoder`.
  Supply a `PonkoSliceLoader` with `start` and a null `step`. The loader
  receives temporary bytes and may run on a worker. A successful call to
  `ponko_ctx_take_asset_group_decoded` transfers ownership of the result.
  In C++, use `asset_group::decoded` and
  `ctx::take_asset_group_decoded<T>` to take it as a unique pointer.

## A complete game: Coin Dash in C++

`examples/cpp/coin_dash` is the reference game
[Coin Dash](packaging.md) written again on `ponko.hpp`, with the same rules,
screens, controls, settings, saves and sounds: a title screen, a settings
screen on the retained UI (UI scale, volume, rebinding, language), rounds
against the clock, a pause, a result screen and a saved best time, in English
and Arabic. It is three files:

- `game.hpp`: the whole game, in the same layers as the Rust one, each a
  plugin: `PlayerInput` (the actions, and the keys, pad and touch controls
  bound to them), `Rules` (the game, on the fixed tick, reading only the
  actions and the world),
  `Drawing` (sprites, text, sounds) and `SettingsScreen`.
- `main.cpp`: the program. Without arguments it opens a window;
  `--smoke headless` plays itself from the title screen through the settings
  and a won round and prints a JSON report of what it saw.
- `scenarios.cpp`: the tests, run by `ctest` with no window and no GPU.

The rules plugin shows the pattern the port follows: the screens are game
states (a `uint32_t` enum), every resource is a plain struct, and the two
resources tools care about are reflected, so the control endpoint and
scenario checks read them by name, and `storage_load` keeps one in a file:

```cpp
{{#include ../../examples/cpp/coin_dash/game.hpp:rules_plugin}}
```

The whole game is the four plugins; `build` adds the seed and the app id (the
saves go in the player's data folder, `PONKO_DATA_DIR` moves it):

```cpp
{{#include ../../examples/cpp/coin_dash/game.hpp:whole_game}}
```

### The same tests as the Rust game

The Rust game's menu and key-press tests (`tests/coin_dash_menus.rs`,
`tests/coin_dash.rs`) keep their [input scenarios](actions.md#input-scenarios)
in `examples/coin_dash/scenarios/*.json` and check, on every run, that the
scenario they built is still the one in the file (`PONKO_UPDATE_SCENARIOS=1`
rewrites the files after a deliberate change). The C++ test plays the same
rounds (`session.json`) and makes the same assertions. Its settings screen is
its own, so its menus have their own file,
`examples/cpp/coin_dash/scenarios/menus.json`. Both are read through
`ponko::input_scenario::from_json` and played headlessly:

```cpp
{{#include ../../examples/cpp/coin_dash/scenarios.cpp:scenario_file}}
```

`headless_frames(true)` runs the frame systems and the retained UI on every
tick, so the scenario's `expect_ui` steps see the settings screen. A scenario
built in C++ can check the reflected resources by their C++ names:

```cpp
{{#include ../../examples/cpp/coin_dash/scenarios.cpp:resource_checks}}
```

The `native` job builds both programs and runs `cpp_coin_dash_scenarios`
and `cpp_coin_dash_smoke` with the other C and C++ tests.

### Where the port differs

- The chosen keys and buttons are saved in their own file, `controls.json`,
  in the engine's action-map JSON (`action_map::to_json`); the Rust game keeps
  them in `settings.json` by its enum names.
- Keys are shown by the engine's key labels (`ctx.key_label`), which follow
  the keyboard layout.
- Its files go in their own folder (app id `coin-dash-cpp`), so the two
  builds never read each other's settings.
- The library is built with text shaping, so Arabic is always offered.

Writing the port added the C functions it was missing:
`ponko_world_clear` (`world_view::clear`), `ponko_world_state`
(`world_view::state<S>()`, the state of a world a headless run returned),
`ponko_ctx_strings_number` (`ctx::format_number`),
`ponko_ctx_strings_revision` (`ctx::strings_revision`) and
`ponko_ctx_storage_is_available` (`ctx::storage_is_available`).

## Still Rust-only

C and C++ resources and components are plain structs (no `std::string`
or `std::vector` inside), copied in and out.

Most chapters show Rust and C++ side by side. These features exist only in
Rust today; the chapters say so where they use them.
`scripts/check-ffi-coverage.py` checks that every name still exists in the
Rust source and has no C function of its own, so a row goes away when its C
binding arrives. It also stops a new method of `Ctx` or `Game` that is neither
bound nor listed here:

| Rust feature | Where | From C and C++ |
|---|---|---|
| `MeshData::sweep_chunks` | [Sweep a road over terrain](3d-models.md#sweep-a-road-over-terrain) | Native callers can build one mesh with `ponko_mesh_data_sweep` or `ponko::mesh_data::sweep` |
| `Console::run` | [Developer console](control.md#c-and-c) | The retained console and the control endpoint run registered native commands outside a borrowed native context |
| `Assets::scene_asset_field` | [Asset sources](asset-sources.md) | C components have no text fields to name an asset in; load what a scene needs before `load_scene` |
| `Assets::image_limit_sources` | [Image size limits](security.md#tighter-limits-for-a-source-you-dont-trust) | C and C++ read the limits of a source whose id they know (`ponko_ctx_source_image_limits`); the control endpoint's `assets.image_limits` lists every source that has limits |
| `PackSource` | [Asset sources](asset-sources.md#packs) | C and C++ games read the default `assets.pack` like Rust games; a pack of their own can be read through `ponko_ctx_add_asset_source` |
| `ModPack::from_files`, `ModSet::problems` | [Mods](mods.md#in-c-and-c) | Mod packs mount by path or from bytes in memory (`ponko_ctx_mount_mods`, `ponko_ctx_mount_mods_from_memory`, `ctx.mount_mods`, `ctx.mount_mods_from_memory`; `ponko pack` makes one from loose files), and a refused set reports its first problem |
| `ModSet::code_limits`, `ModCode::take_log` | [Mods](mods.md#in-c-and-c) | C and C++ call code mods (`ponko_ctx_mod_function`, `ponko_ctx_mod_call`, `ctx.call_mod`; the library built with `mods-wasm`) with the default fuel and memory limits, and don't read the mods' log |
| `Query::with_lookup`, `World::get_many_mut` | [Entities, components, queries](ecs.md#borrowing-several-things-at-once) | Generic borrows; component pointers from `get` don't borrow |
| `World::query_ref` | [Entities, components, queries](ecs.md#read-only-queries-on-a-shared-world) | C and C++ queries read through component pointers and need no exclusive borrow of the world |
| `endpoint::Endpoint` | [Tools and agents](control.md) | A game's own endpoint is there (`game.control_endpoint(true)`); one for a tool that is no game is not |
| `SystemView` | [Declared system access](system-access.md) | C and C++ systems take the whole `ctx`, so they run alone; declare their access by name |
| `Storage::write_json`, `Storage::read_json` | [Saves and settings](storage.md#save-slots) | Generic over Rust types; C and C++ save a reflected resource as JSON (`storage_write_json<T>`, `storage_read_json<T>`; C `ponko_resource_json`, `ponko_resource_set_json`) |
| `SaveFormat`, `Ctx::save_world_in_background` | [Saves and settings](storage.md#large-worlds) | Not bound yet: save slots are JSON, written on the game's thread by `ponko_ctx_save_world`; `ponko_ctx_load_world` reads binary slots too |
| `UiAccessAdapter::for_ns_view` | [Retained game UI](ui.md#the-screen-reader-adapter) | It needs a Rust `Ui`; the engine's own window gets the adapter, and `ponko_ui_access_*` give a snapshot for one of your own |
| `NavObstacleShape` | [3D navigation meshes](navigation3d.md#obstacle-shapes) | Obstacles are unturned boxes: `ponko_ctx_set_nav_obstacle` and `ponko_ctx_set_nav_carve_obstacle` |
| `SkyShader` | [A sky of your own](3d-sky.md#a-sky-of-your-own) | The built-in atmosphere or the flat sky (`PonkoSky`); sky shaders have no C binding yet |
| `Graphics::stream_instance_cell` | [Streaming instance cells](3d-crowds.md#streaming-instance-cells) | Build a cell's matrices on your own threads, then `ponko_ctx_add_instance_cell` (`ctx::add_instance_cell`) on the game's |
| `InstanceCellData` | [Streaming instance cells](3d-crowds.md#streaming-instance-cells) | The same: matrices and colours go straight to `ponko_ctx_add_instance_cell` |
| `GamepadBackend` | [Backends and tests](controllers.md#backends-and-tests) | Native games use the built-in gamepad backend |
| `FakeSteam` | [Shipping on Steam](steam.md#testing-a-games-steam-logic) | C and C++ tests run against an absent Steam (every `ponko_steam_*` call does nothing); the fake is for Rust tests |
| `NetMessages::steam_host_with`, `SteamLobby::invite_user` | [Networking](messages.md) | Not bound yet: a Messages host's lobby is friends-only (`ponko_net_messages_steam_host`; a Sockets host takes the visibility), and invites go through the overlay (`ponko_steam_lobby_invite`) |
| `FakeGamepads` | [Backends and tests](controllers.md#backends-and-tests) | Native tests feed `ponko_ctx_feed_input` (kind 8 connects a pad) and `ponko_ctx_feed_gamepad_motion` |
| `KeyLabels::text` | [Key labels follow the keyboard layout](controllers.md#key-labels-follow-the-keyboard-layout) | Join the labels of `ponko_ctx_glyph_label` (`ctx::layout_glyph_label`) with `/`; the player's labels themselves are `ponko_ctx_key_label` |
| `InputScenario::connect_gamepad` | [Backends and tests](controllers.md#backends-and-tests) | Scenarios are JSON in C and C++: a `gamepad_connected` step takes the same `info` object |
| `Graphics::instance_cell_state` | [Streaming instance cells](3d-crowds.md#streaming-instance-cells) | The same: a cell added from C is on the GPU at once |
| `Bag`, `Items`, `Ui::bags` | [A bag with slots](cookbook/systems.md#a-bag-with-slots) | Components hold no lists there: the recipe's bag has an entity for each slot, to copy and change |
| `Ui::table`, `UiEvent::Sorted` | [Widget gallery](ui-widgets.md#tables-and-charts) | Not bound yet: a list (`add_list`) whose rows hold a label for each column, with a button for each header; the game sorts its data either way |
| `Ui::line_chart`, `Ui::bar_chart`, `Ui::sparkline` | [Widget gallery](ui-widgets.md#tables-and-charts) | Not bound yet: draw a chart's lines and bars with the immediate UI's rectangles |
| `Game::player_settings`, `Settings::set_volume`, `Settings::rebind` | [Player settings](player-settings.md) | Not bound yet: write the settings to `ponko_ctx_storage_write` yourself and apply them before the first frame |
| `TimelineEvent`, `TimelineDone` | [Timelines](timelines.md#while-it-plays) | Not bound yet: ask `is_timeline_playing`, or put the timeline into a sequence with a `call` after it |
| `Ctx::caption`, `Caption` | [Captions](captions.md) | Not bound yet: a text of your own in a menu, for as long as the sound plays |
| `Settings::set_press_once` | [Player settings](player-settings.md) | Not bound yet: keep whether the action goes on, and change it at each press |
| `Ctx::open_options`, `Ctx::close_options`, `Ctx::options_open`, `OptionsPage` | [Options page](options-page.md) | Not bound yet: a page of your own, from a [menu file](ui-files.md) or widgets |
| `Ctx::level_layer`, `Ctx::level_shape`, `Ctx::level_cell_at`, `Ctx::level_cell_center`, `Ctx::level_tile`, `Ctx::level_tile_info`, `Ctx::set_level_tile`, `Ctx::set_level_tiles` | [Maps](tiles.md#tiles-that-change-while-the-game-runs) | Not bound yet: change the `TileMap` itself (`ponko_tilemap_paint_autotile`, `world.tilemap`); the level doesn't remember that |
| `Ctx::edit_terrain`, `Ctx::reload_terrain` | [Ground from terrain files](terrain.md#ground-from-terrain-files) | Not bound yet: `ponko_ctx_terrain_tile_spawn_from_file` shows such ground as it is in its file |
| `Ctx::scatter`, `Ctx::scatter_near`, `Ctx::scatter_piece`, `Ctx::scatter_hit`, `Ctx::scatter_count`, `Ctx::remove_scatter`, `Ctx::edit_scatter`, `Ctx::reload_scatter` | [Forests, rocks and grass](terrain.md#forests-rocks-and-grass) | Not bound yet: a scene or prefab with a `ScatterFile` shows its pieces, and they are solid; an id added to its `removed` takes one away |
| `Ctx::level_terrain`, `Ctx::paint_level_terrain` | [Maps](tiles.md#terrains) | Not bound yet: keep which tile is what ground yourself |
| `Ctx::level_to_play` | [States](states.md) | Not bound yet: the editor's Play starts a C or C++ game at its own first level |
| `Ctx::fill_look`, `Ctx::look_problems` | [Looks](looks.md) | Not bound yet: what is wrong in a look file is in the log |
| `Ctx::load_actions` | [Actions](actions.md#actions-in-a-file) | Not bound yet: read the file yourself and hand its JSON to `ponko_action_map_load` |
| `Ctx::binding_label` | [Actions](actions.md#what-a-binding-is-called) | Not bound yet: `ponko_ctx_key_label` and `ponko_ctx_glyph_label` name a key and a button |
| `Ctx::set_window_mode` | [Player settings](player-settings.md) | Not bound yet: `ponko_ctx_window_set_mode_ex` sets it for the window; saving the choice is up to the game |
| `Ctx::save_world_by_region` | [Saves and settings](storage.md#saving-by-region) | Not bound yet: `ponko_ctx_save_world` writes the whole world each time |
| `Ctx::reload_material` | [Materials in files](materials.md) | Not bound yet: a changed file is read again by itself in a debug build |
| `Game::problem_reports`, `Ctx::report_problem` | [Problem reports](problem-reports.md) | Not bound yet: `ponko_crash_report` writes a [crash report](crash-reports.md) with a message of yours |
| `ponko::clips`, `Game::clip_key` | [Clips](clips.md) | `PONKO_CLIP=trailer.mp4` makes a clip of a C or C++ game that uses `ponko_game_run`, and `PONKO_RECORD_INPUT=play.json` with `PONKO_CLIP_INPUT=play.json` one of you playing; the key and recording from code are not bound yet |
| `Ctx::load_collision_mesh_with` | [3D physics](physics3d.md) | Not bound yet: scale the vertices and build it with `ponko_collision_mesh_data_trimesh` or `ponko_collision_mesh_data_convex_hull` |
| `Ctx::asset_inventory` | [Handles](handles.md#finding-a-leak) | Not bound yet: the control endpoint's `perf.get` gives the same counts under `assets` |
| `Game::run_server` | [Dedicated servers](servers.md) | Not bound yet: `ponko_game_run_headless` runs a number of ticks as fast as it can |
| `Game::draw_offscreen` | [Running without a window](headless.md#pictures-without-a-window) | Not bound yet: `PONKO_OFFSCREEN=1` does it from outside |
| `Game::project_settings` | [The project file](project.md) | Not bound yet: read the game's own settings from a JSON file of its own |
| `Game::pack_limits` | [Asset sources](asset-sources.md#packs) | Not bound yet: C and C++ games open packs with the default limits |
| `Game::order`, `Game::barrier` | [Parallel systems](parallel-systems.md#stages-and-batches) | C and C++ systems run alone, in the order they were added, so there is nothing to order |
| `Ui::desk`, `Ui::window`, `UiWindowLayout` | [Floating windows](ui-widgets.md#floating-windows) | Not bound yet: modeless screens of panels that the game places itself |
| `Ui::color_picker`, `Ui::color_button` | [Colour picker](ui-widgets.md#colour-picker) | Not bound yet: a picker built from sliders and a text field |
| `GltfScene::nav_sources` | [From Blender to the game](blender.md#navigation-meshes) | Read the nodes and their places with `ponko_ctx_load_gltf_scene`, and bake from mesh data of your own (`ponko_nav_sources_add_mesh`, `ponko_ctx_bake_navmesh_ex`) |
| `WaterGlint::low_sun` | [Water](water.md#a-low-sun) | Not bound yet: C and C++ glints are the same at every sun height (the default) |
| `Lighting::toon`, `Post::outline`, `Post::retro`, `Material::toon`, `Material::outlined` | [Drawn and retro styles](styles.md) | Not bound yet: the `style` of a level's look switches them on in native games too, and a material file can leave its material without lines (`outlined`) |
| `TargetCamera::cull_rect` | [3D](3d-shaders.md#what-a-target-camera-has-of-its-own) | Not bound yet: C and C++ target cameras cull with their whole view (the default) |
| `TargetCamera::mesh_swaps` | [3D](3d-shaders.md#what-a-target-camera-has-of-its-own) | Not bound yet: C and C++ target cameras draw every model with its own mesh (the default) |
| `TargetCamera::layer_reach` | [3D](3d-shaders.md#what-a-target-camera-has-of-its-own) | Not bound yet: C and C++ target cameras draw models out to their far plane (the default) |
| `TargetCamera::collect_only` | [3D](3d-shaders.md#what-a-target-camera-has-of-its-own) | Not bound yet: C and C++ target cameras that are pushed are drawn (the default) |
| `Icon::parts` | [3D](3d-shaders.md#item-icons) | Not bound yet: C and C++ icons draw one mesh with its part materials |
| `LightBakeScene::add_world`, `LightBakeScene::add_gltf`, `Graphics::keep_bake_sources`, `Unbaked` | [Baked lighting](3d-bake.md#baked-lighting) | C and C++ components can't be listed by mesh: add each model with `ponko_light_bake_scene_add` (`light_bake_scene::add`), and leave out the ones that shouldn't bake |
| `Graphics::set_texture_mip_limit`, `Graphics::texture_mip_limit`, `Graphics::video_memory`, `Graphics::gpu_memory` | [3D](3d-quality.md#video-memory-on-small-gpus) | No call limits mip levels or asks the system for the card's memory; the performance report's JSON has the engine's own count (`"gpu_memory"`), and a game can ship smaller textures for small GPUs |
| `Ctx::bake_level` | [Bake a level](3d-bake.md#bake-a-level) | The editor bakes the light of a level with a button; a level that names its baked light shows it in C and C++ games too |
| `BakeTexture` | [Baked lighting](3d-bake.md#baked-lighting) | Not bound yet: give a textured model its texture's average color as its albedo |
| `AnimationClip::with_property_tracks` | [Animated visibility and materials](3d-animation.md#animated-visibility-and-materials) | Not bound yet: clips loaded from files play their visibility and material tracks from C, but C can't build or read them |
| `bake_lighting_gpu` | [Baked lighting](3d-bake.md#baked-lighting) | Not bound yet: `ponko_bake_lighting` bakes the same light on the CPU |
| `LightBakeSettings::compress` | [Baked lighting](3d-bake.md#baked-lighting) | Not bound yet: C and C++ bakes are compressed, the default |
| `Smoothing` | [Client prediction](net-parts.md#your-own-player-at-once-client-prediction) | Generic over what is drawn; prediction and the input queue are bound (`ponko::prediction`), so fade the correction offset (`reconciled::before`) yourself |
| `Physics3D::move_character` | [3D physics](physics3d.md#a-walking-character) | Characters walk with the physics step only; one tick can't be replayed on its own |
| `Lockstep::accept_web`, `Lockstep::join_web`, `Lockstep::web_addr`, `NetMessages::accept_web`, `NetMessages::join_web`, `NetMessages::web_addr` | [Multiplayer in the browser](lockstep.md#in-the-browser) | Not bound yet: C and C++ hosts take UDP players only, and C and C++ web games can't join over WebSocket |
| `LobbyClient::join_web` | [Lobbies, matchmaking and relays](lobby.md#the-client) | C and C++ lobby clients join over UDP, so a C or C++ web game has none |
| `Signaling` | [Peer to peer over WebRTC](webrtc.md#with-any-signaling-channel) | C and C++ WebRTC endpoints are signaled through a lobby client (`ponko_net_messages_rtc_host`, `_rtc_join`) |
| `Replication::on_spawn`, `server_only` | [Prefabs for everyone](replication.md#spawn-prefabs-for-everyone) | Not bound yet: put the look in the prefab's file, and what only the server needs on after spawning |
| `Replication::predicted_in_level`, `Mover2D`, `Mover3D` | [Walls, slopes and moving platforms](replication.md#walls-slopes-and-moving-platforms) | Not bound yet: a predicted step written in C gets the state and the input, not the level |
| `MovingPlatform` | [Moving platforms](physics.md#moving-platforms) | Not bound yet: put it in the level's file, or set the `Velocity` of a kinematic body |
| `Replication::smooth_corrections`, `Corrected` | [Corrections](replication.md#corrections-that-do-not-jump) | Not bound yet: a component declared from C jumps to the server's value |
| `RtcConfig::turn`, `RtcConfig::relay_only`, `RtcConfig::turn_servers` | [Peer to peer over WebRTC](webrtc.md#stun-turn-and-nats) | Not bound yet: C and C++ WebRTC endpoints take STUN servers only (`stun_urls`) |
| `Lockstep::host_relay`, `Lockstep::join_relay`, `Lockstep::relay_lobby`, `NetMessages::host_relay`, `NetMessages::join_relay`, `NetMessages::relay_lobby` | [Lobbies, matchmaking and relays](lobby.md#game-sessions-through-the-relay) | Not bound yet; C and C++ games relay their own packets with `ponko_lobby_relay` |
| `NetMessages::web_peer`, `WebPeer` | [Lobbies, matchmaking and relays](lobby.md#behind-a-proxy) | For game servers behind a TLS proxy, which are Rust; C and C++ hosts take UDP players only |
| `SkeletonData::add_bone`, `SpineAtlas` | [2D skeletons](skeleton2d.md#from-c-and-c) | Skeletons come from files (Ponko's format or a Spine export and its atlas) through the assets; a memory source holds files kept in memory |
| `Plugin::dependencies` | [Plugins for other crates](plugins.md#from-c-and-c) | C plugins (`ponko_game_plugin`) have no names or dependencies and are never duplicates |
| `Ctx::project` | [The project file](project.md#code-has-the-last-word) | Not bound yet: a tool reads the same from the control endpoint's `capabilities` |
| `Ctx::why_not_visible` | [I spawned it and I can't see it](troubleshooting.md#i-spawned-it-and-i-cant-see-it) | Not bound yet: type `why 1234` in the developer console of a C or C++ game, or ask the control endpoint |
| `Ctx::order_move_2d` | [Pathfinding](pathfinding.md) | Not bound yet: 2D agents and their orders are Rust only; `ponko_ctx_order_move` sends a group in 3D |
| `Game::on_screen_messages` | [Messages on the screen](screen-messages.md) | Not bound yet: they are on in debug builds; `PONKO_MESSAGES=0` or `1` sets it for one run |
| `Game::report_slow_frames` | [When the game hangs for a moment](profiling.md#when-the-game-hangs-for-a-moment) | Not bound yet: debug builds say it, release builds don't |

System phases, system ids, setup callbacks and plugins are not on this
list. They have C and C++ calls, described in
[Systems and the frame](systems.md):

| Rust | C++ | C |
|---|---|---|
| `Game::from_project(project!())`, `ctx.load_start_level()` | `game::from_project()`, `ctx.load_start_level()` | `ponko_game_from_project`, `ponko_ctx_load_start_level` |
| `Game::add(phase, f)` | `game::add(ponko::phase::..., f)` | `ponko_game_add_system` |
| `Game::add_system(phase, f)` → `SystemId` | `game::add_system` → `ponko::system_id` | `ponko_game_add_system_id` |
| `Game::remove(id)`, `Systems::DRAW_SPRITES` | `game::remove(id)`, `ponko::systems::draw_sprites` | `ponko_game_remove`, `PONKO_SYSTEM_DRAW_SPRITES` |
| `Game::setup(f)` | `game::setup(f)` | `ponko_game_setup` |
| `Plugin`, `Game::plugin` | an object with `build` (and `setup`), `game::plugin` | `ponko_game_plugin` |

The functions in `ponko::systems` themselves add a built-in back in
another place: `ponko_game_add_builtin` (`game::add_builtin` in C++) takes
the phase and the built-in's id, and gives the physics and navmesh steps
their declarations. `ponko_builtin_access` (`access::builtin`) returns a
built-in's declaration.
