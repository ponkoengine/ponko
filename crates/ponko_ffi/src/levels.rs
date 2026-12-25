//! Levels from level editors (Tiled, LDtk) and the tilemap extras: parallax,
//! animated and flipped tiles, autotiling and colliders from tiles. See
//! `Ctx::spawn_level` and `ponko::tilemap` in Rust.
use std::ffi::{c_char, c_void};
use std::mem::{offset_of, size_of};

use ponko::prelude::{BelongsToLevel, Vec2};
use ponko::tilemap::{AutoTile, LevelLayer, LevelObject, LevelOptions, LevelRoot, ObjectShape, TileMap};
use ponko_ecs::Entity;

use crate::ctx::{PonkoCtx, ctx_access, ctx_access_calling_back, out, text};
use crate::descriptors::{Versioned, read_desc};
use crate::three::PonkoTransform3D;
use crate::types::{PonkoRect, PonkoVec2};
use crate::{Failure, PonkoStatus, PonkoWorld, access, boundary, engine_error, error, invalid, write_text};

/// How `ponko_ctx_spawn_level` spawns a level (all zero: the defaults).
/// Arrays may be null when their count is 0.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoLevelOptions>() > 0, true);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLevelOptions {
    /// Object classes spawned as prefabs, `prefab_count` of them.
    pub prefab_classes: *const *const c_char,
    /// The prefab file for each class.
    pub prefab_paths: *const *const c_char,
    /// How many classes and prefab files.
    pub prefab_count: usize,
    /// More solid things by name: layers, LDtk IntGrid values, tile classes or tags.
    pub solid: *const *const c_char,
    /// How many solid names.
    pub solid_count: usize,
    /// For an LDtk project: the level (identifier or iid); null for the first.
    pub level: *const c_char,
    /// Spawn no colliders.
    pub no_colliders: bool,
    /// The `z` of the objects' layer; layers below one less each, above one more.
    pub z: f32,
}

/// The version of `PonkoLevelOptionsEx` this header describes.
pub const PONKO_LEVEL_OPTIONS_EX_VERSION: u32 = 1;

/// Everything `ponko_ctx_spawn_level_ex` can be told about a level, in a
/// layout that can grow: `PonkoLevelOptions` plus one-way ledges, saved
/// objects and what LDtk projects add. Set the header, leave the rest zero
/// for the defaults:
///
/// ```c
/// const char* ledges[] = {"Ledges"};
/// PonkoLevelOptionsEx o = {.struct_size = sizeof o, .version = PONKO_LEVEL_OPTIONS_EX_VERSION,
///                          .one_way = ledges, .one_way_count = 1};
/// ponko_ctx_spawn_level_ex(ctx, "levels/cave.tmx", (PonkoVec2){0, 0}, &o, &root);
/// ```
///
/// Version 1: every field up to `only_gone_count`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLevelOptionsEx {
    /// `sizeof(PonkoLevelOptionsEx)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_LEVEL_OPTIONS_EX_VERSION` as the caller compiled it.
    pub version: u32,
    /// Prefabs, solid names, the LDtk level, colliders and z; null for the defaults.
    pub level: *const PonkoLevelOptions,
    /// One-way things by name, as `PonkoLevelOptions::solid`: ledges to jump
    /// up through and stand on (Rust `LevelOptions::one_way`).
    pub one_way: *const *const c_char,
    /// How many one-way names.
    pub one_way_count: usize,
    /// What blocks 2D light by name, as `PonkoLevelOptions::solid` (Rust
    /// `LevelOptions::shadows`).
    pub shadows: *const *const c_char,
    /// How many names that block light.
    pub shadows_count: usize,
    /// Skip the objects a world save holds (those spawned as prefabs): for
    /// spawning the level again after loading a save.
    pub without_saved_objects: bool,
    /// LDtk: add the level's authored world position to the spawn origin.
    pub at_world_position: bool,
    /// LDtk: entity classes whose fields fill a component, `mapping_count` of them.
    pub classes: *const *const c_char,
    /// LDtk: the registered reflected component for each class.
    pub components: *const *const c_char,
    /// How many classes and components.
    pub mapping_count: usize,
    /// `ponko_ctx_enter_level`: classes (or names) of objects that are as in
    /// the file each time the level is entered, like enemies that come back.
    pub forgets: *const *const c_char,
    /// How many of them.
    pub forgets_count: usize,
    /// `ponko_ctx_enter_level`: classes (or names) of which only what is
    /// gone is remembered, for smaller saves.
    pub only_gone: *const *const c_char,
    /// How many of them.
    pub only_gone_count: usize,
}
const _: () =
    assert!(offset_of!(PonkoLevelOptionsEx, struct_size) == 0 && offset_of!(PonkoLevelOptionsEx, version) == 4);

impl Versioned for PonkoLevelOptionsEx {
    const NAME: &'static str = "PonkoLevelOptionsEx";
    const VERSION: u32 = PONKO_LEVEL_OPTIONS_EX_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(offset_of!(Self, only_gone_count) + size_of::<usize>()),
            _ => None,
        }
    }
}

