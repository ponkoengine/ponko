//! Merged far cells and clustered far meshes from C (Rust `FarCellBuilder`
//! and `MeshData::clustered`).
use ponko_ffi::{PonkoStatus::*, *};

fn view(data: *const PonkoMeshData) -> PonkoMeshView {
    let mut v = std::mem::MaybeUninit::<PonkoMeshView>::uninit();
    // SAFETY: `data` is live mesh data and `v` is writable.
    assert_eq!(unsafe { ponko_mesh_data_view(data, v.as_mut_ptr()) }, PONKO_OK);
    // SAFETY: written just above.
    unsafe { v.assume_init() }
}

#[test]
fn a_far_cell_merges_copies_into_fewer_triangles_relative_to_its_origin() {
    let sphere = ponko_mesh_data_sphere(5.0, 16);
    let cell = ponko_far_cell_new(PonkoVec3 {
        x: 100.0,
        y: 0.0,
        z: 0.0,
    });
    let white = PonkoColor {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    let street: Vec<[f32; 16]> = (0..10)
        .map(|i| {
            [
                1.0,
                0.0,
                0.0,
                0.0,
                0.0,
                1.0,
                0.0,
                0.0,
                0.0,
                0.0,
                1.0,
                0.0,
                i as f32 * 15.0,
                5.0,
                0.0,
                1.0,
            ]
        })
        .collect();
    // SAFETY: live handles; arrays of the stated counts.
    unsafe {
        assert_eq!(
            ponko_far_cell_add(cell, sphere, white, street.as_ptr(), street.len(), std::ptr::null(), 0),
            PONKO_OK
        );
        let per_copy = view(sphere).index_count / 3;
        assert_eq!(ponko_far_cell_copies(cell), 10);
        assert_eq!(ponko_far_cell_triangles(cell), 10 * per_copy);
        assert_eq!(ponko_far_cell_center(cell).x, 100.0);
        let radius = ponko_far_cell_radius(cell);
        assert!(radius > 100.0 && radius < 110.0, "{radius}");
        assert_eq!(ponko_far_cell_switch_distance(cell, 2000.0), 2000.0 - radius);
        let grid = ponko_far_pixel_size(3000.0, 0.1, 128.0);
        assert!((grid - 2.0 * 3000.0 * 0.05f32.tan() / 128.0).abs() < 1e-4);
        let merged = ponko_far_cell_build(cell, 3.0);
        assert!(!merged.is_null());
        assert!(view(merged).index_count / 3 < ponko_far_cell_triangles(cell));
        ponko_mesh_data_free(merged);
        assert!(ponko_far_cell_build(cell, 0.0).is_null(), "the grid must be positive");
        ponko_far_cell_free(cell);
        ponko_mesh_data_free(sphere);
    }
}

#[test]
fn clustered_mesh_data_is_simpler_and_a_bad_grid_or_null_is_refused() {
    let sphere = ponko_mesh_data_sphere(1.0, 16);
    // SAFETY: live mesh data, or null where the call says it is refused.
    unsafe {
        let far = ponko_mesh_data_clustered(sphere, 0.5);
        assert!(!far.is_null());
        let (a, b) = (view(far).index_count, view(sphere).index_count);
        assert!(a > 0 && a < b, "{a} of {b}");
        ponko_mesh_data_free(far);
        assert!(ponko_mesh_data_clustered(sphere, f32::INFINITY).is_null());
        assert!(ponko_mesh_data_clustered(std::ptr::null(), 1.0).is_null());
        assert_eq!(ponko_far_cell_radius(std::ptr::null()), 0.0);
        ponko_mesh_data_free(sphere);
    }
}
