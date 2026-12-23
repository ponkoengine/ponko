//! What a program built against ABI 2 finds under the names ABI 3 removed.
//!
//! Without these the system's loader ends such a program with a missing
//! symbol, or, where it looks symbols up on first use, in the middle of a run.
//! With them it starts, and each removed call fails with
//! `PONKO_INVALID_ARGUMENT` and an error that says what to do. C++ programs
//! stop earlier: `ponko.hpp` compares the ABI versions when the first game or
//! world is made.
//!
//! None of these is in `ponko.h`: cbindgen doesn't see functions a macro
//! makes, and a program built against ABI 3 can't call them.

use crate::{PonkoStatus, boundary, invalid_owned};

fn refuse(old: &str, new: &str) -> PonkoStatus {
    boundary(|| {
        Err(invalid_owned(format!(
            "{old} is gone since C ABI 3, and this program was built against C ABI 2: rebuild it with this \
             version's ponko.h and call {new} (the guide's \"The 1.0 C ABI\" has every change)"
        )))
    })
}

/// Calls that returned a `PonkoStatus`. Their arguments are never read, so
/// it doesn't matter that these take none: the caller cleans them up in every
/// C calling convention of the supported targets.
macro_rules! removed {
    ($($old:ident => $new:ident;)*) => { $(
        #[unsafe(no_mangle)]
        extern "C" fn $old() -> PonkoStatus {
            refuse(stringify!($old), stringify!($new))
        }
    )* };
}

removed! {
    ponko_ctx_bake_navmesh => ponko_ctx_bake_navmesh_ex;
    ponko_ctx_camera3d => ponko_ctx_camera3d_ex;
    ponko_ctx_cast_box2d => ponko_ctx_cast_box2d_ex;
    ponko_ctx_cast_box3d => ponko_ctx_cast_box3d_ex;
    ponko_ctx_cast_capsule2d => ponko_ctx_cast_capsule2d_ex;
    ponko_ctx_cast_capsule3d => ponko_ctx_cast_capsule3d_ex;
    ponko_ctx_cast_circle2d => ponko_ctx_cast_circle2d_ex;
    ponko_ctx_cast_ray2d => ponko_ctx_cast_ray2d_ex;
    ponko_ctx_cast_ray2d_all => ponko_ctx_cast_ray2d_all_ex;
    ponko_ctx_cast_ray3d => ponko_ctx_cast_ray3d_ex;
    ponko_ctx_cast_ray3d_all => ponko_ctx_cast_ray3d_all_ex;
    ponko_ctx_cast_sphere3d => ponko_ctx_cast_sphere3d_ex;
    ponko_ctx_closest_point2d => ponko_ctx_closest_point2d_ex;
    ponko_ctx_closest_point3d => ponko_ctx_closest_point3d_ex;
    ponko_ctx_create_crowd => ponko_ctx_create_crowd_ex;
    ponko_ctx_create_material => ponko_ctx_create_material_ex;
    ponko_ctx_debug_arrow2d => ponko_ctx_debug_arrow2d_ex;
    ponko_ctx_debug_box2d => ponko_ctx_debug_box2d_ex;
    ponko_ctx_debug_capsule2d => ponko_ctx_debug_capsule2d_ex;
    ponko_ctx_debug_circle2d => ponko_ctx_debug_circle2d_ex;
    ponko_ctx_debug_grid2d => ponko_ctx_debug_grid2d_ex;
    ponko_ctx_debug_line2d => ponko_ctx_debug_line2d_ex;
    ponko_ctx_debug_polyline2d => ponko_ctx_debug_polyline2d_ex;
    ponko_ctx_debug_ray2d => ponko_ctx_debug_ray2d_ex;
    ponko_ctx_debug_text2d => ponko_ctx_debug_text2d_ex;
    ponko_ctx_lighting => ponko_ctx_lighting_ex;
    ponko_ctx_live_counts => ponko_ctx_live_counts_ex;
    ponko_ctx_overlap_box2d => ponko_ctx_overlap_box2d_ex;
    ponko_ctx_overlap_box3d => ponko_ctx_overlap_box3d_ex;
    ponko_ctx_overlap_capsule2d => ponko_ctx_overlap_capsule2d_ex;
    ponko_ctx_overlap_capsule3d => ponko_ctx_overlap_capsule3d_ex;
    ponko_ctx_overlap_circle2d => ponko_ctx_overlap_circle2d_ex;
    ponko_ctx_overlap_point2d => ponko_ctx_overlap_point2d_ex;
    ponko_ctx_overlap_point3d => ponko_ctx_overlap_point3d_ex;
    ponko_ctx_overlap_sphere3d => ponko_ctx_overlap_sphere3d_ex;
    ponko_ctx_penetrations2d => ponko_ctx_penetrations2d_ex;
    ponko_ctx_penetrations3d => ponko_ctx_penetrations3d_ex;
    ponko_ctx_post => ponko_ctx_post_ex;
    ponko_ctx_set_camera3d => ponko_ctx_set_camera3d_ex;
    ponko_ctx_set_lighting => ponko_ctx_set_lighting_ex;
    ponko_ctx_set_particle_emitter3d => ponko_ctx_set_particle_emitter3d_ex;
    ponko_ctx_set_post => ponko_ctx_set_post_ex;
    ponko_ctx_set_target_cameras => ponko_ctx_set_target_cameras_ex;
    ponko_ctx_set_touch_controls => ponko_ctx_set_touch_controls_ex;
    ponko_ctx_ui_frame => ponko_ctx_ui_frame_ex;
    ponko_ctx_ui_next_event => ponko_ctx_ui_next_event_ex;
    ponko_ctx_ui_push_screen => ponko_ctx_ui_push_screen_with_mode;
    ponko_ctx_ui_set_theme => ponko_ctx_ui_set_theme_ex;
    ponko_ctx_ui_theme => ponko_ctx_ui_theme_ex;
    ponko_ctx_update_material => ponko_ctx_update_material_ex;
    ponko_ctx_upload_stats => ponko_ctx_upload_stats_ex;
    ponko_get_collider_ex => ponko_collider_ex;
    ponko_gltf_scene_load => ponko_ctx_load_gltf_scene;
}