/// Placement and reflection options for `ponko_ctx_spawn_ldtk_level`.
/// All zero selects the regular level defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLdtkOptions {
    /// An optional set of ordinary level options.
    pub level: *const PonkoLevelOptions,
    /// Add the level's authored world position to the spawn origin.
    pub at_world_position: bool,
    /// Skip prefab instances restored by a world save.
    pub without_saved_objects: bool,
    /// LDtk entity classes, one per component mapping.
    pub classes: *const *const c_char,
    /// Registered reflected component names, parallel to `classes`.
    pub components: *const *const c_char,
    /// Length of each mapping array. Both arrays may be null if zero.
    pub mapping_count: usize,
}

/// What `ponko_level_object_get` reads from a spawned level object
/// (`LevelObject` in Rust). Its name, class and layer come from
/// `ponko_level_object_name` / `_class` / `_layer`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoLevelObject {
    /// Tiled's object id, or the entity's index in its LDtk layer.
    pub id: u64,
    /// Where it is in level pixels (the center of rectangles and tiles).
    pub position: PonkoVec2,
    /// Width and height in pixels.
    pub size: PonkoVec2,
    /// Radians, clockwise.
    pub rotation: f32,
    /// One of `PONKO_LEVEL_SHAPE_*`.
    pub shape: u32,
    /// It shows a tile: `tileset`, `tile` and `flip` say which.
    pub has_tile: bool,
    /// Index of the tileset in the level.
    pub tileset: u32,
    /// The tile in its tileset.
    pub tile: u32,
    /// `PONKO_TILE_FLIP_*` bits.
    pub flip: u32,
    /// Shown in the editor.
    pub visible: bool,
}

/// A rectangle object.
pub const PONKO_LEVEL_SHAPE_RECT: u32 = 0;
/// An ellipse object.
pub const PONKO_LEVEL_SHAPE_ELLIPSE: u32 = 1;
/// A point object.
pub const PONKO_LEVEL_SHAPE_POINT: u32 = 2;
/// A polygon object.
pub const PONKO_LEVEL_SHAPE_POLYGON: u32 = 3;
/// A polyline object.
pub const PONKO_LEVEL_SHAPE_POLYLINE: u32 = 4;
/// Mirror the tile left to right.
pub const PONKO_TILE_FLIP_X: u8 = 1;
/// Mirror the tile top to bottom.
pub const PONKO_TILE_FLIP_Y: u8 = 2;
/// Swap the tile's axes (Tiled's diagonal flip), before the other two.
pub const PONKO_TILE_FLIP_DIAGONAL: u8 = 4;
const _: () = assert!(
    PONKO_TILE_FLIP_X == TileMap::FLIP_X
        && PONKO_TILE_FLIP_Y == TileMap::FLIP_Y
        && PONKO_TILE_FLIP_DIAGONAL == TileMap::FLIP_DIAGONAL
);

pub(crate) fn vec(v: PonkoVec2) -> Vec2 {
    Vec2::new(v.x, v.y)
}
fn c_vec(v: Vec2) -> PonkoVec2 {
    PonkoVec2 { x: v.x, y: v.y }
}

/// `count` strings from `list`.
unsafe fn strings(list: *const *const c_char, count: usize) -> Result<Vec<String>, Failure> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if list.is_null() {
        return Err(invalid("a string array is null"));
    }
    // SAFETY: the caller supplies `count` readable string pointers.
    let items = unsafe { std::slice::from_raw_parts(list, count) };
    // SAFETY: each is NUL-terminated (caller contract).
    items.iter().map(|&s| unsafe { text(s) }.map(str::to_string)).collect()
}

pub(crate) unsafe fn options(o: *const PonkoLevelOptions) -> Result<LevelOptions, Failure> {
    let mut options = LevelOptions::default();
    if o.is_null() {
        return Ok(options);
    }
    // SAFETY: non-null; the caller supplies a readable struct.
    let o = unsafe { *o };
    // SAFETY: forwarded caller contract for the arrays and strings.
    unsafe {
        let classes = strings(o.prefab_classes, o.prefab_count)?;
        let paths = strings(o.prefab_paths, o.prefab_count)?;
        for (class, path) in classes.into_iter().zip(paths) {
            options = options.prefab(class, path);
        }
        for name in strings(o.solid, o.solid_count)? {
            options = options.solid(name);
        }
        if !o.level.is_null() {
            options = options.level(text(o.level)?);
        }
    }
    if o.no_colliders {
        options = options.without_colliders();
    }
    Ok(options.at_z(o.z))
}

/// Spawns the level at `path` (a Tiled `.tmx` / `.tmj` map or an LDtk
/// `.ldtk` project) with its top-left at `at`: its layers as tilemaps, its
/// objects as entities (or prefabs), and with 2D physics its colliders.
/// `options` may be null for the defaults. Editing the files with hot
/// reload on spawns the level again in place.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_spawn_level(std::ptr::null_mut(), c"a.tmx".as_ptr(), Default::default(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `path` NUL-terminated; `options` null or readable (with its
/// arrays and strings); `out_root` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_level(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec2,
    options: *const PonkoLevelOptions,
    out_root: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if out_root.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let options = self::options(options)?;
            let path = text(path)?;
            ctx_access_calling_back(ctx, |c| {
                let root = c.spawn_level_with(path, vec(at), options).map_err(engine_error)?;
                out(out_root, root.to_bits())
            })
        }
    })
}

