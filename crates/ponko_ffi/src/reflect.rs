//! Reflection of C components (their fields as JSON, for tools and agents)
//! and world save/load.
use std::ffi::{CStr, c_char};

use crate::ctx::{ctx_access, text};
use ponko::reflect::{Field, FieldType, WorldReflect};

use crate::{Failure, PonkoStatus, PonkoWorld, access, boundary, component, invalid, invalid_owned};

/// Field types for `PonkoField::kind`, and how they look in JSON.
/// ```
/// assert_eq!(ponko_ffi::PonkoFieldType::PONKO_FIELD_COLOR as u32, 12);
/// ```
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoFieldType {
    /// `float`, a JSON number.
    PONKO_FIELD_F32 = 0,
    /// `double`.
    PONKO_FIELD_F64 = 1,
    /// `int8_t`.
    PONKO_FIELD_I8 = 2,
    /// `int16_t`.
    PONKO_FIELD_I16 = 3,
    /// `int32_t`.
    PONKO_FIELD_I32 = 4,
    /// `int64_t`.
    PONKO_FIELD_I64 = 5,
    /// `uint8_t`.
    PONKO_FIELD_U8 = 6,
    /// `uint16_t`.
    PONKO_FIELD_U16 = 7,
    /// `uint32_t`.
    PONKO_FIELD_U32 = 8,
    /// `uint64_t`.
    PONKO_FIELD_U64 = 9,
    /// `bool`, `true`/`false`.
    PONKO_FIELD_BOOL = 10,
    /// `PonkoVec2`, `[x, y]`.
    PONKO_FIELD_VEC2 = 11,
    /// `PonkoColor`, `{"r", "g", "b", "a"}`.
    PONKO_FIELD_COLOR = 12,
    /// An entity id (`uint64_t`), a JSON number.
    PONKO_FIELD_ENTITY = 13,
    /// A text in an array of `char`, UTF-8 that ends with a NUL; a string in
    /// JSON. The kind of `char name[24]` is this plus the array's size,
    /// `PONKO_FIELD_TEXT + sizeof(((Item*)0)->name)`, at most 65535 bytes.
    PONKO_FIELD_TEXT = 65536,
}

/// The type of a `PonkoField::kind`.
fn field_type(kind: u32) -> Option<FieldType> {
    let text = kind.checked_sub(PonkoFieldType::PONKO_FIELD_TEXT as u32);
    match text {
        Some(size) => u16::try_from(size).ok().filter(|&size| size > 0).map(FieldType::Text),
        None => TYPES.get(kind as usize).copied(),
    }
}

const TYPES: [FieldType; 14] = [
    FieldType::F32,
    FieldType::F64,
    FieldType::I8,
    FieldType::I16,
    FieldType::I32,
    FieldType::I64,
    FieldType::U8,
    FieldType::U16,
    FieldType::U32,
    FieldType::U64,
    FieldType::Bool,
    FieldType::Vec2,
    FieldType::Color,
    FieldType::Entity,
];

/// One field of a C component: its JSON name, a `PonkoFieldType`, and its
/// byte offset (`offsetof`).
/// ```
/// let f = ponko_ffi::PonkoField { name: c"hp".as_ptr(), kind: 0, offset: 0 };
/// assert_eq!(f.offset, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoField {
    /// NUL-terminated UTF-8; copied.
    pub name: *const c_char,
    /// A `PonkoFieldType`; for a text `PONKO_FIELD_TEXT` plus its size.
    pub kind: u32,
    /// Byte offset in the component.
    pub offset: usize,
}

