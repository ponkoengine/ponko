//! `ponko_ctx_rewind_*` from C: time runs backwards while a system asks, and
//! a named resource goes with it.
use ponko_ffi::*;
use std::ffi::{c_char, c_void};
use std::ptr::null_mut;

use PonkoStatus::*;

unsafe fn number(world: *mut PonkoWorld, name: *const c_char) -> u32 {
    let mut value = 0u32;
    // SAFETY: the resource is a `u32`.
    let status = unsafe { ponko_resource_get(world, name, (&raw mut value).cast(), 4) };
    assert_eq!(status, PONKO_OK);
    value
}

unsafe fn set(world: *mut PonkoWorld, name: *const c_char, value: u32) {
    // SAFETY: `value` is 4 readable bytes.
    let status = unsafe { ponko_resource_set(world, name, (&raw const value).cast(), 4, 4) };
    assert_eq!(status, PONKO_OK);
}

unsafe fn text(
    ctx: *mut PonkoCtx,
    get: unsafe extern "C" fn(*mut PonkoCtx, *mut c_char, usize, *mut usize) -> PonkoStatus,
) -> String {
    let (mut buffer, mut len) = ([0u8; 200], 0);
    // SAFETY: the buffer has the capacity that is given.
    assert_eq!(unsafe { get(ctx, buffer.as_mut_ptr().cast(), 200, &mut len) }, PONKO_OK);
    String::from_utf8(buffer[..len].to_vec()).expect("UTF-8")
}

/// `Score` counts ticks and goes back, `Ran` counts them and doesn't.
unsafe extern "C" fn count(ctx: *mut PonkoCtx, _: *mut c_void) {
    unsafe {
        let world = ponko_ctx_world(ctx);
        let (score, ran) = (number(world, c"Score".as_ptr()), number(world, c"Ran".as_ptr()));
        set(world, c"Ran".as_ptr(), ran + 1);
        if ran == 0 {
            assert_eq!(ponko_world_snapshot_resource(world, c"Score".as_ptr()), PONKO_OK);
            assert_eq!(ponko_ctx_rewind_memory_limit(ctx, 1 << 24), PONKO_OK);
            assert_eq!(ponko_ctx_rewind_keep(ctx, f32::NAN), PONKO_INVALID_ARGUMENT);
            assert_eq!(ponko_ctx_rewind_keep(ctx, 2.0), PONKO_OK);
        }
        assert_eq!(u64::from(score), ponko_ctx_sim_tick(ctx), "tick after tick");
        let mut state = PonkoRewindState::default();
        assert_eq!(ponko_ctx_rewind_state(ctx, &mut state), PONKO_OK);
        assert_eq!(state.rewinding, (21..31).contains(&ran), "{ran}");
        if (20..30).contains(&ran) {
            assert!(state.any && state.newest == u64::from(score) && state.oldest == 1 && state.bytes > 0);
            assert_eq!(ponko_ctx_rewind_back(ctx, 1), PONKO_OK);
        }
        if ran == 25 {
            assert_eq!(text(ctx, ponko_ctx_rewind_problem), "");
            assert_eq!(text(ctx, ponko_ctx_rewind_left_out), "Ran");
        }
        set(world, c"Score".as_ptr(), score + 1);
    }
}

#[test]
fn a_c_game_goes_back_with_the_resources_it_names() {
    unsafe {
        let g = ponko_game_new(c"rewind".as_ptr(), 1, 1);
        assert_eq!(
            ponko_game_sim_system(g, c"count".as_ptr(), 1, Some(count), null_mut()),
            PONKO_OK
        );
        unsafe extern "C" fn setup(ctx: *mut PonkoCtx, _: *mut c_void) {
            unsafe {
                set(ponko_ctx_world(ctx), c"Score".as_ptr(), 0);
                set(ponko_ctx_world(ctx), c"Ran".as_ptr(), 0);
            }
        }
        let mut world = null_mut();
        assert_eq!(
            ponko_game_run_headless(g, 40, Some(setup), null_mut(), &mut world),
            PONKO_OK
        );
        // 20 ticks on, 10 back, 10 on.
        assert_eq!(
            (number(world, c"Ran".as_ptr()), number(world, c"Score".as_ptr())),
            (40, 20)
        );
        ponko_world_free(world);
    }
}