/// Every option of a level at `path`; the defaults for null.
unsafe fn options_ex(path: &str, options: *const PonkoLevelOptionsEx) -> Result<LevelOptions, Failure> {
    if options.is_null() {
        return Ok(LevelOptions::default());
    }
    let null = std::ptr::null();
    let defaults = PonkoLevelOptionsEx {
        struct_size: size_of::<PonkoLevelOptionsEx>() as u32,
        version: PONKO_LEVEL_OPTIONS_EX_VERSION,
        level: std::ptr::null(),
        one_way: null,
        one_way_count: 0,
        shadows: null,
        shadows_count: 0,
        without_saved_objects: false,
        at_world_position: false,
        classes: null,
        components: null,
        mapping_count: 0,
        forgets: null,
        forgets_count: 0,
        only_gone: null,
        only_gone_count: 0,
    };
    // SAFETY: forwarded caller contract for the descriptor, its arrays and strings.
    unsafe {
        let o = read_desc(options, defaults)?;
        let ldtk = path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ldtk"));
        if !ldtk && (o.at_world_position || o.mapping_count > 0) {
            return Err(invalid("at_world_position and class mappings need an .ldtk project"));
        }
        let mut level = self::options(o.level)?;
        for name in strings(o.one_way, o.one_way_count)? {
            level = level.one_way(name);
        }
        for name in strings(o.shadows, o.shadows_count)? {
            level = level.shadows(name);
        }
        if o.without_saved_objects {
            level = level.without_saved_objects();
        }
        if o.at_world_position {
            level = level.at_ldtk_position();
        }
        let classes = strings(o.classes, o.mapping_count)?;
        let components = strings(o.components, o.mapping_count)?;
        for (class, component) in classes.into_iter().zip(components) {
            level = level.reflect_entity(class, component);
        }
        for class in strings(o.forgets, o.forgets_count)? {
            level = level.forgets(class);
        }
        for class in strings(o.only_gone, o.only_gone_count)? {
            level = level.remembers_only_gone(class);
        }
        Ok(level)
    }
}

/// `ponko_ctx_spawn_level` with every option there is, for Tiled and LDtk
/// levels alike (what the C++ `spawn_level` and `spawn_ldtk_level` call).
/// `at_world_position` and the class mappings need an `.ldtk` project.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_spawn_level_ex(std::ptr::null_mut(), c"a.tmx".as_ptr(), Default::default(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_ctx_spawn_level`; `options` null for the defaults, or a readable
/// descriptor with its level options, arrays and strings valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_level_ex(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec2,
    options: *const PonkoLevelOptionsEx,
    out_root: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if out_root.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let path = text(path)?;
            let level = options_ex(path, options)?;
            ctx_access_calling_back(ctx, |c| {
                let root = c.spawn_level_with(path, vec(at), level).map_err(engine_error)?;
                out(out_root, root.to_bits())
            })
        }
    })
}

/// Spawns a selected LDtk level with optional authored world placement and
/// fields mapped to reflected components. With `at_world_position`, `at`
/// is the world origin. Otherwise it is the level's top-left corner.
///
/// # Safety
/// Live ctx, NUL-terminated `path`, writable `out_root`, and `ldtk` null or
/// readable with its level options, arrays and strings valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_ldtk_level(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec2,
    ldtk: *const PonkoLdtkOptions,
    out_root: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if out_root.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let path = text(path)?;
            if !path
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ldtk"))
            {
                return Err(invalid("expected an .ldtk project"));
            }
            let mut level = LevelOptions::default();
            if let Some(ldtk) = ldtk.as_ref() {
                level = options(ldtk.level)?;
                if ldtk.at_world_position {
                    level = level.at_ldtk_position();
                }
                if ldtk.without_saved_objects {
                    level = level.without_saved_objects();
                }
                let classes = strings(ldtk.classes, ldtk.mapping_count)?;
                let components = strings(ldtk.components, ldtk.mapping_count)?;
                for (class, component) in classes.into_iter().zip(components) {
                    level = level.reflect_entity(class, component);
                }
            }
            ctx_access_calling_back(ctx, |c| {
                let root = c.spawn_level_with(path, vec(at), level).map_err(engine_error)?;
                out(out_root, root.to_bits())
            })
        }
    })
}

/// A borrowed UTF-8 name in an LDtk visitor. The bytes need not end in NUL.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLdtkText {
    /// Start of the UTF-8 text.
    pub bytes: *const c_char,
    /// Number of bytes.
    pub len: usize,
}

impl PonkoLdtkText {
    fn from_str(value: &str) -> Self {
        Self {
            bytes: value.as_ptr().cast(),
            len: value.len(),
        }
    }
}

/// The name, stable identifier and placement of one level in an LDtk world.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLdtkLevelInfo {
    /// Name of the world. Empty for a legacy single-world project.
    pub world: PonkoLdtkText,
    /// Stable identifier of the world, when present.
    pub world_iid: PonkoLdtkText,
    /// Name of the level.
    pub identifier: PonkoLdtkText,
    /// Stable identifier of the level, usable in `PonkoLevelOptions`.
    pub iid: PonkoLdtkText,
    /// Top-left position in world pixels.
    pub position: PonkoVec2,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Authored world depth.
    pub depth: i32,
}

