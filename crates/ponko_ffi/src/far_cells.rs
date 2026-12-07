//! Merged far cells and clustered far meshes (Rust `FarCellBuilder` and
//! `MeshData::clustered`): the far representation of dense instanced
//! content. Plain CPU work on mesh data; no context needed.

use ponko::render::FarCellBuilder;

use crate::three::{PonkoMeshData, PonkoVec3, instance_arrays};
use crate::types::*;
use crate::{PonkoStatus, boundary, invalid};

/// A far cell being built (Rust `FarCellBuilder`): copies of meshes merged
/// into one mesh relative to the cell's origin. An owned handle: free it
/// with `ponko_far_cell_free`.
pub struct PonkoFarCell(FarCellBuilder);

fn grid_ok(grid: f32) -> bool {
    grid.is_finite() && grid > 0.0
}

/// A simplified copy of mesh data for far levels and shadow meshes (Rust
/// `MeshData::clustered`): every corner within one `grid`-wide cube
/// becomes one, triangles left without area are dropped. Texture
/// coordinates, skinning and morph targets are not kept. The result may
/// have no triangles when nothing is left: don't make a mesh of it then.
/// Null (see `ponko_last_error`) for null data or a grid that isn't finite
/// and positive.
///
/// Ownership: the returned mesh data is the caller's (null on failure); free it
/// with ponko_mesh_data_free.
///
/// # Safety
/// `data` is null or live mesh data.
/// ```
/// use ponko_ffi::*;
/// let sphere = ponko_mesh_data_sphere(1.0, 16);
/// let far = unsafe { ponko_mesh_data_clustered(sphere, 0.5) };
/// assert!(!far.is_null());
/// assert!(unsafe { ponko_mesh_data_clustered(sphere, 0.0) }.is_null());
/// unsafe { ponko_mesh_data_free(far) };
/// unsafe { ponko_mesh_data_free(sphere) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_mesh_data_clustered(data: *const PonkoMeshData, grid: f32) -> *mut PonkoMeshData {
    let mut result = std::ptr::null_mut();
    boundary(|| {
        // SAFETY: caller passes null or live mesh data.
        let Some(data) = (unsafe { data.as_ref() }) else {
            return Err(invalid("mesh data is null"));
        };
        if !grid_ok(grid) {
            return Err(invalid("the grid must be finite and > 0"));
        }
        result = Box::into_raw(Box::new(PonkoMeshData(data.0.clustered(grid))));
        Ok(())
    });
    result
}

/// How wide one pixel is at `distance` for a view `fov_y` radians high
/// drawn on `screen_height` pixels (Rust `FarCellBuilder::pixel_size`): a
/// grid for `ponko_far_cell_build` and `ponko_mesh_data_clustered`.
/// ```
/// let pixel = ponko_ffi::ponko_far_pixel_size(1000.0, 90f32.to_radians(), 1000.0);
/// assert!((pixel - 2.0).abs() < 1e-4);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_far_pixel_size(distance: f32, fov_y: f32, screen_height: f32) -> f32 {
    FarCellBuilder::pixel_size(distance, fov_y, screen_height)
}

/// An empty far cell whose merged mesh is placed at `origin` (usually the
/// cell's centre; positions are kept relative to it).
///
/// Ownership: the returned cell is the caller's; free it with
/// ponko_far_cell_free.
/// ```
/// use ponko_ffi::*;
/// let cell = ponko_far_cell_new(PonkoVec3 { x: 512.0, y: 0.0, z: 512.0 });
/// assert_eq!(unsafe { ponko_far_cell_copies(cell) }, 0);
/// unsafe { ponko_far_cell_free(cell) };
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_far_cell_new(origin: PonkoVec3) -> *mut PonkoFarCell {
    Box::into_raw(Box::new(PonkoFarCell(FarCellBuilder::new(to_c(origin)))))
}

/// Frees a far cell. Null is ignored.
/// # Safety
/// `cell` must be null or live, and not used afterwards.
/// ```
/// unsafe { ponko_ffi::ponko_far_cell_free(std::ptr::null_mut()) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_free(cell: *mut PonkoFarCell) {
    if !cell.is_null() {
        // SAFETY: caller passes a cell from ponko_far_cell_new, once.
        drop(unsafe { Box::from_raw(cell) });
    }
}

/// Adds `count` copies of `mesh` at `matrices` (column-major 4 × 4, as
/// for instance batches) in a material of `color` (sRGB), each tinted by
/// its entry of `colors` (`color_count` 0: white; otherwise one per
/// copy), as an instance batch draws them (Rust `FarCellBuilder::add`).
/// The mesh's corner colours multiply in; texture coordinates are not
/// kept. `PONKO_INVALID_ARGUMENT` for a null cell or mesh, mismatched
/// counts, or a transform that is not finite and affine; nothing is added
/// then.
///
/// # Safety
/// `cell` and `mesh` are null or live; non-null arrays hold the stated counts.
/// ```
/// use ponko_ffi::{PonkoStatus::*, *};
/// let cell = ponko_far_cell_new(PonkoVec3::default());
/// let cube = ponko_mesh_data_cube(10.0);
/// let white = PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
/// let mut at = [0.0f32; 16];
/// (at[0], at[5], at[10], at[15], at[12]) = (1.0, 1.0, 1.0, 1.0, 100.0);
/// assert_eq!(unsafe { ponko_far_cell_add(cell, cube, white, &at, 1, std::ptr::null(), 0) }, PONKO_OK);
/// assert_eq!(unsafe { ponko_far_cell_add(cell, cube, white, &at, 1, &white, 2) }, PONKO_INVALID_ARGUMENT);
/// assert_eq!(unsafe { ponko_far_cell_copies(cell) }, 1);
/// unsafe { ponko_mesh_data_free(cube) };
/// unsafe { ponko_far_cell_free(cell) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_add(
    cell: *mut PonkoFarCell,
    mesh: *const PonkoMeshData,
    color: PonkoColor,
    matrices: *const [f32; 16],
    count: usize,
    colors: *const PonkoColor,
    color_count: usize,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller passes null or live handles.
        let (Some(cell), Some(mesh)) = (unsafe { cell.as_mut() }, unsafe { mesh.as_ref() }) else {
            return Err(invalid("far cell or mesh data is null"));
        };
        // SAFETY: caller passes arrays of the stated counts; checked inside.
        let (transforms, colors) = unsafe { instance_arrays(matrices, count, colors, color_count) }?;
        cell.0.add(&mesh.0, to_c(color), &transforms, &colors);
        Ok(())
    })
}

