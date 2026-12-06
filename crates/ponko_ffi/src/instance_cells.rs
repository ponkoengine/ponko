//! Instance cells (Rust `InstanceCell`): the instances of one spatial cell
//! of an instance batch, added, replaced and freed on their own, without
//! uploading the batch's other instances again. A native game builds a
//! cell's matrices on its own threads and adds the cell from the game's.
use crate::ctx::{ctx_access, out};
use crate::three::{PonkoInstanceBatch, instance_arrays};
use crate::types::PonkoColor;
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};
use ponko::__ffi;
use ponko::render::{InstanceBatch, InstanceCell};

/// One cell of an instance batch (Rust `InstanceCell`). A handle; free it
/// with `ponko_ctx_free_instance_cell`. Freeing its batch frees it too.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PonkoInstanceCell {
    /// Opaque cell identifier.
    pub id: u32,
}

/// Adds a cell of `count` column-major affine matrices to `batch` and
/// uploads it now (Rust `Graphics::add_instance_cell`). Zero colours use the
/// batch's tint; otherwise `color_count` equals `count` (sRGB). A freed
/// batch, mismatched counts or a non-affine matrix is an error.
/// ```
/// let mut cell = ponko_ffi::PonkoInstanceCell::default();
/// let status = unsafe {
///     ponko_ffi::ponko_ctx_add_instance_cell(
///         std::ptr::null_mut(), Default::default(), std::ptr::null(), 0, std::ptr::null(), 0, &mut cell)
/// };
/// assert_eq!(status as u32, 1);
/// ```
/// # Safety
/// Context is live or null; nonempty arrays have their stated lengths;
/// output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_add_instance_cell(
    ctx: *mut PonkoCtx,
    batch: PonkoInstanceBatch,
    matrices: *const [f32; 16],
    count: usize,
    colors: *const PonkoColor,
    color_count: usize,
    output: *mut PonkoInstanceCell,
) -> PonkoStatus {
    // SAFETY: forwarded array/context/output contracts; validation precedes slicing.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if output.is_null() {
                return Err(invalid("null instance cell output"));
            }
            let batch = __ffi::from_id::<InstanceBatch>(batch.id);
            if !c.gfx.is_live(batch) {
                return Err(invalid("invalid instance batch"));
            }
            let (transforms, colors) = instance_arrays(matrices, count, colors, color_count)?;
            let cell = c.gfx.add_instance_cell(batch, &transforms, &colors);
            out(output, PonkoInstanceCell { id: __ffi::id(cell) })
        })
    })
}

/// Replaces a cell's instances, as `ponko_ctx_add_instance_cell` takes
/// them, and uploads them now; the batch's other cells stay as they are
/// (Rust `Graphics::replace_instance_cell`). A freed cell is an error.
/// # Safety
/// Context is live or null; nonempty arrays have their stated lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_replace_instance_cell(
    ctx: *mut PonkoCtx,
    cell: PonkoInstanceCell,
    matrices: *const [f32; 16],
    count: usize,
    colors: *const PonkoColor,
    color_count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded array/context contracts; validation precedes slicing.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let (transforms, colors) = instance_arrays(matrices, count, colors, color_count)?;
            if !c
                .gfx
                .replace_instance_cell(__ffi::from_id::<InstanceCell>(cell.id), &transforms, &colors)
            {
                return Err(invalid("invalid instance cell"));
            }
            Ok(())
        })
    })
}

/// How many instances a cell draws, in `*output` (Rust
/// `Graphics::instance_cell_len`). A freed cell is an error.
/// # Safety
/// Context is live or null; output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_instance_cell_len(
    ctx: *mut PonkoCtx,
    cell: PonkoInstanceCell,
    output: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded context/output contracts.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let Some(len) = c.gfx.instance_cell_len(__ffi::from_id::<InstanceCell>(cell.id)) else {
                return Err(invalid("invalid instance cell"));
            };
            out(output, len)
        })
    })
}

/// Frees a cell: only its instances stop drawing, and its GPU memory goes
/// to later cells. Freeing it again does nothing.
/// # Safety
/// Context is live or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_free_instance_cell(ctx: *mut PonkoCtx, cell: PonkoInstanceCell) -> PonkoStatus {
    // SAFETY: forwarded context contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.gfx.free(__ffi::from_id::<InstanceCell>(cell.id));
            Ok(())
        })
    })
}