/// Receives one level and the caller's user pointer.
pub type PonkoLdtkLevelVisitor = Option<unsafe extern "C" fn(user: *mut c_void, info: *const PonkoLdtkLevelInfo)>;

/// Visits the project's levels in world and level order without loading
/// external levels or spawning entities. Calls the visitor on the calling
/// thread after releasing the context borrow.
///
/// Ownership: `info` and its UTF-8 views are borrowed for one visitor call.
/// `user` stays the caller's and is passed through only during this call.
///
/// # Safety
/// Live context, NUL-terminated `path`, and a visitor valid for `user`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_visit_ldtk_levels(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    visitor: PonkoLdtkLevelVisitor,
    user: *mut c_void,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract. Descriptors and text stay alive throughout each visitor call.
    boundary(|| unsafe {
        let visitor = visitor.ok_or_else(|| invalid("LDtk level visitor is null"))?;
        let path = text(path)?;
        let worlds = ctx_access(ctx, |c| c.assets.load_ldtk_worlds(path).map_err(engine_error))?;
        for world in worlds {
            for level in world.levels {
                visitor(
                    user,
                    &PonkoLdtkLevelInfo {
                        world: PonkoLdtkText::from_str(&world.identifier),
                        world_iid: PonkoLdtkText::from_str(&world.iid),
                        identifier: PonkoLdtkText::from_str(&level.identifier),
                        iid: PonkoLdtkText::from_str(&level.iid),
                        position: crate::types::to_c(level.position),
                        width: level.size.x,
                        height: level.size.y,
                        depth: level.depth,
                    },
                );
            }
        }
        Ok(())
    })
}

/// Despawns a level spawned with `ponko_ctx_spawn_level`: its root and
/// everything spawned for it. `PONKO_NOT_FOUND` if `root` isn't a level's root.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_despawn_level(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// Live ctx.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_despawn_level(ctx: *mut PonkoCtx, root: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if c.despawn_level(Entity::from_bits(root)) {
                Ok(())
            } else {
                Err(error(PonkoStatus::PONKO_NOT_FOUND, "not the root of a spawned level"))
            }
        })
    })
}

unsafe fn enter(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    path: *const c_char,
    at: ponko::prelude::Placement,
    options: *const PonkoLevelOptionsEx,
    out_root: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if out_root.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let path = text(path)?;
            let level = options_ex(path, options)?;
            let name = if name.is_null() { None } else { Some(text(name)?) };
            ctx_access_calling_back(ctx, |c| {
                let root = match name {
                    Some(name) => c.enter_level_as(name, path, at, level),
                    None => c.enter_level(path, at, level),
                };
                out(out_root, root.map_err(engine_error)?.to_bits())
            })
        }
    })
}

/// Spawns a Tiled or LDtk level that remembers what happens in it: the first
/// time as `ponko_ctx_spawn_level_ex` does, after `ponko_ctx_leave_level` as
/// it was left. World saves hold what every level remembers and which are
/// open, and loading one opens those again. `name` is what the level is
/// known by; null for its path (`path#level` for an LDtk project with a
/// level named). A level that is open already gives the root it has.
/// ```
/// use ponko_ffi::*;
/// let (ctx, null) = (std::ptr::null_mut(), std::ptr::null());
/// assert_eq!(unsafe { ponko_ctx_enter_level(ctx, null, c"a.tmx".as_ptr(), Default::default(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_ctx_spawn_level_ex`; `name` null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_enter_level(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    path: *const c_char,
    at: PonkoVec2,
    options: *const PonkoLevelOptionsEx,
    out_root: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { enter(ctx, name, path, vec(at).into(), options, out_root) }
}

/// `ponko_ctx_enter_level` for a level that is a `.glb` or `.gltf` file, at a
/// place in 3D. Of the options it reads `forgets` and `only_gone`, which name
/// nodes or their prefab files.
/// ```
/// use ponko_ffi::*;
/// let (ctx, null) = (std::ptr::null_mut(), std::ptr::null());
/// assert_eq!(unsafe { ponko_ctx_enter_level3d(ctx, null, c"a.glb".as_ptr(), ponko_transform3d_at(Default::default()), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_ctx_enter_level`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_enter_level3d(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    path: *const c_char,
    at: PonkoTransform3D,
    options: *const PonkoLevelOptionsEx,
    out_root: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        enter(
            ctx,
            name,
            path,
            crate::three::transform_from_c(at).into(),
            options,
            out_root,
        )
    }
}

/// Goes to a level file of the editor for good (Rust `Ctx::go_to_level`): the
/// world becomes `path` as `ponko_ctx_load_scene` makes it, with its look and
/// its camera, and it is as it was when the player left it. Every level that
/// is open is left first, so it remembers what happened in it; what the game
/// spawned is gone, unless it belongs to a level (`ponko_world_set_level`).
/// Resources stay. For a new game, call `ponko_ctx_forget_levels` first.
///
/// Of the options it reads `forgets` and `only_gone`; null for none. If the
/// file can't be loaded, the world and the memory stay as they are.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_go_to_level(std::ptr::null_mut(), c"levels/a.json".as_ptr(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx outside query callbacks; `path` NUL-terminated; `options` null or
/// as for `ponko_ctx_enter_level`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_go_to_level(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    options: *const PonkoLevelOptionsEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        let level = options_ex(path, options)?;
        ctx_access_calling_back(ctx, |c| c.go_to_level(path, level).map_err(engine_error))
    })
}

