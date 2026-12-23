# The 1.0 C ABI

<!-- Maturity: not a feature. A design decision for the C ABI that 1.0 freezes
     (issue #390). -->

1.0 promises the C ABI for a long time: after it, the ABI version changes
only in a major release ([STABILITY.md](../../STABILITY.md), "C ABI"). So
everything about `ponko.h` that additions can't fix was fixed once, before
1.0, in one ABI version: **ABI 3**. This chapter is that decision (issues
#390 and #1192): how C names are formed, what ABI 3 changed and what it
kept, the versioning rules from now on, and how a program moves over.

In short:

- **C names stay flat.** They do not follow the Rust services
  (`ponko_ctx_cast_ray2d_ex`, not `ponko_ctx_physics_cast_ray2d_ex`). The
  names follow five written rules.
- **ABI 3 changed four things:** the 50 calls that took a fixed settings
  struct and had a versioned form are gone (their `..._ex` forms stay, under
  the same names), three old names are gone, the options of drawing and text
  are versioned descriptors, and two text alignment constants are named after
  what they mean. Nothing else.
- **ABI 3 ships in 0.3.0** (on `main` now), and 1.0's ABI is ABI 3,
  unchanged. A program built against an ABI 2 header (0.1 and 0.2) has to be
  rebuilt, and the library [says so](#a-program-built-against-abi-2) instead
  of crashing.

## Names stay flat

The Rust API groups its calls into services reached from `Ctx`
(`ctx.physics()`, `ctx.audio()`, `ctx.ui()`). The C API was asked to follow
(#390) and doesn't, for these reasons:

- **It would rename almost everything.** `ponko.h` declares 1,895
  functions, 1,056 of them `ponko_ctx_*`. Grouping them renames most of
  those and changes every C and C++ program written so far, to say the same
  thing in a longer name. The rename table for 1.0 should be the list of
  real mistakes, not the whole header.
- **C gains nothing from the grouping.** In Rust a service is a borrow of
  one part of the context, so two services can be used at once and the
  borrow checker knows what each touches. A C call takes the whole
  `PonkoCtx *` either way. The names are already unique, and a prefix search
  (`ponko_ctx_cast_`, `ponko_ctx_ui_`) finds a family as well as a service
  prefix would.
- **Grouping belongs in the C++ wrapper, if anywhere.** `ponko.hpp` is
  header-only and promises only source compatibility, so it can add grouped
  accessors (`ctx.physics().cast_ray(...)`) beside the flat methods in any
  minor release, without an ABI version.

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
   ([Settings that can grow](c-cpp.md#settings-that-can-grow)), or, for the
   three oldest (`ponko_ctx_draw_ex`, `ponko_ctx_draw_text_ex`,
   `ponko_ctx_measure_text_ex`), the longer form of a short call that stays.
   The suffix is permanent: ABI 3 did not rename `_ex` calls back to the
   short name (see below).
5. **A C name is its Rust method's name**, with the receiver in front:
   `World::set_parent` is `ponko_set_parent`, `Ui::fades_as_group` is
   `ponko_ctx_ui_fades_as_group`. When the Rust name changes in a minor
   release, the C name gets the new name beside the old one, as below.

Everything was checked against the rules before ABI 3, and
[three names](#2-three-old-names-are-gone) broke them. Names
that look odd but mirror Rust stay (rule 5): `ponko_ctx_window_set_cap_3d_to_native_pixels`
is `Window::set_cap_3d_to_native_pixels`. The older constructors that
return a pointer (`ponko_world_new`, `ponko_game_new`, `ponko_nav_new`,
`ponko_grid_new`, ...) also stay as they are; see "What ABI 3 kept".

## What ABI 3 changed

This is the complete list. The tables are what
[the migration script](#moving-a-program-over) reads.

### 1. One form of every settings call

ABI 2's settings structs have fixed layouts, so they can never take a new
field. Each of these calls had a versioned `_ex` form that does everything
it did; ABI 3 removed the fixed form, and the `_ex` form stays, **with its
`_ex` name**. `PonkoQueryFilter3D` (with `ponko_query_filter3d`),
`PonkoCrowdOptions` and `PonkoUiEvent` went with the calls. The other structs
(`PonkoLighting`, `PonkoPost`, `PonkoCamera3D`, `PonkoMaterialDesc`, ...) stay:
an `...Ex` struct holds one as its first field after the header, or another
call takes it.

| Removed in ABI 3 | Use instead | Struct |
|---|---|---|
| `ponko_ctx_bake_navmesh` | `ponko_ctx_bake_navmesh_ex` | `PonkoNavBakeSettings` → `PonkoNavBakeSettingsEx` |
| `ponko_ctx_camera3d` | `ponko_ctx_camera3d_ex` | `PonkoCamera3D` → `PonkoCamera3DEx` |
| `ponko_ctx_cast_box2d` | `ponko_ctx_cast_box2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_box3d` | `ponko_ctx_cast_box3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_capsule2d` | `ponko_ctx_cast_capsule2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_capsule3d` | `ponko_ctx_cast_capsule3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_circle2d` | `ponko_ctx_cast_circle2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_ray2d_all` | `ponko_ctx_cast_ray2d_all_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_ray2d` | `ponko_ctx_cast_ray2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_ray3d_all` | `ponko_ctx_cast_ray3d_all_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_ray3d` | `ponko_ctx_cast_ray3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_cast_sphere3d` | `ponko_ctx_cast_sphere3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_closest_point2d` | `ponko_ctx_closest_point2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_closest_point3d` | `ponko_ctx_closest_point3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_create_crowd` | `ponko_ctx_create_crowd_ex` | `PonkoCrowdAnimation`, `PonkoCrowdInstance`, `PonkoCrowdLevel`, `PonkoCrowdOptions` → `PonkoCrowdDesc` |
| `ponko_ctx_create_material` | `ponko_ctx_create_material_ex` | `PonkoMaterialDesc` → `PonkoMaterialDescEx` |
| `ponko_ctx_debug_arrow2d` | `ponko_ctx_debug_arrow2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_box2d` | `ponko_ctx_debug_box2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_capsule2d` | `ponko_ctx_debug_capsule2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_circle2d` | `ponko_ctx_debug_circle2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_grid2d` | `ponko_ctx_debug_grid2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_line2d` | `ponko_ctx_debug_line2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_polyline2d` | `ponko_ctx_debug_polyline2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_ray2d` | `ponko_ctx_debug_ray2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_debug_text2d` | `ponko_ctx_debug_text2d_ex` | `PonkoDebugStyle` → `PonkoDebugStyleEx` |
| `ponko_ctx_lighting` | `ponko_ctx_lighting_ex` | `PonkoLighting` → `PonkoLightingEx` |
| `ponko_ctx_live_counts` | `ponko_ctx_live_counts_ex` | `PonkoLiveCounts` → `PonkoLiveCountsEx` |
| `ponko_ctx_overlap_box2d` | `ponko_ctx_overlap_box2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_box3d` | `ponko_ctx_overlap_box3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_capsule2d` | `ponko_ctx_overlap_capsule2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_capsule3d` | `ponko_ctx_overlap_capsule3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_circle2d` | `ponko_ctx_overlap_circle2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_point2d` | `ponko_ctx_overlap_point2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_point3d` | `ponko_ctx_overlap_point3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_overlap_sphere3d` | `ponko_ctx_overlap_sphere3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_penetrations2d` | `ponko_ctx_penetrations2d_ex` | `PonkoCollisionGroups`, `PonkoQueryFilter2D` → `PonkoQueryFilterEx` |
| `ponko_ctx_penetrations3d` | `ponko_ctx_penetrations3d_ex` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx` |
| `ponko_ctx_post` | `ponko_ctx_post_ex` | `PonkoPost` → `PonkoPostEx` |
| `ponko_ctx_set_camera3d` | `ponko_ctx_set_camera3d_ex` | `PonkoCamera3D` → `PonkoCamera3DEx` |
| `ponko_ctx_set_lighting` | `ponko_ctx_set_lighting_ex` | `PonkoLighting` → `PonkoLightingEx` |
| `ponko_ctx_set_particle_emitter3d` | `ponko_ctx_set_particle_emitter3d_ex` | `PonkoParticleSettings3D` → `PonkoParticleSettings3DEx` |
| `ponko_ctx_set_post` | `ponko_ctx_set_post_ex` | `PonkoPost` → `PonkoPostEx` |
| `ponko_ctx_set_target_cameras` | `ponko_ctx_set_target_cameras_ex` | `PonkoTargetCamera` → `PonkoTargetCameraEx` |
| `ponko_ctx_set_touch_controls` | `ponko_ctx_set_touch_controls_ex` | `PonkoTouchControl` → `PonkoTouchControlsDesc` |
| `ponko_ctx_ui_frame` | `ponko_ctx_ui_frame_ex` | `PonkoUiInput` → `PonkoUiInputEx` |
| `ponko_ctx_ui_next_event` | `ponko_ctx_ui_next_event_ex` | `PonkoUiEvent` → `PonkoUiEventEx` |
| `ponko_ctx_ui_set_theme` | `ponko_ctx_ui_set_theme_ex` | `PonkoUiTheme` → `PonkoUiThemeEx` |
| `ponko_ctx_ui_theme` | `ponko_ctx_ui_theme_ex` | `PonkoUiTheme` → `PonkoUiThemeEx` |
| `ponko_ctx_update_material` | `ponko_ctx_update_material_ex` | `PonkoMaterialDesc` → `PonkoMaterialDescEx` |
| `ponko_ctx_upload_stats` | `ponko_ctx_upload_stats_ex` | `PonkoUploadStats` → `PonkoUploadStatsEx` |
| `ponko_query_filter3d` | `ponko_query_filter_ex_defaults` | `PonkoQueryFilter3D` → `PonkoQueryFilterEx`, filled through a pointer |

`ponko_ctx_draw`, `ponko_ctx_draw_text` and `ponko_ctx_measure_text` are
not on this list: they take no settings struct, they are the simple forms
of drawing and measuring, and they stay.

### 2. Three old names are gone

They broke the naming rules. The new names are in 0.3.0; the third one's has
been there since 0.2.0.

| Removed in ABI 3 | Use instead | Rule |
|---|---|---|
| `ponko_get_collider_ex` | `ponko_collider_ex` | 2: no `get_` prefix; the setter is `ponko_set_collider_ex`, the other collider getters are `ponko_collider_groups` and `ponko_collider_points` |
| `ponko_gltf_scene_load` | `ponko_ctx_load_gltf_scene` | 1: it takes a `PonkoCtx *`, so it is a `ponko_ctx_*` call, and with the other loaders it is `ponko_ctx_load_*` |
| `ponko_ctx_ui_push_screen(ctx, target, root, bool modal)` | `ponko_ctx_ui_push_screen_with_mode(ctx, target, root, PonkoUiScreenMode)` | 5: Rust's `Ui::push_screen` takes a `ScreenMode` since 0.2.0 (#873); `true` is `PONKO_UI_SCREEN_MODE_MODAL`, `false` `PONKO_UI_SCREEN_MODE_MODELESS` |

### 3. Draw and text options can grow

`PonkoDrawParams` and `PonkoTextParams` (taken by `ponko_ctx_draw_ex`,
`ponko_ctx_draw_styled` and `ponko_ctx_draw_text_ex`) were the last growing
input structs without a header. `struct_size` and `version` are now their
first fields, and their calls follow the
[descriptor rules](c-cpp.md#settings-that-can-grow). A struct that can grow
can't be returned by value either (the caller's idea of its size would
decide where it is written), so their defaults are filled through a pointer:

| Removed in ABI 3 | Use instead | What to change |
|---|---|---|
| `ponko_draw_params_default` | `ponko_draw_params_defaults` | set `struct_size` and `version` (`PONKO_DRAW_PARAMS_VERSION`), then pass its address |
| `ponko_draw_params_with_space` | `ponko_draw_params_defaults` | set the field: `params.screen = true` |
| `ponko_text_params_default` | `ponko_text_params_defaults` | set `struct_size` and `version` (`PONKO_TEXT_PARAMS_VERSION`), then pass its address |

### 4. World text alignment says start and end

Since 0.3.0 the alignment of world text follows each line's writing
direction, so "left" was the right in Arabic and Hebrew. The values are the
same:

| Renamed constant | New name |
|---|---|
| `PONKO_TEXT_ALIGN3D_LEFT` | `PONKO_TEXT_ALIGN3D_START` |
| `PONKO_TEXT_ALIGN3D_RIGHT` | `PONKO_TEXT_ALIGN3D_END` |

### And the version

`PONKO_ABI_VERSION` and `ponko_abi_version()` are 3.

## What ABI 3 kept

Each of these was considered and kept, because changing it would break
every program for consistency alone:

- **32-bit handle ids.** The plan was to put the kind of a handle into its
  id, which takes 64 bits. It was dropped. `PonkoModel`, `PonkoAnimation`,
  `PonkoDecal3D` and `PonkoTerrainTile` hold handles and are query columns: C
  code reads and writes the engine's own component memory through them, so a
  wider id in C needs one in every Rust component too, or a copy of each
  column in every query. The gain, telling apart two ids that a program kept
  as bare integers, is one the typed handle structs already give, in C and in
  C++. The calls that take any kind keep taking it next to the id
  ([Handles](handles.md#in-c)).

- **The `_ex` names.** Dropping the suffix would give an old name a new
  signature: a program that already moved to `ponko_ctx_set_lighting_ex`
  would have to move again. Keeping it makes "use the `_ex` form" the whole
  migration.
- **The constructors that return a pointer** (`ponko_world_new`,
  `ponko_game_new`, `ponko_nav_new`, `ponko_grid_new`, ...): null on failure
  with `ponko_last_error()` set. New constructors return a `PonkoStatus` and
  write through an out-pointer, as the header's preamble says; the old ones
  keep their documented convention.
- **`ponko_world_free` returning a status** (a busy or borrowed world is not
  freed) while the other `ponko_*_free` return `void`.
- **Enums passed as `uint32_t`**, so a new enum value never changes a
  signature.
- **Result structs** (`PonkoRayHit`, `PonkoHit3D`, `PonkoPenetration2D`, ...)
  and plain values (`PonkoVec2`, `PonkoColor`, `PonkoTransform2D`, ...) keep
  their layouts. What later needs more fields comes
  as a new versioned call, not as a bigger struct.
- **The flat names** (above).

## A program built against ABI 2

Such a program can't run with an ABI 3 library, and it is told so:

- **C++** programs, and C programs that make the
  [check](c-cpp.md#the-abi-version), stop at startup: `ponko_abi_version()`
  is 3 and their `PONKO_ABI_VERSION` is 2. `ponko.hpp` throws a
  `ponko::error` that names both.
- **C** programs that don't check still start. The library exports each
  removed name, which isn't in `ponko.h`, as a call that fails with
  `PONKO_INVALID_ARGUMENT` and an error saying that the program was built
  against C ABI 2, has to be rebuilt, and what to call instead. Draw and text
  options without a header are refused the same way. Calls ABI 3 didn't touch
  work as before.

## The versioning rules from ABI 3 on

These replace nothing in [STABILITY.md](../../STABILITY.md); they
are what it means for 1.0:

- **The ABI version changes only in a major release**, and then only for a
  list like the one above, written in the guide before it ships.
- **Within an ABI version, only additions:** new functions, new enum values,
  new fields at the end of a versioned descriptor (with its version
  bumped). A struct without a header never changes.
- **Every new settings struct is a versioned descriptor** from its first
  release, so the `_ex` pairs of ABI 2 don't happen again. Its `..._defaults`
  call takes a pointer; the one descriptor returned by value
  (`ponko_crowd_desc_defaults`) can't grow until it has such a call.
- **A new handle kind gets a `PonkoHandleKind` value** and a typed handle
  struct; ids are never bare integers in new calls.
- **A renamed call keeps its old name**, deprecated with
  `PONKO_DEPRECATED_WITH_NOTE`, until the next ABI version. Compilers warn at
  each call; `PONKO_NO_DEPRECATION_WARNINGS` silences them.
- **Unstable calls** (`/* Unstable: ... */` in the header) stay outside the
  promise, as today.

## Moving a program over

C++ programs (`ponko.hpp`): rebuild. The wrapper keeps its methods and calls
the new functions inside. Only code that calls the C functions itself, or
sets up a `ponko::draw_params` without `ponko::draw_defaults()` (or text
options without `text_defaults()`), changes like C code.

C programs:

1. Rename the calls, by the tables above or with the script that reads them.
   It needs only Python, and lists each call whose struct changes too:

   ```sh
   python3 scripts/migrate-abi3.py src/          # says what would change
   python3 scripts/migrate-abi3.py --write src/  # renames the calls
   ```

2. At each listed call, use the versioned struct: set its header, fill it
   with its `..._defaults` or `..._from` call or read the current values, and
   change the fields it set before.

   ```c
   /* ABI 2 */
   PonkoLighting l;
   ponko_ctx_lighting(ctx, &l);
   l.sun_intensity = 3.0f;
   ponko_ctx_set_lighting(ctx, &l);

   /* ABI 3 */
   PonkoLightingEx lx = {.struct_size = sizeof lx, .version = PONKO_LIGHTING_EX_VERSION};
   ponko_ctx_lighting_ex(ctx, &lx);
   lx.lighting.sun_intensity = 3.0f;
   ponko_ctx_set_lighting_ex(ctx, &lx);
   ```

   A 2D query's `PonkoCollisionGroups` argument goes into the filter's
   `groups`:

   ```c
   /* ABI 2 */
   ponko_ctx_cast_ray2d(ctx, origin, right, 100, filter, groups, &found, &hit);

   /* ABI 3 */
   PonkoQueryFilterEx f = {.struct_size = sizeof f, .version = PONKO_QUERY_FILTER_EX_VERSION};
   ponko_query_filter_ex_defaults(&f);
   f.groups = groups;
   ponko_ctx_cast_ray2d_ex(ctx, origin, right, 100, &f, &found, &hit);
   ```

3. Build. A call that step 2 missed passes the wrong pointer type, which
   compilers report (`-Werror=incompatible-pointer-types` makes it an error
   where it is a warning). A program that loads the library at run time
   compares `ponko_abi_version()` with `PONKO_ABI_VERSION`, as before.

A few calls are shaped differently from the ones they replace:

- `ponko_ctx_set_target_cameras_ex` takes an array of pointers, and each
  camera says whether it draws particles and debug drawing.
- The 2D debug shapes take a `PonkoDebugStyleEx` (null for the default
  style), whose `space` replaces `screen`.
- `ponko_ctx_create_crowd_ex` takes everything but the output in one
  `PonkoCrowdDesc`.

## What checks it

- `crates/ponko_ffi/tests/abi3_removed.rs`: the functions in this chapter's
  tables are gone from `ponko.h`, each replacement is there, no settings call
  has two forms, and the library refuses exactly these names.
- `examples/cpp/abi2_client.c` (in `ctest`): a program compiled against the
  `ponko.h` that v0.2.0 shipped gets those messages from the current library.
- `crates/ponko_ffi/tests/abi_compat.rs` and `examples/cpp/abi_baseline.c`
  hold every later change to the ABI 3 header and layouts recorded in
  `crates/ponko_ffi/tests/fixtures/abi/`, and to the `ponko.h` of every
  release with ABI 3.
- `python3 scripts/migrate-abi3.py --selftest`: the script against the
  tables.