/// Reads `len` C field descriptions.
///
/// # Safety
/// `fields` holds `len` readable fields with NUL-terminated names (or is
/// null with `len` 0).
pub(crate) unsafe fn fields_from_c(fields: *const PonkoField, len: usize) -> Result<Vec<Field>, Failure> {
    if fields.is_null() && len > 0 {
        return Err(invalid("fields is null"));
    }
    let raw = if len == 0 {
        &[][..]
    } else {
        // SAFETY: caller supplies `len` readable fields.
        unsafe { std::slice::from_raw_parts(fields, len) }
    };
    let mut list = Vec::with_capacity(raw.len());
    for f in raw {
        if f.name.is_null() {
            return Err(invalid("a field name is null"));
        }
        // SAFETY: caller supplies NUL-terminated names.
        let name = unsafe { CStr::from_ptr(f.name) }
            .to_str()
            .map_err(|_| invalid("a field name is not UTF-8"))?;
        let ty = field_type(f.kind).ok_or_else(|| invalid("unknown PonkoFieldType"))?;
        if f.offset.checked_add(ty.size()).is_none() {
            return Err(invalid("field offset overflows"));
        }
        list.push(Field::new(name, ty, f.offset));
    }
    Ok(list)
}

/// Every field fits in `size` bytes and has its own name.
pub(crate) fn check_fields(list: &[Field], size: usize, what: &str) -> Result<(), Failure> {
    let mut names = std::collections::HashSet::new();
    for f in list {
        if f.offset + f.ty.size() > size {
            return Err(invalid_owned(format!("a field doesn't fit in the {what}")));
        }
        if !names.insert(f.name.as_str()) {
            return Err(invalid("two fields have the same name"));
        }
    }
    Ok(())
}

/// Makes a C component readable and writable as JSON by tools and agents
/// (the control endpoint and `ponko-mcp`) and saved by `ponko_world_save`,
/// by describing its fields. Values made from JSON start as zeros, or as
/// `ponko_component_set_default` says. Describing it again replaces the
/// fields.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     let mut id = 0;
///     ponko_component_register(w, c"Health".as_ptr(), 4, 4, &mut id);
///     let field = PonkoField { name: c"current".as_ptr(), kind: PonkoFieldType::PONKO_FIELD_F32 as u32, offset: 0 };
///     assert_eq!(ponko_component_reflect(w, id, &field, 1), PonkoStatus::PONKO_OK);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `fields` must hold `len` fields with valid
/// names. Any field values must make a valid value of the component (true
/// for plain C structs of these types).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_component_reflect(
    world: *mut PonkoWorld,
    component_id: u32,
    fields: *const PonkoField,
    len: usize,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded from the caller.
        let list = unsafe { fields_from_c(fields, len)? };
        // SAFETY: access validates null and guards the live handle.
        unsafe {
            access(world, |w, _| {
                let (id, kind) = component(w, component_id)?;
                if !kind.is_plain() || w.component_info(id).type_id().is_some() {
                    return Err(invalid("only components registered from C can be described"));
                }
                check_fields(&list, w.component_info(id).layout().size(), "component")?;
                // SAFETY: checked above; the caller promised field values make valid values.
                w.reflect_fields(id, &list);
                Ok(())
            })
        }
    })
}

/// Writes the world as JSON (the format of Rust's `World::save`: every entity
/// with reflected components, with its id) into `buffer`, NUL-terminated.
/// `*out_len` is set to the JSON's length without the NUL. If `capacity` is
/// not more than that, only an empty string is written: grow the buffer to
/// `*out_len + 1` and call again. If a value can't be written as JSON there
/// is no save, and `ponko_last_error()` names the component and its entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// let mut len = 0;
/// unsafe {
///     assert_eq!(ponko_world_save(w, std::ptr::null_mut(), 0, &mut len), PonkoStatus::PONKO_OK);
///     let mut buf = vec![1u8; len + 1];
///     assert_eq!(ponko_world_save(w, buf.as_mut_ptr().cast(), buf.len(), &mut len), PonkoStatus::PONKO_OK);
///     assert_eq!(buf[len], 0);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `buffer` must hold `capacity` bytes (or be
/// null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_save(
    world: *mut PonkoWorld,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_len.is_null() {
            return Err(invalid("output is null"));
        }
        if buffer.is_null() && capacity > 0 {
            return Err(invalid("buffer is null"));
        }
        // SAFETY: access validates null and guards the live handle.
        let json = unsafe {
            access(world, |w, _| {
                w.save()
                    .map(|save| save.to_string())
                    .map_err(crate::save_migrations::reflect_failure)
            })?
        };
        // SAFETY: checked non-null; `buffer` holds `capacity` bytes.
        unsafe {
            out_len.write(json.len());
            if json.len() < capacity {
                std::ptr::copy_nonoverlapping(json.as_ptr(), buffer.cast::<u8>(), json.len());
                buffer.add(json.len()).write(0);
            } else if capacity > 0 {
                buffer.write(0);
            }
        }
        Ok(())
    })
}