/// Shows the tileset called `tileset` with the image `picture` in every
/// level, now and later: the ground of another season (Rust
/// `Ctx::set_tileset_picture`). Null gives it its own back.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_tileset_picture(std::ptr::null_mut(), c"ground".as_ptr(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `tileset` NUL-terminated; `picture` null or
/// NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_tileset_picture(
    ctx: *mut PonkoCtx,
    tileset: *const c_char,
    picture: *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let tileset = text(tileset)?;
        let picture = if picture.is_null() { None } else { Some(text(picture)?) };
        ctx_access(ctx, |c| c.set_tileset_picture(tileset, picture).map_err(engine_error))
    })
}

/// For a new game (Rust `Ctx::forget_levels`): takes every level that was
/// entered out of the world and forgets what the levels remember.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_forget_levels(std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx outside query callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_forget_levels(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access_calling_back(ctx, |c| {
            c.forget_levels();
            Ok(())
        })
    })
}

/// Takes a level that was entered with `ponko_ctx_enter_level` out of the
/// world and remembers how it is. `PONKO_NOT_FOUND` if `root` isn't such a
/// level's root. `ponko_ctx_despawn_level` takes one away and forgets what
/// happened since it was entered.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_leave_level(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// Live ctx.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_leave_level(ctx: *mut PonkoCtx, root: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if c.leave_level(Entity::from_bits(root)) {
                Ok(())
            } else {
                Err(error(
                    PonkoStatus::PONKO_NOT_FOUND,
                    "not the root of a level that was entered",
                ))
            }
        })
    })
}

/// Writes the root of the entered level called `name` (its path, or the name
/// it was entered with). `PONKO_NOT_FOUND` if it isn't open: after loading a
/// save, this finds the level the save was made in.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_entered_level(std::ptr::null_mut(), c"a.tmx".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `name` NUL-terminated; `out_root` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_entered_level(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    out_root: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        ctx_access(ctx, |c| match c.entered_level(name) {
            Some(root) => out(out_root, root.to_bits()),
            None => Err(error(PonkoStatus::PONKO_NOT_FOUND, "no such level is open")),
        })
    })
}

/// Reads what the entered level at `root` is called: its path, or the name it
/// was entered with. `PONKO_NOT_FOUND` if `root` isn't such a level's root.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_level_name(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `buffer` holds `capacity` bytes (or is null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_level_name(
    ctx: *mut PonkoCtx,
    root: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| match c.level_name(Entity::from_bits(root)) {
            Some(name) => write_text(buffer, capacity, out_len, name),
            None => Err(error(
                PonkoStatus::PONKO_NOT_FOUND,
                "not the root of a level that was entered",
            )),
        })
    })
}

/// Writes whether the level `name` was left before, so that entering it
/// brings it back as it was then.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_remembers_level(std::ptr::null_mut(), c"a.tmx".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `name` NUL-terminated; `out_remembers` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_remembers_level(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    out_remembers: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        ctx_access(ctx, |c| out(out_remembers, c.level_memory().remembers(name)))
    })
}

/// The level `name` starts over the next time it is entered; null for every
/// level. Levels that are open stay so (`ponko_ctx_forget_levels` takes them
/// away too). A level nobody left is no error.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_forget_level(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `name` null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_forget_level(ctx: *mut PonkoCtx, name: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = if name.is_null() { None } else { Some(text(name)?) };
        ctx_access(ctx, |c| {
            match name {
                Some(name) => drop(c.level_memory().forget(name)),
                None => c.level_memory().forget_all(),
            }
            Ok(())
        })
    })
}

/// `entity` belongs to the level whose root is `level` (Rust
/// `BelongsToLevel`): it goes with it, and an entered level remembers it. 0
/// takes it out of its level, for an object that is carried along.
/// `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_set_level(w, 42, 0), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_set_level(world: *mut PonkoWorld, entity: u64, level: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        access(world, |w, _| {
            let e = Entity::from_bits(entity);
            if !w.is_alive(e) {
                return Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"));
            }
            if level == 0 {
                w.remove::<BelongsToLevel>(e);
            } else {
                w.insert(e, BelongsToLevel(Entity::from_bits(level)));
            }
            Ok(())
        })
    })
}

/// The entities spawned for the level whose root is `root` (layers,
/// objects and colliders): writes up to `capacity` of them and the total to
/// `out_len`. `PONKO_NOT_FOUND` if `root` isn't a level's root.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_level_entities(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `out_entities` holds `capacity` (or is null with
/// 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_level_entities(
    world: *mut PonkoWorld,
    root: u64,
    out_entities: *mut u64,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_len.is_null() || (out_entities.is_null() && capacity != 0) {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            access(world, |w, _| {
                let level = w
                    .get::<LevelRoot>(Entity::from_bits(root))
                    .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "not the root of a spawned level"))?;
                for (i, e) in level.entities.iter().take(capacity).enumerate() {
                    // SAFETY: i < capacity (caller-sized buffer).
                    out_entities.add(i).write(e.to_bits());
                }
                out(out_len, level.entities.len())
            })
        }
    })
}

