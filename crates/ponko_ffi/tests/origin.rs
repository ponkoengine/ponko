//! The world origin through the C API: shifting it moves the camera with
//! the world, and cell streamers keep their absolute grid.
mod common;
#[path = "common/short.rs"]
mod short;
use ponko_ffi::*;
use short::{get_camera3d, set_camera3d};
use std::ptr::null_mut;

use PonkoStatus::*;

fn v3(x: f32, y: f32, z: f32) -> PonkoVec3 {
    PonkoVec3 { x, y, z }
}

#[test]
fn shifting_the_origin_moves_the_camera_and_counts_the_shift() {
    let world = common::run_game(common::new_game(), 0, |ctx| unsafe {
        let mut camera = std::mem::zeroed::<PonkoCamera3D>();
        assert_eq!(get_camera3d(ctx, &mut camera), PONKO_OK);
        camera.position = v3(9000.0, 2.0, 0.0);
        assert_eq!(set_camera3d(ctx, &camera), PONKO_OK);
        assert_eq!(ponko_ctx_shift_origin(ctx, v3(8192.0, 0.0, 0.0)), PONKO_OK);
        assert_eq!(get_camera3d(ctx, &mut camera), PONKO_OK);
        assert_eq!(camera.position, v3(808.0, 2.0, 0.0));
        let (mut origin, mut shifts) = (PonkoDVec3::default(), 0);
        assert_eq!(ponko_ctx_world_origin(ctx, &mut origin, &mut shifts), PONKO_OK);
        assert_eq!(
            (origin, shifts),
            (
                PonkoDVec3 {
                    x: 8192.0,
                    y: 0.0,
                    z: 0.0
                },
                1
            )
        );
        // Near enough: no shift. Far: whole steps toward the focus.
        let mut shift = v3(1.0, 1.0, 1.0);
        assert_eq!(
            ponko_ctx_keep_origin_near(ctx, v3(100.0, 0.0, 0.0), 4000.0, &mut shift),
            PONKO_OK
        );
        assert_eq!(shift, v3(0.0, 0.0, 0.0));
        assert_eq!(
            ponko_ctx_keep_origin_near(ctx, v3(0.0, 0.0, -5000.0), 4000.0, &mut shift),
            PONKO_OK
        );
        assert_eq!(shift, v3(0.0, 0.0, -4096.0));
        assert_eq!(
            ponko_ctx_keep_origin_near(ctx, v3(0.0, 0.0, 0.0), 4000.0, null_mut()),
            PONKO_OK
        );
        assert_eq!(ponko_ctx_world_origin(ctx, &mut origin, null_mut()), PONKO_OK);
        assert_eq!(
            origin,
            PonkoDVec3 {
                x: 8192.0,
                y: 0.0,
                z: -4096.0
            }
        );
        assert_eq!(
            ponko_ctx_world_origin(ctx, null_mut(), null_mut()),
            PONKO_INVALID_ARGUMENT
        );
    });
    unsafe { ponko_world_free(world) };
}

#[test]
fn a_cell_streamer_with_an_origin_keeps_its_cells_across_a_shift() {
    let s = ponko_cells_new(256.0, 300.0, 400.0);
    unsafe {
        assert_eq!(ponko_cells_update(s, v3(9000.0, 0.0, 0.0), 100), PONKO_OK);
        let (mut loaded, mut before) = (false, 0);
        assert_eq!(
            ponko_cells_is_loaded(s, PonkoCell { x: 35, z: 0 }, &mut loaded, &mut before),
            PONKO_OK
        );
        assert!(loaded);
        assert_eq!(
            ponko_cells_set_origin(
                s,
                PonkoDVec3 {
                    x: 8192.0,
                    y: 0.0,
                    z: 0.0
                }
            ),
            PONKO_OK
        );
        assert_eq!(ponko_cells_update(s, v3(808.0, 0.0, 0.0), 100), PONKO_OK);
        let mut after = 0;
        assert_eq!(
            ponko_cells_is_loaded(s, PonkoCell { x: 35, z: 0 }, &mut loaded, &mut after),
            PONKO_OK
        );
        assert!(loaded && after == before, "the same cells: {before} then {after}");
        let mut corner = v3(0.0, 0.0, 0.0);
        assert_eq!(ponko_cells_corner(s, PonkoCell { x: 35, z: 0 }, &mut corner), PONKO_OK);
        assert_eq!(corner, v3(35.0 * 256.0 - 8192.0, 0.0, 0.0));
        assert_eq!(
            ponko_cells_corner(s, PonkoCell::default(), null_mut()),
            PONKO_INVALID_ARGUMENT
        );
        ponko_cells_free(s);
    }
}

#[test]
fn far_terrain_with_an_origin_is_built_where_its_corner_is_now() {
    let world = common::run_game(common::new_game(), 0, |ctx| unsafe {
        let mut ground = PonkoMaterial::default();
        assert_eq!(ponko_ctx_default_material(ctx, &mut ground), PONKO_OK);
        let heights = [0.0f32; 16];
        let far = ponko_far_terrain_new(
            heights.as_ptr(),
            16,
            4,
            PonkoVec2 { x: 0.0, y: 0.0 },
            100.0,
            100.0,
            ground,
        );
        assert!(!far.is_null());
        assert_eq!(ponko_ctx_shift_origin(ctx, v3(1024.0, 0.0, 0.0)), PONKO_OK);
        // No call: the far terrain follows the origin at its next update.
        assert_eq!(ponko_far_terrain_update(far, ctx), PONKO_OK);
        let (mut cut, mut meshes) = (true, 0);
        assert_eq!(
            ponko_far_terrain_is_cut(far, PonkoCell { x: 0, z: 0 }, &mut cut, &mut meshes),
            PONKO_OK
        );
        assert_eq!((cut, meshes), (false, 1));
        ponko_far_terrain_free(far);
    });
    unsafe { ponko_world_free(world) };
}

#[test]
fn camera_relative_rendering_is_off_until_it_is_set() {
    let world = common::run_game(common::new_game(), 0, |ctx| unsafe {
        let mut on = true;
        assert_eq!(ponko_ctx_camera_relative(ctx, &mut on), PONKO_OK);
        assert!(!on, "off by default");
        assert_eq!(ponko_ctx_set_camera_relative(ctx, true), PONKO_OK);
        assert_eq!(ponko_ctx_camera_relative(ctx, &mut on), PONKO_OK);
        assert!(on);
        assert_eq!(ponko_ctx_set_camera_relative(ctx, false), PONKO_OK);
        assert_eq!(ponko_ctx_camera_relative(ctx, &mut on), PONKO_OK);
        assert!(!on);
        assert_eq!(ponko_ctx_camera_relative(ctx, null_mut()), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_ctx_set_camera_relative(null_mut(), true), PONKO_INVALID_ARGUMENT);
    });
    unsafe { ponko_world_free(world) };
}