/// One number for everything reflected in the world (Rust
/// `ponko::reflect::world_hash`): every reflected component of every entity
/// and every reflected resource, bit for bit, whatever order they sit in.
/// Compare it between runs, peers or a replay; it is the same on every
/// platform, and can change between engine versions.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// let (mut a, mut b) = (0u64, 1u64);
/// unsafe {
///     assert_eq!(ponko_world_hash(w, &mut a), PonkoStatus::PONKO_OK);
///     assert_eq!(ponko_world_hash(w, &mut b), PonkoStatus::PONKO_OK);
///     ponko_world_free(w);
/// }
/// assert_eq!(a, b);
/// ```
/// # Safety
/// `world` must be null or live; `out_hash` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_hash(world: *mut PonkoWorld, out_hash: *mut u64) -> PonkoStatus {
    boundary(|| {
        if out_hash.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: access validates null and guards the live handle.
        let hash = unsafe { access(world, |w, _| Ok(ponko::reflect::world_hash(w)))? };
        // SAFETY: checked non-null.
        unsafe { out_hash.write(hash) };
        Ok(())
    })
}

/// Replaces every entity with those in a save from `ponko_world_save`,
/// with the same ids. Everything is checked first: on error the world is
/// unchanged and `ponko_last_error()` says what was wrong.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     assert_eq!(ponko_world_load(w, c"{}".as_ptr()), PonkoStatus::PONKO_INVALID_ARGUMENT);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `json` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_load(world: *mut PonkoWorld, json: *const c_char) -> PonkoStatus {
    boundary(|| {
        if json.is_null() {
            return Err(invalid("json is null"));
        }
        // SAFETY: caller supplies a NUL-terminated string.
        let text = unsafe { CStr::from_ptr(json) }
            .to_str()
            .map_err(|_| invalid("json is not UTF-8"))?;
        let save: serde_json::Value =
            serde_json::from_str(text).map_err(|e| crate::invalid_owned(format!("not JSON: {e}")))?;
        // SAFETY: access validates null and guards the live handle.
        unsafe {
            access(world, |w, _| {
                w.load(&save).map_err(|e| match e {
                    // Their error kinds: a save from a newer game, a failing step.
                    ponko::reflect::ReflectError::NewerSave { .. } | ponko::reflect::ReflectError::Migration { .. } => {
                        crate::save_migrations::reflect_failure(e)
                    }
                    e => crate::invalid_owned(e.to_string()),
                })
            })
        }
    })
}

/// Says what a new value of component `component_id` is: a copy of the one at
/// `value`. The fields a file or the editor leaves out are as in it. Call it
/// once, after `ponko_component_reflect`.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     let mut id = 0;
///     ponko_component_register(w, c"Walker".as_ptr(), 4, 4, &mut id);
///     let field = PonkoField { name: c"speed".as_ptr(), kind: PonkoFieldType::PONKO_FIELD_F32 as u32, offset: 0 };
///     ponko_component_reflect(w, id, &field, 1);
///     let new = 2.5f32;
///     assert_eq!(ponko_component_set_default(w, id, (&raw const new).cast()), PonkoStatus::PONKO_OK);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `value` null or a value of the component.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_component_set_default(
    world: *mut PonkoWorld,
    component_id: u32,
    value: *const std::ffi::c_void,
) -> PonkoStatus {
    boundary(|| {
        if value.is_null() {
            return Err(invalid("value is null"));
        }
        // SAFETY: access validates null and guards the live handle; the caller
        // points to a value.
        unsafe {
            access(world, |w, _| {
                let (id, _) = component(w, component_id)?;
                w.reflect_default(id, value.cast())
                    .map_err(|e| invalid_owned(e.to_string()))
            })
        }
    })
}