unsafe fn with_object<R>(
    world: *mut PonkoWorld,
    entity: u64,
    f: impl FnOnce(&LevelObject) -> Result<R, Failure>,
) -> Result<R, Failure> {
    // SAFETY: forwarded caller contract.
    unsafe {
        access(world, |w, _| {
            let obj = w
                .get::<LevelObject>(Entity::from_bits(entity))
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity is not a level object"))?;
            f(obj)
        })
    }
}

/// Reads the level object `entity` (spawned by `ponko_ctx_spawn_level`).
/// `PONKO_NOT_FOUND` if it isn't one.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_level_object_get(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `out_object` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_level_object_get(
    world: *mut PonkoWorld,
    entity: u64,
    out_object: *mut PonkoLevelObject,
) -> PonkoStatus {
    boundary(|| {
        if out_object.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; output checked non-null.
        unsafe {
            with_object(world, entity, |o| {
                let shape = match o.shape {
                    ObjectShape::Rect => PONKO_LEVEL_SHAPE_RECT,
                    ObjectShape::Ellipse => PONKO_LEVEL_SHAPE_ELLIPSE,
                    ObjectShape::Point => PONKO_LEVEL_SHAPE_POINT,
                    ObjectShape::Polygon(_) => PONKO_LEVEL_SHAPE_POLYGON,
                    _ => PONKO_LEVEL_SHAPE_POLYLINE,
                };
                let (tileset, tile, flip) = o.tile.unwrap_or_default();
                out(
                    out_object,
                    PonkoLevelObject {
                        id: o.id,
                        position: c_vec(o.position),
                        size: c_vec(o.size),
                        rotation: o.rotation,
                        shape,
                        has_tile: o.tile.is_some(),
                        tileset: u32::from(tileset),
                        tile,
                        flip: u32::from(flip),
                        visible: o.visible,
                    },
                )
            })
        }
    })
}

/// Writes one of a level object's names (`(buffer, capacity, out_len)`, as
/// `ponko_last_error_text`: the length always, the text when it fits).
unsafe fn object_text(
    world: *mut PonkoWorld,
    entity: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
    pick: fn(&LevelObject) -> &str,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { with_object(world, entity, |o| write_text(buffer, capacity, out_len, pick(o))) })
}

/// A level object's name (Tiled's object name; empty for LDtk entities).
/// Writes its length to `out_len` and the text to `buffer` when it fits.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_level_object_name(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `buffer` holds `capacity` bytes (or null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_level_object_name(
    world: *mut PonkoWorld,
    entity: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { object_text(world, entity, buffer, capacity, out_len, |o| &o.name) }
}

/// A level object's class (Tiled) or entity identifier (LDtk), as
/// `ponko_level_object_name`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_level_object_class(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_level_object_name`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_level_object_class(
    world: *mut PonkoWorld,
    entity: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { object_text(world, entity, buffer, capacity, out_len, |o| &o.class) }
}

/// The name of a level object's layer, as `ponko_level_object_name`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_level_object_layer(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_level_object_name`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_level_object_layer(
    world: *mut PonkoWorld,
    entity: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { object_text(world, entity, buffer, capacity, out_len, |o| &o.layer) }
}

/// A custom property of a spawned level's object, layer or root (whichever
/// `entity` is), as JSON text: `5`, `"coin.wav"`, `true`, `{"lives": 3}`.
/// Writes its length to `out_len` and the text to `buffer` when it fits.
/// `PONKO_NOT_FOUND` if the entity has no such property.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_level_property_json(std::ptr::null_mut(), 0, c"x".as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `name` NUL-terminated; `buffer` holds `capacity`
/// bytes (or null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_level_property_json(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let name = unsafe { text(name)? };
        // SAFETY: forwarded caller contract.
        unsafe {
            access(world, |w, _| {
                let e = Entity::from_bits(entity);
                let value = w
                    .get::<LevelObject>(e)
                    .and_then(|o| o.properties.get(name))
                    .or_else(|| w.get::<LevelLayer>(e).and_then(|l| l.properties.get(name)))
                    .or_else(|| w.get::<LevelRoot>(e).and_then(|r| r.properties.get(name)))
                    .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "no such level property here"))?;
                write_text(buffer, capacity, out_len, &value.to_string())
            })
        }
    })
}

/// Runs `f` on `entity`'s tilemap in place, so the tile array a C caller
/// read with `ponko_tilemap_get` stays valid (unless `f` resizes it).
unsafe fn with_map<R>(
    world: *mut PonkoWorld,
    entity: u64,
    f: impl FnOnce(&mut TileMap) -> Result<R, Failure>,
) -> Result<R, Failure> {
    // SAFETY: forwarded caller contract.
    unsafe {
        access(world, |w, _| {
            let map = w
                .get_mut::<TileMap>(Entity::from_bits(entity))
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity has no tilemap"))?;
            f(map)
        })
    }
}

/// Makes `entity`'s tilemap move with the camera by `parallax` (`{1, 1}`
/// moves with the world, `{0, 0}` stays on the screen), lining up when the
/// camera's center is at `origin`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_set_parallax(std::ptr::null_mut(), 0, Default::default(), Default::default()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_set_parallax(
    world: *mut PonkoWorld,
    entity: u64,
    parallax: PonkoVec2,
    origin: PonkoVec2,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_map(world, entity, |m| {
            m.parallax = vec(parallax);
            m.parallax_origin = vec(origin);
            Ok(())
        })
    })
}