/// The merged mesh, simplified on a grid of `grid`-wide cubes (Rust
/// `FarCellBuilder::build`): positions relative to the cell's origin,
/// normals and corner colours. Draw it with one white material, as a
/// one-copy instance batch at the cell's origin. It may have no triangles
/// when nothing is left. Null (see `ponko_last_error`) for a null cell or
/// a grid that isn't finite and positive.
///
/// Ownership: the returned mesh data is the caller's (null on failure); free it
/// with ponko_mesh_data_free.
///
/// # Safety
/// `cell` is null or live.
/// ```
/// use ponko_ffi::*;
/// let cell = ponko_far_cell_new(PonkoVec3::default());
/// let empty = unsafe { ponko_far_cell_build(cell, 1.0) };
/// assert!(!empty.is_null());
/// assert!(unsafe { ponko_far_cell_build(cell, f32::NAN) }.is_null());
/// unsafe { ponko_mesh_data_free(empty) };
/// unsafe { ponko_far_cell_free(cell) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_build(cell: *const PonkoFarCell, grid: f32) -> *mut PonkoMeshData {
    let mut result = std::ptr::null_mut();
    boundary(|| {
        // SAFETY: caller passes null or a live cell.
        let Some(cell) = (unsafe { cell.as_ref() }) else {
            return Err(invalid("far cell is null"));
        };
        if !grid_ok(grid) {
            return Err(invalid("the grid must be finite and > 0"));
        }
        result = Box::into_raw(Box::new(PonkoMeshData(cell.0.build(grid))));
        Ok(())
    });
    result
}

/// The distance (to the cell's origin) at which the merged mesh should
/// start when the copies' own levels end at `copies_end` (Rust
/// `FarCellBuilder::switch_distance`): `copies_end` less the cell's
/// radius, never below 0. 0 for a null cell.
///
/// # Safety
/// `cell` is null or live.
/// ```
/// use ponko_ffi::*;
/// let cell = ponko_far_cell_new(PonkoVec3::default());
/// assert_eq!(unsafe { ponko_far_cell_switch_distance(cell, 2000.0) }, 2000.0);
/// unsafe { ponko_far_cell_free(cell) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_switch_distance(cell: *const PonkoFarCell, copies_end: f32) -> f32 {
    // SAFETY: caller passes null or a live cell.
    unsafe { cell.as_ref() }.map_or(0.0, |c| c.0.switch_distance(copies_end))
}

/// The distance from the cell's origin to the farthest corner added (Rust
/// `FarCellBuilder::radius`). 0 for a null cell.
///
/// # Safety
/// `cell` is null or live.
/// ```
/// use ponko_ffi::*;
/// let cell = ponko_far_cell_new(PonkoVec3::default());
/// assert_eq!(unsafe { ponko_far_cell_radius(cell) }, 0.0);
/// unsafe { ponko_far_cell_free(cell) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_radius(cell: *const PonkoFarCell) -> f32 {
    // SAFETY: caller passes null or a live cell.
    unsafe { cell.as_ref() }.map_or(0.0, |c| c.0.radius())
}

/// How many copies were added (Rust `FarCellBuilder::copies`). 0 for a
/// null cell.
///
/// # Safety
/// `cell` is null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_far_cell_copies(std::ptr::null()) }, 0);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_copies(cell: *const PonkoFarCell) -> usize {
    // SAFETY: caller passes null or a live cell.
    unsafe { cell.as_ref() }.map_or(0, |c| c.0.copies())
}

/// How many triangles the added copies hold in all, before simplifying
/// (Rust `FarCellBuilder::triangles`). 0 for a null cell.
///
/// # Safety
/// `cell` is null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_far_cell_triangles(std::ptr::null()) }, 0);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_triangles(cell: *const PonkoFarCell) -> usize {
    // SAFETY: caller passes null or a live cell.
    unsafe { cell.as_ref() }.map_or(0, |c| c.0.triangles())
}

/// Where the cell's merged mesh is placed (Rust `FarCellBuilder::origin`).
/// The zero vector for a null cell.
///
/// # Safety
/// `cell` is null or live.
/// ```
/// use ponko_ffi::*;
/// let cell = ponko_far_cell_new(PonkoVec3 { x: 1.0, y: 2.0, z: 3.0 });
/// assert_eq!(unsafe { ponko_far_cell_origin(cell) }.z, 3.0);
/// unsafe { ponko_far_cell_free(cell) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_far_cell_origin(cell: *const PonkoFarCell) -> PonkoVec3 {
    // SAFETY: caller passes null or a live cell.
    unsafe { cell.as_ref() }.map_or(PonkoVec3::default(), |c| to_c(c.0.origin()))
}