/// `count` emissive strengths at `values` (none for a zero count), checked:
/// each finite and at least 0.
///
/// # Safety
/// Nonnull `values` holds `count` floats.
unsafe fn emissive_values<'a>(values: *const f32, count: usize) -> Result<&'a [f32], crate::Failure> {
    if count == 0 {
        return Ok(&[]);
    }
    if values.is_null() || count > 16_777_216 {
        return Err(invalid("null or too many emissive strengths"));
    }
    // SAFETY: the caller's contract; nonnull and `count` long.
    let values = unsafe { std::slice::from_raw_parts(values, count) };
    if values.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(invalid("emissive strengths must be finite and >= 0"));
    }
    Ok(values)
}

/// Sets how strongly instances of `batch` glow (Rust
/// `Graphics::set_instance_emissive`): `values[i]` for the instance at
/// index `first + i`, in the order the matrices were given when the batch
/// was made or last updated. Each copy multiplies its material's emissive
/// color and map by it: 0 dark, 1 (every instance's until set) as the
/// material says, more brighter. Only the instances that changed are
/// uploaded again. Updating the batch's matrices sets every strength back
/// to 1. A freed batch, a range past its instances, or a strength that is
/// negative or not finite is an error.
/// ```
/// let status = unsafe {
///     ponko_ffi::ponko_ctx_set_instance_emissive(std::ptr::null_mut(), Default::default(), 0, std::ptr::null(), 0)
/// };
/// assert_eq!(status as u32, 1);
/// ```
/// # Safety
/// Context is live or null; nonnull `values` holds `count` floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_instance_emissive(
    ctx: *mut PonkoCtx,
    batch: PonkoInstanceBatch,
    first: usize,
    values: *const f32,
    count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded array/context contracts; validation precedes the call.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let batch = __ffi::from_id::<InstanceBatch>(batch.id);
            let Some(len) = c.gfx.instance_batch_len(batch) else {
                return Err(invalid("invalid instance batch"));
            };
            let values = emissive_values(values, count)?;
            if first.checked_add(count).is_none_or(|end| end > len) {
                return Err(invalid("emissive strengths past the batch's instances"));
            }
            c.gfx.set_instance_emissive(batch, first, values);
            Ok(())
        })
    })
}

/// The emissive strength of `batch`'s instance at `index`, in `*output`
/// (Rust `Graphics::instance_emissive`). A freed batch or an index past its
/// instances is an error.
/// # Safety
/// Context is live or null; output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_instance_emissive(
    ctx: *mut PonkoCtx,
    batch: PonkoInstanceBatch,
    index: usize,
    output: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded context/output contracts.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let Some(value) = c
                .gfx
                .instance_emissive(__ffi::from_id::<InstanceBatch>(batch.id), index)
            else {
                return Err(invalid("invalid instance batch or index"));
            };
            out(output, value)
        })
    })
}

/// Sets how strongly instances of `cell` glow, as
/// `ponko_ctx_set_instance_emissive` does for a batch (Rust
/// `Graphics::set_instance_cell_emissive`). Replacing the cell's instances
/// sets every strength back to 1. A freed cell, one not uploaded yet, a
/// range past its instances, or a strength that is negative or not finite
/// is an error.
/// # Safety
/// Context is live or null; nonnull `values` holds `count` floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_instance_cell_emissive(
    ctx: *mut PonkoCtx,
    cell: PonkoInstanceCell,
    first: usize,
    values: *const f32,
    count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded array/context contracts; validation precedes the call.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let cell = __ffi::from_id::<InstanceCell>(cell.id);
            let Some(len) = c.gfx.instance_cell_len(cell) else {
                return Err(invalid("invalid instance cell"));
            };
            let values = emissive_values(values, count)?;
            if first.checked_add(count).is_none_or(|end| end > len) {
                return Err(invalid("emissive strengths past the cell's instances"));
            }
            if !c.gfx.set_instance_cell_emissive(cell, first, values) {
                return Err(invalid("instance cell not uploaded yet"));
            }
            Ok(())
        })
    })
}

/// The emissive strength of `cell`'s instance at `index`, in `*output`
/// (Rust `Graphics::instance_cell_emissive`). A freed cell, one not
/// uploaded yet, or an index past its instances is an error.
/// # Safety
/// Context is live or null; output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_instance_cell_emissive(
    ctx: *mut PonkoCtx,
    cell: PonkoInstanceCell,
    index: usize,
    output: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded context/output contracts.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let Some(value) = c
                .gfx
                .instance_cell_emissive(__ffi::from_id::<InstanceCell>(cell.id), index)
            else {
                return Err(invalid("invalid instance cell or index"));
            };
            out(output, value)
        })
    })
}