/// What tools should know of a field beside its type (Rust
/// `reflect::FieldNotes`, `#[field(..)]`). What is null or zero says
/// nothing, so start from an empty one: `PonkoFieldNotes notes = {0};`.
/// ```
/// let notes = ponko_ffi::PonkoFieldNotes { max: 10.0, unit: c"m/s".as_ptr(), ..Default::default() };
/// assert!(!notes.limit);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoFieldNotes {
    /// One or two sentences for the person who sets it. Every text here is
    /// NUL-terminated UTF-8, copied.
    pub help: *const c_char,
    /// What is counted: `"m/s"`, `"kg"`, `"px"`.
    pub unit: *const c_char,
    /// The kind of file it names: `"image"`, `"model"`, `"sound"`,
    /// `"prefab"`, `"level"`, `"material"`, `"look"`, `"terrain"`, `"scatter"`, `"skeleton"`, `"font"`, `"shader"`,
    /// `"text"` or `"tilemap"`.
    pub asset: *const c_char,
    /// What an editor draws in the level to drag it by: `"radius"`,
    /// `"point"`, `"points"` or `"box"`.
    pub handle: *const c_char,
    /// What a slider goes over, from `min` to `max`; none if they are
    /// equal. `-INFINITY` or `INFINITY` leaves an end open.
    pub min: f64,
    /// The other end: see `min`.
    pub max: f64,
    /// Tools don't let anyone leave the range.
    pub limit: bool,
    /// An angle: saved in radians, shown in degrees.
    pub angle: bool,
    /// Each bit of the number is a layer that is on or off.
    pub layers: bool,
    /// The game works it out: setting it does nothing.
    pub read_only: bool,
}

impl Default for PonkoFieldNotes {
    fn default() -> Self {
        Self {
            help: std::ptr::null(),
            unit: std::ptr::null(),
            asset: std::ptr::null(),
            handle: std::ptr::null(),
            min: 0.0,
            max: 0.0,
            limit: false,
            angle: false,
            layers: false,
            read_only: false,
        }
    }
}

/// Tells tools (the editor, agents, `ponko_ctx_write_schema`) more about
/// `field` of reflected component or resource `name`, after
/// `ponko_component_reflect` or `ponko_resource_reflect`. A null or empty
/// `field` is the component itself, for its `help`. Nothing here limits
/// what the game writes.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     let mut id = 0;
///     ponko_component_register(w, c"Crab".as_ptr(), 4, 4, &mut id);
///     let field = PonkoField { name: c"speed".as_ptr(), kind: PonkoFieldType::PONKO_FIELD_F32 as u32, offset: 0 };
///     ponko_component_reflect(w, id, &field, 1);
///     let notes = PonkoFieldNotes { max: 10.0, unit: c"m/s".as_ptr(), ..Default::default() };
///     assert_eq!(ponko_world_describe_field(w, c"Crab".as_ptr(), c"speed".as_ptr(), &notes), PonkoStatus::PONKO_OK);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `notes` null or readable, its texts and
/// the names null or valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_describe_field(
    world: *mut PonkoWorld,
    name: *const c_char,
    field: *const c_char,
    notes: *const PonkoFieldNotes,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller promises null or a readable value.
        let raw = unsafe { notes.as_ref() }.ok_or_else(|| invalid("notes is null"))?;
        let optional = |p: *const c_char| {
            if p.is_null() {
                return Ok(None);
            }
            // SAFETY: caller promises live strings.
            unsafe { text(p) }.map(|t| Some(t.to_string()).filter(|t| !t.is_empty()))
        };
        // SAFETY: as above.
        let name = unsafe { text(name)? };
        let field = optional(field)?.unwrap_or_default();
        let mut notes = ponko::reflect::FieldNotes::new();
        notes.help = optional(raw.help)?;
        notes.unit = optional(raw.unit)?;
        notes.asset = optional(raw.asset)?;
        notes.handle = optional(raw.handle)?;
        if raw.min.is_nan() || raw.max.is_nan() || raw.min > raw.max {
            return Err(invalid("a field's range goes from min up to max"));
        }
        if raw.min < raw.max {
            let range = Some((raw.min, raw.max));
            if raw.limit {
                notes.limit = range;
            } else {
                notes.range = range;
            }
        }
        notes.angle = raw.angle;
        notes.layers = raw.layers;
        notes.read_only = raw.read_only;
        // SAFETY: access checks the handle and guards its world borrow.
        unsafe {
            access(world, |w, _| {
                w.describe_field(name, &field, notes)
                    .map_err(|e| invalid_owned(e.to_string()))
            })
        }
    })
}

