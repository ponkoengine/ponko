# The 1.0 C ABI

<!-- Maturity: not a feature. A design decision for the C ABI that 1.0 freezes
     (issue #390). -->

1.0 promises the C ABI for a long time: after it, the ABI version changes
only in a major release ([STABILITY.md](../../STABILITY.md), "C ABI"). So
everything about `ponko.h` that additions can't fix is fixed once, before
1.0, in one ABI version: **ABI 3**. This chapter is that decision (issue
#390): how C names are formed, what ABI 3 changes and what it keeps, the
versioning rules from then on, and how a program moves over. What could be
done without breaking anything is already in the library; what has to
break waits for ABI 3 and is listed here name by name.

In short:

- **C names stay flat.** They do not follow the Rust services
  (`ponko_ctx_cast_ray2d`, not `ponko_ctx_physics_cast_ray2d`). The names
  follow five written rules; the three that broke one have new names now.
- **ABI 3 changes three things:** handle ids become 64 bits with their kind
  in them, the 50 calls that take an ABI 2 settings struct with a versioned
  successor go (their `..._ex` forms stay, under the same names), and the
  three old names go. Nothing else.
- **ABI 3 ships in the first minor release after 0.3.0, and 1.0's ABI is
  ABI 3**, unchanged. Until then every name works; from 0.2.1 the header
  marks what ABI 3 removes, and `-DPONKO_WARN_DEPRECATED` turns the marks
  into compiler warnings.

## Names stay flat

The Rust API groups its calls into services reached from `Ctx`
(`ctx.physics()`, `ctx.audio()`, `ctx.ui()`). The C API was asked to follow
(#390) and doesn't, for these reasons:

- **It would rename almost everything.** `ponko.h` declares 1,939
  functions, 1,101 of them `ponko_ctx_*`. Grouping them renames most of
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
   The suffix is permanent: ABI 3 does not rename `_ex` calls back to the
   short name (see below).
5. **A C name is its Rust method's name**, with the receiver in front:
   `World::set_parent` is `ponko_set_parent`, `Ui::fades_as_group` is
   `ponko_ctx_ui_fades_as_group`. When the Rust name changes in a minor
   release, the C name gets the new name beside the old one, as below.

### Renamed now

Three names break the rules. Each has its new name in the library from
0.2.1 (the third one's since 0.2.0); the old one stays, marked deprecated,
until ABI 3 removes it.

| Old name (until ABI 3) | New name (from 0.2.1) | Rule |
|---|---|---|
| `ponko_get_collider_ex` | `ponko_collider_ex` | 2: no `get_` prefix; the setter is `ponko_set_collider_ex`, the other collider getters are `ponko_collider_groups` and `ponko_collider_points` |
| `ponko_gltf_scene_load` | `ponko_ctx_load_gltf_scene` | 1: it takes a `PonkoCtx *`, so it is a `ponko_ctx_*` call, and with the other loaders it is `ponko_ctx_load_*` |
| `ponko_ctx_ui_push_screen(ctx, target, root, bool modal)` | `ponko_ctx_ui_push_screen_with_mode(ctx, target, root, PonkoUiScreenMode)` | 5: Rust's `Ui::push_screen` takes a `ScreenMode` since 0.2.0 (#873 removes the `bool` form there in 0.3.0); `true` is `PONKO_UI_SCREEN_MODE_MODAL`, `false` `PONKO_UI_SCREEN_MODE_MODELESS` |

Everything else was checked against the rules and keeps its name. Names
that look odd but mirror Rust stay (rule 5): `ponko_ctx_window_set_cap_3d_to_native_pixels`
is `Window::set_cap_3d_to_native_pixels`. The older constructors that
return a pointer (`ponko_world_new`, `ponko_game_new`, `ponko_nav_new`,
`ponko_grid_new`, ...) also stay as they are; see "What ABI 3 keeps".

## What ABI 3 changes

This is the complete list. A program that compiles against the 0.2.1
header with `-DPONKO_WARN_DEPRECATED` and no warnings, and keeps handle
ids only in the handle structs, needs nothing but a rebuild.

### 1. Handle ids carry their kind

As decided in the handles chapter, ["The kind in the id, from ABI 3"](handles.md#the-kind-in-the-id-from-abi-3):

- Every handle struct holds a `uint64_t id`: the engine's id in the low 32
  bits, `PonkoHandleKind` plus one in the top 8, zero in between. That is
  `PonkoTexture`, `PonkoSound`, `PonkoFont`, `PonkoMesh`, `PonkoMaterial`,
  `PonkoShader`, `PonkoCompute`, `PonkoEffect`, `PonkoGpuBuffer`,
  `PonkoInstanceBatch`, the texture array and render target handles,
  `PonkoSpriteShader` and `PonkoSpriteMaterial`, and the structs that are
  handles without a kind of their own today (`PonkoInstanceCell`,
  `PonkoCrowd`, `PonkoReadback`, `PonkoModFn`), which get kinds.
- Every struct that embeds a handle changes layout with it: `PonkoSprite`,
  `PonkoModel`, `PonkoMaterialDesc(Ex)`, `PonkoSpriteMaterialDesc`,
  `PonkoTextParams`, `PonkoText3D`, `PonkoUiPaint`, `PonkoUiTheme(Ex)`,
  `PonkoLodLevel`, `PonkoCrowdDesc`, `PonkoComputePass`,
  `PonkoScreenEffect`, `PonkoTargetEffect`, `PonkoTerrainTile` and the
  others the layout fixtures list (`crates/ponko_ffi/tests/fixtures/abi/`).
- `ponko_ctx_handle_free(ctx, kind, id)` and
  `ponko_ctx_handle_is_live(ctx, kind, id, out)` lose their `kind`
  parameter: the id says it.
- `PONKO_HANDLE_NONE` becomes `UINT64_MAX`.

### 2. The ABI 2 settings calls with a versioned successor go

ABI 2's settings structs have fixed layouts, so they can never take a new
field. Each of these calls has a versioned `_ex` form that does everything
it does; ABI 3 removes the fixed form and the `_ex` form stays, **with its
`_ex` name**. The structs only these calls use (`PonkoLighting`,
`PonkoPost`, `PonkoCamera3D`, `PonkoQueryFilter2D`, `PonkoQueryFilter3D`,
`PonkoDebugStyle`, `PonkoUiInput`, `PonkoUiEvent`, `PonkoUiTheme`,
`PonkoNavBakeSettings`, `PonkoParticleSettings3D`, `PonkoTargetCamera`,
`PonkoTouchControl`, `PonkoLiveCounts`, `PonkoUploadStats`, the crowd
option structs) go with them, except where an `...Ex` struct embeds one as
its first field after the header; there it stays, as part of the `...Ex`
struct.

| Removed in ABI 3 | Use instead (already in the library) | Struct |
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

`ponko_ctx_draw`, `ponko_ctx_draw_text` and `ponko_ctx_measure_text` are
not on this list: they take no settings struct, they are the simple forms
of drawing and measuring, and they stay.

### 3. The three old names go

`ponko_get_collider_ex`, `ponko_gltf_scene_load` and `ponko_ctx_ui_push_screen` (table above).

### And the version

`PONKO_ABI_VERSION` and `ponko_abi_version()` become 3. The two growable
input structs that ABI 2 left without a header, `PonkoDrawParams` and
`PonkoTextParams` (taken by `ponko_ctx_draw_ex` and
`ponko_ctx_draw_text_ex`), get `struct_size` and `version` as their first
fields, since their layout changes with the handles anyway; their calls
then follow the descriptor rules.

## What ABI 3 keeps

Each of these was considered and kept, because changing it would break
every program for consistency alone:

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
  their layouts beyond the handle width. What later needs more fields comes
  as a new versioned call, not as a bigger struct.
- **The flat names** (above).

## When

1. **0.2.1** (additive): the two new names; every name ABI 3 removes is
   marked deprecated in `ponko.h` (`PONKO_DEPRECATED_WITH_NOTE("...")`,
   naming the replacement). The marks are silent unless a program defines
   `PONKO_WARN_DEPRECATED` before including the header: a patch release
   doesn't add warnings to a build that was clean.
2. **0.3.0**: the marks warn by default; `PONKO_NO_DEPRECATION_WARNINGS`
   silences them. Nothing is removed.
3. **The minor after 0.3.0**: ABI 3, as listed above, in one release with
   its migration entries. That ABI is 1.0's. If 1.0 is declared without
   another minor in between, ABI 3 still ships in a 0.x minor first, as
   STABILITY.md requires ("1.0 itself breaks nothing").

## The versioning rules from ABI 3 on

These replace nothing in [STABILITY.md](../../STABILITY.md); they
are what it means for 1.0:

- **The ABI version changes only in a major release**, and then only for a
  list like the one above, written in the guide before it ships.
- **Within an ABI version, only additions:** new functions, new enum values,
  new fields at the end of a versioned descriptor (with its version
  bumped). A struct without a header never changes.
- **Every new settings struct is a versioned descriptor** from its first
  release, so the `_ex` pairs of ABI 2 don't happen again.
- **A new handle kind gets a `PonkoHandleKind` value** and a typed handle
  struct; ids are never bare integers in new calls.
- **A renamed call keeps its old name**, deprecated with
  `PONKO_DEPRECATED_WITH_NOTE`, until the next ABI version.
- **Unstable calls** (`/* Unstable: ... */` in the header) stay outside the
  promise, as today.

## Moving a program over

C, now (0.2.x):

1. Build with `-DPONKO_WARN_DEPRECATED`. Every warning names the call to use
   instead; the tables above say the same. A settings call moves to its
   `_ex` form by setting the header, filling the struct with its
   `..._defaults` or `..._from` call, and changing the fields it set
   before:

   ```c
   /* before: removed in ABI 3 */
   PonkoLighting l;
   ponko_ctx_lighting(ctx, &l);
   l.sun_intensity = 3.0f;
   ponko_ctx_set_lighting(ctx, &l);

   /* after: works now and in ABI 3 */
   PonkoLightingEx lx = {.struct_size = sizeof lx, .version = PONKO_LIGHTING_EX_VERSION};
   ponko_ctx_lighting_ex(ctx, &lx);
   lx.lighting.sun_intensity = 3.0f;
   ponko_ctx_set_lighting_ex(ctx, &lx);
   ```

2. Keep handle ids in their handle structs (`PonkoTexture`, `PonkoMesh`, ...),
   never in a `uint32_t` of your own, and compare against
   `PONKO_HANDLE_NONE` by name, not `UINT32_MAX`.
3. Programs that load the library at run time already compare
   `ponko_abi_version()` with `PONKO_ABI_VERSION`; keep doing so.

At ABI 3: rebuild against the new header. The compiler finds any call that
step 1 missed and any id kept in a 32-bit integer (with warnings for
narrowing on).

C++ (`ponko.hpp`): nothing now. The wrapper calls the C functions itself
and silences the deprecation marks inside the header, so a C++ program sees
no warning. At ABI 3 the wrapper is rebuilt on the `_ex` calls behind the
same methods, and C++ code changes only where it spells a handle id as
`std::uint32_t`.

## What checks it

- `crates/ponko_ffi/tests/abi3_plan.rs`: every function `ponko.h` marks
  deprecated names a replacement that exists in the header; every fixed
  settings call with an `_ex` successor is marked; this chapter's tables list
  exactly the marked names; and both names of each renamed call do the same
  thing.
- `examples/cpp/abi3_names.c` (in `ctest`): a C program built with
  `PONKO_WARN_DEPRECATED` (deprecation warnings silenced around the old
  calls) that links and calls the old and the new name of each renamed call
  and checks they agree.
- The existing ABI checks keep ABI 2 whole until ABI 3:
  `crates/ponko_ffi/tests/abi_compat.rs` (the retained ABI 2 layouts and
  the `ponko.h` of every release), `examples/cpp/abi_baseline.c`, and the
  Semver check of the C header.