/// Draws `entity`'s tilemap again and again to the left and right
/// (`repeat_x`) and up and down (`repeat_y`), as far as the camera sees. Only
/// the drawing repeats, not the tiles or their colliders.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_set_repeat(std::ptr::null_mut(), 0, true, false) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_set_repeat(
    world: *mut PonkoWorld,
    entity: u64,
    repeat_x: bool,
    repeat_y: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_map(world, entity, |m| {
            (m.repeat_x, m.repeat_y) = (repeat_x, repeat_y);
            Ok(())
        })
    })
}

/// Animates tile `tile` of `entity`'s tilemap: wherever the map holds it,
/// `frames[i]` shows for `seconds[i]`, in a loop. `count` 0 removes the
/// animation.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_animate(std::ptr::null_mut(), 0, 0, std::ptr::null(), std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `frames` and `seconds` hold `count` values (or
/// are null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_animate(
    world: *mut PonkoWorld,
    entity: u64,
    tile: u16,
    frames: *const u16,
    seconds: *const f32,
    count: usize,
) -> PonkoStatus {
    boundary(|| {
        if count > 0 && (frames.is_null() || seconds.is_null()) {
            return Err(invalid("frames or seconds is null"));
        }
        let list: Vec<(u16, f32)> = if count == 0 {
            Vec::new()
        } else {
            // SAFETY: the caller supplies `count` values in each.
            let (f, s) = unsafe {
                (
                    std::slice::from_raw_parts(frames, count),
                    std::slice::from_raw_parts(seconds, count),
                )
            };
            f.iter().copied().zip(s.iter().copied()).collect()
        };
        // SAFETY: forwarded caller contract.
        unsafe {
            with_map(world, entity, |m| {
                m.animate(tile, &list);
                Ok(())
            })
        }
    })
}

/// Sets tile `(x, y)` of `entity`'s tilemap to `frame`
/// (`PONKO_TILE_EMPTY` for none), flipped by `flip` (`PONKO_TILE_FLIP_*`
/// bits). Out-of-bounds positions are ignored.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_set_flipped(std::ptr::null_mut(), 0, 0, 0, 0, 0) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_set_flipped(
    world: *mut PonkoWorld,
    entity: u64,
    x: u32,
    y: u32,
    frame: u16,
    flip: u8,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_map(world, entity, |m| {
            m.set_flipped(x, y, (frame != TileMap::EMPTY).then_some(frame), flip);
            Ok(())
        })
    })
}

/// How tile `(x, y)` of `entity`'s tilemap is flipped (0 if not or out of bounds).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_flip(std::ptr::null_mut(), 0, 0, 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `out_flip` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_flip(
    world: *mut PonkoWorld,
    entity: u64,
    x: u32,
    y: u32,
    out_flip: *mut u8,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { with_map(world, entity, |m| out(out_flip, m.flip(x, y))) })
}

/// An autotile rule: `neighbours` 4 with 16 frames (by mask) or 8 with 47
/// (by `AutoTile::BLOB_MASKS`).
unsafe fn rule(neighbours: u32, frames: *const u16, frames_len: usize, outside: bool) -> Result<AutoTile, Failure> {
    let want = match neighbours {
        4 => 16,
        8 => 47,
        _ => return Err(invalid("neighbours is 4 or 8")),
    };
    if frames.is_null() || frames_len != want {
        return Err(invalid("frames: 16 for 4 neighbours, 47 for 8"));
    }
    // SAFETY: checked non-null; the caller supplies `frames_len` values.
    let f = unsafe { std::slice::from_raw_parts(frames, frames_len) };
    let rule = if neighbours == 4 {
        AutoTile::four(std::array::from_fn(|i| f[i]))
    } else {
        AutoTile::blob(std::array::from_fn(|i| f[i]))
    };
    Ok(rule.outside(outside))
}

/// Fills `entity`'s tilemap with an autotile rule: every cell `filled` (one
/// bool per cell, row by row, `filled_len` in all) marks gets the frame for
/// its filled neighbours; other cells are left alone. Another length than the
/// map's is an error and changes nothing. `neighbours` is 4 (`frames`: 16,
/// by mask N=1 E=2 S=4 W=8) or 8 (`frames`: 47, one per blob mask in
/// increasing order). `outside_filled`: cells off the map count as filled.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_autotile(std::ptr::null_mut(), 0, 4, std::ptr::null(), 0, true, std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `frames` holds `frames_len` values; `filled` holds
/// `filled_len` bools.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_autotile(
    world: *mut PonkoWorld,
    entity: u64,
    neighbours: u32,
    frames: *const u16,
    frames_len: usize,
    outside_filled: bool,
    filled: *const bool,
    filled_len: usize,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let rule = unsafe { rule(neighbours, frames, frames_len, outside_filled)? };
        if filled.is_null() {
            return Err(invalid("filled is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            with_map(world, entity, |m| {
                let (w, h) = (m.size.x, m.size.y);
                if filled_len != m.tiles.len() {
                    return Err(crate::invalid_owned(format!(
                        "filled has {filled_len} values, and the map {} cells ({w} x {h}): give one for each cell",
                        m.tiles.len()
                    )));
                }
                // SAFETY: the caller supplies `filled_len` bools.
                let cells = std::slice::from_raw_parts(filled, filled_len);
                m.autotile(&rule, |x, y| cells[(y * w + x) as usize]);
                Ok(())
            })
        }
    })
}

