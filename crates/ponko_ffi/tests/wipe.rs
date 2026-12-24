//! Covering the screen around a change from C.
#[path = "common/mod.rs"]
mod common;
use common::{last_error, new_game, run_game};
use ponko_ffi::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use PonkoStatus::*;

#[derive(Default)]
struct Log {
    /// The tick the work ran on, and whether the screen was covered then.
    ran: Vec<(u64, bool)>,
    freed: u32,
    /// Ticks after which the screen was covered or closing.
    covered: Vec<u64>,
}

unsafe fn covers(ctx: *mut PonkoCtx) -> bool {
    let mut covers = false;
    assert_eq!(unsafe { ponko_ctx_wipe_covers(ctx, &mut covers) }, PONKO_OK);
    covers
}

unsafe extern "C" fn work(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe { (*user.cast::<Log>()).ran.push((ponko_ctx_sim_tick(ctx), covers(ctx))) }
}

unsafe extern "C" fn free_log(user: *mut c_void) {
    unsafe { (*user.cast::<Log>()).freed += 1 }
}

unsafe extern "C" fn watch(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        if covers(ctx) {
            (*user.cast::<Log>()).covered.push(ponko_ctx_sim_tick(ctx));
        }
    }
}

#[test]
fn the_work_runs_once_under_cover_and_the_screen_opens_again() {
    let mut log = Log::default();
    let user = (&raw mut log).cast::<c_void>();
    unsafe {
        let game = new_game();
        assert_eq!(ponko_game_headless_frames(game, true), PONKO_OK);
        assert_eq!(
            ponko_game_sim_system(game, c"watch".as_ptr(), 1, Some(watch), user),
            PONKO_OK
        );
        let world = run_game(game, 60, |ctx| {
            assert!(!covers(ctx));
            // Ten ticks to close and ten to open.
            let mut wipe = ponko_screen_wipe(PONKO_WIPE_CIRCLE, 10.0 / 60.0);
            let mut around = 0;
            assert_eq!(ponko_spawn(ponko_ctx_world(ctx), null(), 0, &mut around), PONKO_OK);
            wipe.has_center = true;
            wipe.center = around;
            assert_eq!(
                ponko_ctx_wipe(ctx, &wipe, Some(work), user, Some(free_log)),
                PONKO_OK,
                "{}",
                last_error()
            );
            assert_eq!(ponko_ctx_center_wipe(ctx, around), PONKO_OK);
        });
        assert_eq!(log.freed, 1, "freed after the call");
        ponko_world_free(world);
    }
    assert_eq!(log.freed, 1);
    let [(tick, covered)] = log.ran[..] else {
        panic!("the work ran once: {:?}", log.ran)
    };
    assert!(covered && (8..=13).contains(&tick), "tick {tick}, covered {covered}");
    let last = *log.covered.last().expect("the screen was covered");
    assert!(last < 30, "open again: {last}");
}

#[test]
fn a_wipe_that_makes_no_sense_is_refused_and_leaves_the_data_with_the_caller() {
    let mut log = Log::default();
    let user = (&raw mut log).cast::<c_void>();
    let world = run_game(new_game(), 1, |ctx| unsafe {
        let wipe = ponko_screen_wipe(9, 0.2);
        let refused = |wipe: *const PonkoScreenWipe, work: PonkoSystemFn| {
            assert_eq!(
                ponko_ctx_wipe(ctx, wipe, work, user, Some(free_log)),
                PONKO_INVALID_ARGUMENT
            );
        };
        refused(&wipe, Some(work));
        assert!(last_error().contains("9 is no PONKO_WIPE_* shape"), "{}", last_error());
        refused(null(), Some(work));
        refused(&ponko_screen_wipe(PONKO_WIPE_FADE, 0.2), None);
        assert_eq!(ponko_ctx_wipe_covers(ctx, null_mut()), PONKO_INVALID_ARGUMENT);
        assert!(!covers(ctx));
    });
    // SAFETY: the world the run returned, freed once.
    unsafe { ponko_world_free(world) };
    assert_eq!((log.freed, log.ran.len()), (0, 0));
}