/// Calls that returned a struct: `$words` `u32`s, all zero. That is what the
/// caller made room for; the call it hands the struct to refuses it.
macro_rules! removed_struct {
    ($($old:ident: $words:literal => $new:ident;)*) => { $(
        #[unsafe(no_mangle)]
        extern "C" fn $old() -> Words<$words> {
            refuse(stringify!($old), stringify!($new));
            Words([0; $words])
        }
    )* };
}

/// A struct of `N` words, returned through memory as the ABI 2 structs were
/// (all are larger than 16 bytes).
#[repr(C)]
struct Words<const N: usize>([u32; N]);

removed_struct! {
    ponko_draw_params_default: 15 => ponko_draw_params_defaults;
    ponko_draw_params_with_space: 15 => ponko_draw_params_defaults;
    ponko_text_params_default: 7 => ponko_text_params_defaults;
    ponko_query_filter3d: 8 => ponko_query_filter_ex_defaults;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_call_fails_with_the_way_out() {
        assert_eq!(ponko_ctx_lighting(), PonkoStatus::PONKO_INVALID_ARGUMENT);
        // SAFETY: the engine's thread-local, NUL-terminated text.
        let text = unsafe { std::ffi::CStr::from_ptr(crate::ponko_last_error()) }
            .to_str()
            .unwrap();
        for part in [
            "ponko_ctx_lighting is gone",
            "built against C ABI 2",
            "rebuild",
            "ponko_ctx_lighting_ex",
        ] {
            assert!(text.contains(part), "{part:?} is not in {text:?}");
        }
    }
}