/// Writes what the game reflects to file `path` (Rust `Ctx::write_schema`):
/// each component, resource and event with its fields, help, ranges and
/// units, for the editor, agents and Blender. `ponko schema` does it for a
/// Rust game; call this at the end of a C game's setup, or run any game with
/// `PONKO_COMPONENTS=<file>`, which does its setup, writes the file and ends.
/// # Safety
/// `ctx` null or live; `path` null or NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_write_schema(std::ptr::null(), c"schema.json".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_write_schema(ctx: *const crate::PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        ctx_access(ctx, |c| c.write_schema(path).map_err(crate::engine_error))
    })
}

/// Says what an already reflected component looks like to tools, where its
/// fields can't: `schema` is the JSON of Rust's ValueSchema, e.g. `"Number"`,
/// `{"Object":[["health","Number"]]}`, `{"Optional":"String"}`.
/// It changes nothing about saves, and values aren't checked against it.
/// Invalid JSON or an unknown name fails without changing the previous schema.
/// # Safety
/// `world` must be null or live. `name` and `schema` must be null or valid
/// NUL-terminated UTF-8 strings for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_describe_component(
    world: *mut PonkoWorld,
    name: *const c_char,
    schema: *const c_char,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller promises live strings; text checks null and UTF-8.
        let (name, schema) = unsafe { (text(name)?, text(schema)?) };
        let schema =
            serde_json::from_str::<ponko::reflect::ValueSchema>(schema).map_err(|e| invalid_owned(e.to_string()))?;
        // SAFETY: access checks the handle and guards its world borrow.
        unsafe {
            access(world, |w, _| {
                w.describe_component(name, schema)
                    .map_err(|e| invalid_owned(e.to_string()))
            })
        }
    })
}

/// [`ponko_world_describe_component`] for an already reflected resource.
/// # Safety
/// `world` must be null or live; strings must be null or valid NUL-terminated UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_describe_resource(
    world: *mut PonkoWorld,
    name: *const c_char,
    schema: *const c_char,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller promises live strings; text checks null and UTF-8.
        let (name, schema) = unsafe { (text(name)?, text(schema)?) };
        let schema =
            serde_json::from_str::<ponko::reflect::ValueSchema>(schema).map_err(|e| invalid_owned(e.to_string()))?;
        // SAFETY: access checks the handle and guards its world borrow.
        unsafe {
            access(world, |w, _| {
                w.describe_resource(name, schema)
                    .map_err(|e| invalid_owned(e.to_string()))
            })
        }
    })
}

/// What this running game can do, as JSON: the control endpoint's
/// `capabilities` answer (Rust `Ctx::capabilities_json`), including every
/// reflected component, resource and event with its schema.
/// Writes into `buffer` as `ponko_ctx_perf_report` does: the length goes
/// to `out_len`, and the text (NUL-terminated) only if it fits.
/// # Safety
/// `ctx` null or live; `buffer` holds `capacity` bytes (or is null with
/// capacity 0); `out_len` writable.
/// ```
/// let mut len = 0usize;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_capabilities_json(std::ptr::null(), std::ptr::null_mut(), 0, &mut len) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_capabilities_json(
    ctx: *const crate::PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        crate::shader_status::text_output(buffer, capacity, out_len)?;
        let json = ctx_access(ctx, |c| Ok(c.capabilities_json()))?;
        crate::perf::write_text(buffer, capacity, out_len, &json);
        Ok(())
    })
}
