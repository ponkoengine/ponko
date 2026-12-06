//! Where the light shafts are marched, through the C API (#736).
use ponko_ffi::*;
use std::ffi::c_void;
use std::ptr::null_mut;

use PonkoLightShaftMode::*;
use PonkoStatus::*;

/// What the system saw: each mode read back, and each status.
#[derive(Default)]
struct Seen {
    modes: Vec<u32>,
    statuses: Vec<PonkoStatus>,
}

unsafe extern "C" fn modes(ctx: *mut PonkoCtx, user: *mut c_void) {
    let seen = unsafe { &mut *user.cast::<Seen>() };
    let mut read = |seen: &mut Seen| {
        let mut mode = 99;
        assert_eq!(unsafe { ponko_ctx_light_shaft_mode(ctx, &mut mode) }, PONKO_OK);
        seen.modes.push(mode);
    };
    read(seen);
    for mode in [PONKO_LIGHT_SHAFT_MODE_HALF, PONKO_LIGHT_SHAFT_MODE_QUARTER] {
        seen.statuses
            .push(unsafe { ponko_ctx_set_light_shaft_mode(ctx, mode as u32) });
        read(seen);
    }
    // An unknown value changes nothing.
    seen.statuses.push(unsafe { ponko_ctx_set_light_shaft_mode(ctx, 3) });
    read(seen);
    seen.statuses
        .push(unsafe { ponko_ctx_set_light_shaft_mode(ctx, PONKO_LIGHT_SHAFT_MODE_IN_MATERIAL as u32) });
    read(seen);
    seen.statuses
        .push(unsafe { ponko_ctx_light_shaft_mode(ctx, null_mut()) });
}

#[test]
fn the_light_shaft_mode_round_trips_and_rejects_unknown_values() {
    let mut seen = Seen::default();
    unsafe {
        let game = ponko_game_new(c"shafts".as_ptr(), 1, 1);
        let user = (&raw mut seen).cast();
        assert_eq!(
            ponko_game_sim_system(game, c"s".as_ptr(), 1, Some(modes), user),
            PONKO_OK
        );
        let mut world = null_mut();
        assert_eq!(ponko_game_run_headless(game, 1, None, null_mut(), &mut world), PONKO_OK);
        ponko_world_free(world);
    }
    assert_eq!(seen.modes, [0, 1, 2, 2, 0], "in the materials by default");
    assert_eq!(seen.statuses[..2], [PONKO_OK, PONKO_OK]);
    assert_ne!(seen.statuses[2], PONKO_OK, "3 is not a mode");
    assert_eq!(seen.statuses[3], PONKO_OK);
    assert_ne!(seen.statuses[4], PONKO_OK, "a null out pointer");
}
