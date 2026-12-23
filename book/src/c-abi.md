# The C ABI

<!-- Maturity: not a feature. The rules for the names, shapes and version of
     the C ABI (issue #390). -->

How the names in `ponko.h` are formed, what its structs and calls look like,
and what its version means. [C and C++](c-cpp.md) shows how to use it.

## Names stay flat

The Rust API groups its calls into services reached from `Ctx`
(`ctx.physics()`, `ctx.audio()`, `ctx.ui()`). The C API
doesn't follow, for these reasons:

- **The names get longer and say the same.** More than half of the
  functions in `ponko.h` are `ponko_ctx_*`, and most would gain a word.
- **C gains nothing from the grouping.** In Rust a service is a borrow of
  one part of the context, so two services can be used at once and the
  borrow checker knows what each touches. A C call takes the whole
  `PonkoCtx *` either way. The names are already unique, and a prefix search
  (`ponko_ctx_cast_`, `ponko_ctx_ui_`) finds a family as well as a service
  prefix would.
- **Grouping belongs in the C++ wrapper, if anywhere.** `ponko.hpp` is
  header-only, so it can add grouped accessors
  (`ctx.physics().cast_ray(...)`) beside the flat methods at any time.

### The naming rules

Every C name follows these; `scripts/check-naming.py`-style checks and the
review keep new names to them.

1. **Receiver first.** A function is `ponko_<receiver>_<what>`, where the
   receiver is the object its first parameter points to: `ponko_ctx_*` takes
   a `PonkoCtx *`, `ponko_world_*` a `PonkoWorld *`, `ponko_game_*` a
   `PonkoGame *`, `ponko_nav_*` a `PonkoNav *`, and so on. Two families are
   deliberately short, because they mirror Rust's `World` and are the most
   used calls of all: the ECS core on a `PonkoWorld *` (`ponko_spawn`,
   `ponko_despawn`, `ponko_get`, `ponko_set`, `ponko_remove`, `ponko_query*`,
   `ponko_is_alive`, the hierarchy calls `ponko_set_parent` to
   `ponko_despawn_recursive`, `ponko_resource_*`, the built-in component ids
   `ponko_<component>_component`, and the per-component accessors such as
   `ponko_sprite_flip` and `ponko_collider_groups`).
2. **Getters are the noun, setters say `set_`.** `ponko_ctx_lighting_ex` /
   `ponko_ctx_set_lighting_ex`, `ponko_collider_groups` /
   `ponko_set_collider_groups`. A boolean getter reads as Rust's does
   (`ponko_ctx_is_physics_paused`, `ponko_ctx_ui_fades_as_group`). No
   `get_` prefix.
3. **2D and 3D are glued to the noun:** `collider3d`, `cast_ray2d`,
   `particle_emitter3d` (147 names do this).
4. **`_ex` marks a versioned form.** A call ending in `_ex` takes or fills a
   struct that starts with `struct_size` and `version`
   ([Settings that can grow](c-cpp.md#settings-that-can-grow)), or is
   the longer form of a short call that stays (`ponko_ctx_draw_ex`,
   `ponko_ctx_measure_text_ex`, `ponko_ctx_navmesh_find_path_ex`).
5. **A C name is its Rust method's name**, with the receiver in front:
   `World::set_parent` is `ponko_set_parent`, `Ui::fades_as_group` is
   `ponko_ctx_ui_fades_as_group`. When the Rust name changes, the C name
   changes with it.

Names that look odd but mirror Rust are right (rule 5):
`ponko_ctx_window_set_cap_3d_to_native_pixels` is
`Window::set_cap_3d_to_native_pixels`.

## Structs and calls

- **Settings that may get new fields are versioned descriptors**: they start
  with `struct_size` and `version`, and new fields go at the end with a higher
  version ([Settings that can grow](c-cpp.md#settings-that-can-grow)). A
  settings call has one form. The `..._defaults` call takes a pointer, since a
  struct that can grow can't be returned by value: the caller's idea of its size
  would decide where it is written. (`ponko_crowd_desc_defaults` still returns
  one.)
- **Result structs and plain values** (`PonkoRayHit`, `PonkoHit3D`,
  `PonkoVec2`, `PonkoColor`, `PonkoTransform2D`, ...) have no header.
- **Enums are passed as `uint32_t`**, so a new value never changes a
  signature.
- **Handle ids are 32 bits**, without the handle's kind. `PonkoModel`,
  `PonkoAnimation`, `PonkoDecal3D` and `PonkoTerrainTile` hold handles and are
  query columns: C code reads and writes the engine's own component memory
  through them, so a wider id in C would need one in every Rust component too.
  The typed handle structs tell kinds apart instead. A new kind of handle gets a
  `PonkoHandleKind` value and a struct of its own ([Handles](handles.md#in-c)).
- **New constructors return a `PonkoStatus`** and write through an
  out-pointer. `ponko_world_new`, `ponko_game_new`, `ponko_nav_new`,
  `ponko_grid_new` and a few more return the pointer, null on failure with
  `ponko_last_error()` set.
- **`ponko_world_free` returns a status**, because a world that is busy or
  borrowed isn't freed; the other `ponko_*_free` calls return `void`.

## The version

`PONKO_ABI_VERSION` (the header) and `ponko_abi_version()` (the library) are
**3**. A program and the library it runs with have to come from the same
release: until 1.0 a minor release may change the ABI, and the version goes up
when it does. A program that was built with another version is told so:

- **C++** programs, and C programs that make the
  [check](c-cpp.md#the-abi-version), stop at startup. `ponko.hpp` throws a
  `ponko::error` that names both versions.
- **A descriptor without its header**, with a version the library doesn't know,
  or shorter than its version fails its call with `PONKO_INVALID_ARGUMENT` and a
  message that says which.

What changes at 1.0 is in [STABILITY.md](../../STABILITY.md), "After 1.0".
**Unstable calls** (`/* Unstable: ... */` in the header) are outside every
promise.