/// Fills (`on`) or empties cell `(x, y)` of `entity`'s tilemap and redoes it
/// and its neighbours with the rule (as `ponko_tilemap_autotile`); a cell
/// holding one of the rule's frames counts as filled.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_paint_autotile(std::ptr::null_mut(), 0, 4, std::ptr::null(), 0, true, 0, 0, true) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `frames` holds `frames_len` values.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn ponko_tilemap_paint_autotile(
    world: *mut PonkoWorld,
    entity: u64,
    neighbours: u32,
    frames: *const u16,
    frames_len: usize,
    outside_filled: bool,
    x: u32,
    y: u32,
    on: bool,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let rule = unsafe { rule(neighbours, frames, frames_len, outside_filled)? };
        // SAFETY: forwarded caller contract.
        unsafe {
            with_map(world, entity, |m| {
                m.paint_autotile(&rule, x, y, on);
                Ok(())
            })
        }
    })
}

unsafe fn solid_set<'a>(tiles: *const u16, count: usize) -> Result<&'a [u16], Failure> {
    if count == 0 {
        return Ok(&[]);
    }
    if tiles.is_null() {
        return Err(invalid("the tiles are null"));
    }
    // SAFETY: the caller supplies `count` values.
    Ok(unsafe { std::slice::from_raw_parts(tiles, count) })
}

/// The tiles of `entity`'s tilemap whose value is in `solid_tiles`, merged
/// into few rectangles relative to the map's top-left (world units). Writes
/// up to `capacity` of them and the total to `out_len`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_solid_rects(std::ptr::null_mut(), 0, std::ptr::null(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `solid_tiles` holds `count` values; `out_rects`
/// holds `capacity` (or is null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_solid_rects(
    world: *mut PonkoWorld,
    entity: u64,
    solid_tiles: *const u16,
    count: usize,
    out_rects: *mut PonkoRect,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_len.is_null() || (out_rects.is_null() && capacity != 0) {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        let solid = unsafe { solid_set(solid_tiles, count)? };
        // SAFETY: forwarded caller contract.
        unsafe {
            with_map(world, entity, |m| {
                let rects = m.solid_rects(|t| solid.contains(&t));
                for (i, r) in rects.iter().take(capacity).enumerate() {
                    // SAFETY: i < capacity (caller-sized buffer).
                    out_rects.add(i).write(PonkoRect {
                        min: c_vec(r.min),
                        max: c_vec(r.max),
                    });
                }
                out(out_len, rects.len())
            })
        }
    })
}

/// Spawns fixed physics bodies for the tiles of `entity`'s tilemap whose
/// value is in `solid_tiles`, merged into few rectangles, where the map's
/// `d2::Transform` puts it. Writes how many to `out_count`. Needs the
/// `physics` feature; despawn the bodies (rigid body + collider entities)
/// to take the collision away.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_spawn_colliders(std::ptr::null_mut(), 0, std::ptr::null(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `solid_tiles` holds `count` values; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_spawn_colliders(
    world: *mut PonkoWorld,
    entity: u64,
    solid_tiles: *const u16,
    count: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { spawn_tile_bodies(world, entity, solid_tiles, count, false, out_count) }
}

/// Like `ponko_tilemap_spawn_colliders`, for tiles to jump up through and
/// stand on (`ponko_set_collider_one_way`): one body for each run of the
/// `ledge_tiles` in a row.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_tilemap_spawn_one_way_colliders(std::ptr::null_mut(), 0, std::ptr::null(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `world` null or live; `ledge_tiles` holds `count` values; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_tilemap_spawn_one_way_colliders(
    world: *mut PonkoWorld,
    entity: u64,
    ledge_tiles: *const u16,
    count: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { spawn_tile_bodies(world, entity, ledge_tiles, count, true, out_count) }
}

unsafe fn spawn_tile_bodies(
    world: *mut PonkoWorld,
    entity: u64,
    tiles: *const u16,
    count: usize,
    one_way: bool,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_count.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        let picked = unsafe { solid_set(tiles, count)? };
        #[cfg(feature = "physics")]
        {
            // SAFETY: forwarded caller contract.
            unsafe {
                access(world, |w, _| {
                    let e = Entity::from_bits(entity);
                    let map = w
                        .get::<TileMap>(e)
                        .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity has no tilemap"))?;
                    let at = w.get::<ponko::d2::Transform>(e).map_or(Vec2::ZERO, |t| t.position);
                    let bodies = if one_way {
                        map.one_way_colliders(at, |t| picked.contains(&t))
                    } else {
                        map.colliders(at, |t| picked.contains(&t))
                    };
                    let n = bodies.len();
                    w.spawn_batch(bodies);
                    out(out_count, n)
                })
            }
        }
        #[cfg(not(feature = "physics"))]
        {
            let _ = (world, entity, picked, one_way);
            Err(invalid("ponko_ffi was built without the `physics` feature"))
        }
    })
}
