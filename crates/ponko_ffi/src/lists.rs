//! Lists in JSON files as arrays of plain structs: waves, items, prices.
use crate::ctx::{ctx_access, text};
use crate::reflect::{check_fields, fields_from_c};
use crate::{Failure, PonkoCtx, PonkoField, PonkoStatus, boundary, engine_error, invalid, invalid_owned};
use ponko::reflect::json::Value;
use std::ffi::{c_char, c_void};

/// The list called `at` in `file`: a field, or a field of a field with a
/// dot between them; the file itself if `at` is empty.
fn list_at<'a>(file: &'a Value, at: &str) -> Result<&'a Vec<Value>, Failure> {
    let mut found = file;
    for name in at.split('.').filter(|name| !name.is_empty()) {
        found = found
            .get(name)
            .ok_or_else(|| engine_error(not_there(format!("there is no `{name}` for the list `{at}`"))))?;
    }
    found.as_array().ok_or_else(|| {
        invalid_owned(match at {
            "" => "expected a list".to_string(),
            _ => format!("`{at}` is not a list"),
        })
    })
}

fn not_there(message: String) -> ponko::prelude::Error {
    ponko::prelude::Error::new(ponko::prelude::ErrorKind::NotFound, message)
}

/// Writes the first `capacity` entries of the list `at` of `file` into
/// `values` and how many there are into `out_count`.
///
/// # Safety
/// As `ponko_read_list`, with the file read already.
#[allow(clippy::too_many_arguments)]
unsafe fn read_list(
    file: &Value,
    at: *const c_char,
    fields: *const PonkoField,
    field_count: usize,
    size: usize,
    values: *mut c_void,
    capacity: usize,
    out_count: *mut usize,
) -> Result<(), Failure> {
    if out_count.is_null() || (values.is_null() && capacity > 0) {
        return Err(invalid("output is null"));
    }
    // SAFETY: a NUL-terminated string or null, and `field_count` readable fields.
    let (at, fields) = unsafe {
        let at = if at.is_null() { "" } else { text(at)? };
        (at, fields_from_c(fields, field_count)?)
    };
    check_fields(&fields, size, "struct")?;
    let list = list_at(file, at)?;
    let shown = list.len().min(capacity);
    let mut bytes = vec![0_u8; shown * size];
    // SAFETY: `values` holds `capacity` structs of `size` bytes.
    unsafe { std::ptr::copy_nonoverlapping(values.cast::<u8>().cast_const(), bytes.as_mut_ptr(), bytes.len()) };
    // Every entry is checked, also when only counting.
    let mut spare = vec![0; size];
    for (i, entry) in list.iter().enumerate() {
        let into = match i < shown {
            true => &mut bytes[i * size..(i + 1) * size],
            false => &mut spare[..],
        };
        ponko::reflect::read_entry(i, entry, &fields, into).map_err(invalid_owned)?;
    }
    // SAFETY: as above, and `out_count` is writable.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), values.cast(), bytes.len());
        out_count.write(list.len());
    }
    Ok(())
}

/// Reads a list from JSON text into an array of plain structs. `fields`
/// describe the struct, as for `ponko_component_reflect`, and `size` is its
/// size. Fill the structs with what an entry may leave out first: only the
/// fields it has are written. One field with an empty name is the whole
/// entry, for a list of numbers or texts.
///
/// `at` names the list in the file: `"waves"`, or `"easy.waves"` for one
/// inside another object; null or empty if the file is the list. The first
/// `capacity` entries are written and `*out_count` is how many there are:
/// call it with 0 to know how much room to make. On an error nothing is
/// written: `PONKO_NOT_FOUND` if there is no such list, and
/// `ponko_last_error()` says which entry and field doesn't fit.
///
/// Ownership: `values` stays the caller's; it is only used during the call.
/// ```
/// use ponko_ffi::*;
/// let field = PonkoField { name: c"".as_ptr(), kind: PonkoFieldType::PONKO_FIELD_F32 as u32, offset: 0 };
/// let (mut prices, mut n) = ([0.0_f32; 4], 0);
/// let json = c"{\"prices\": [1.5, 20]}".as_ptr();
/// let s = unsafe { ponko_read_list(json, c"prices".as_ptr(), &field, 1, 4, prices.as_mut_ptr().cast(), 4, &mut n) };
/// assert_eq!((s, n, prices), (PonkoStatus::PONKO_OK, 2, [1.5, 20.0, 0.0, 0.0]));
/// ```
/// # Safety
/// `json` NUL-terminated; `at` too, or null; `fields` must hold
/// `field_count` fields with valid names; `values` must hold `capacity`
/// structs of `size` bytes, all of them set; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_read_list(
    json: *const c_char,
    at: *const c_char,
    fields: *const PonkoField,
    field_count: usize,
    size: usize,
    values: *mut c_void,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let file: Value = ponko::reflect::json::from_str(text(json)?).map_err(|e| {
            engine_error(ponko::prelude::Error::new(
                ponko::prelude::ErrorKind::Json,
                format!("not JSON: {e}"),
            ))
        })?;
        read_list(&file, at, fields, field_count, size, values, capacity, out_count)
    })
}

/// `ponko_read_list` for the JSON file `path` in `assets/` (or another
/// asset source).
///
/// Ownership: `values` stays the caller's; it is only used during the call.
/// ```
/// let null = std::ptr::null_mut();
/// let s = unsafe { ponko_ffi::ponko_ctx_load_list(null, c"waves.json".as_ptr(), std::ptr::null(), std::ptr::null(), 0, 4, std::ptr::null_mut(), 0, &mut 0) };
/// assert_eq!(s as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the rest as `ponko_read_list`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_list(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: *const c_char,
    fields: *const PonkoField,
    field_count: usize,
    size: usize,
    values: *mut c_void,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let file = ctx_access(ctx, |c| c.assets.read_json_value(text(path)?).map_err(engine_error))?;
        read_list(&file, at, fields, field_count, size, values, capacity, out_count)
    })
}
