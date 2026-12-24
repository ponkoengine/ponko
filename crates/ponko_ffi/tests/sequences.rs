//! Sequences from C: the game's code in them, and who frees its data.
#[path = "common/mod.rs"]
mod common;
use common::{last_error, new_game, run_game};
use ponko_ffi::*;
use std::ffi::{CStr, c_void};

use PonkoStatus::*;

/// What the steps get: a box the engine owns, which writes to the test's log.
struct Steps {
    log: *mut Log,
    asked: u32,
}
#[derive(Default)]
struct Log {
    /// The step's number and the tick it ran on.
    ran: Vec<(u32, u64)>,
    freed: u32,
}

unsafe extern "C" fn step(ctx: *mut PonkoCtx, step: u32, user: *mut c_void) -> bool {
    unsafe {
        let steps = &mut *user.cast::<Steps>();
        if step == 7 {
            // A condition: true when it is asked for the third time.
            steps.asked += 1;
            return steps.asked == 3;
        }
        (*steps.log).ran.push((step, ponko_ctx_sim_tick(ctx)));
        false
    }
}

unsafe extern "C" fn free_steps(user: *mut c_void) {
    unsafe {
        let steps = Box::from_raw(user.cast::<Steps>());
        (*steps.log).freed += 1;
    }
}

unsafe fn start(ctx: *mut PonkoCtx, name: &CStr, json: &CStr, log: *mut Log) {
    let steps = Box::into_raw(Box::new(Steps { log, asked: 0 }));
    let status = unsafe {
        ponko_ctx_play_sequence(
            ctx,
            name.as_ptr(),
            json.as_ptr(),
            Some(step),
            steps.cast(),
            Some(free_steps),
        )
    };
    assert_eq!(status, PONKO_OK, "{}", last_error());
}

unsafe fn plays(ctx: *mut PonkoCtx, name: &CStr) -> bool {
    let mut plays = false;
    assert_eq!(
        unsafe { ponko_ctx_is_sequence_playing(ctx, name.as_ptr(), &mut plays) },
        PONKO_OK
    );
    plays
}

#[test]
fn steps_in_c_run_in_order_and_their_data_is_freed_once() {
    let mut log = Log::default();
    let to = &raw mut log;
    unsafe {
        let world = run_game(new_game(), 30, |ctx| {
            start(ctx, c"intro", cr#"[{"host": 1}, {"until_host": 7}, {"host": 2}]"#, to);
            assert!(plays(ctx, c"intro"));
            assert!(!plays(ctx, c"outro"));
        });
        assert_eq!(log.freed, 1, "freed when it was over");
        ponko_world_free(world);
    }
    let steps: Vec<u32> = log.ran.iter().map(|&(step, _)| step).collect();
    assert_eq!(steps, [1, 2]);
    assert!(log.ran[1].1 >= log.ran[0].1 + 2, "{:?}", log.ran);
    assert_eq!(log.freed, 1);
}

#[test]
fn a_sequence_is_skipped_stopped_and_freed_with_the_game() {
    let mut logs = [Log::default(), Log::default(), Log::default()];
    let [skipped, stopped, left] = &mut logs;
    let (skipped, stopped, left) = (&raw mut *skipped, &raw mut *stopped, &raw mut *left);
    let long = cr#"[{"wait": 60}, {"host": 1}]"#;
    unsafe {
        let world = run_game(new_game(), 5, |ctx| {
            for (name, log) in [(c"skipped", skipped), (c"stopped", stopped), (c"left", left)] {
                start(ctx, name, long, log);
            }
            let control = |name: &CStr, how: PonkoSequenceControl| {
                assert_eq!(ponko_ctx_control_sequence(ctx, name.as_ptr(), how as u32), PONKO_OK);
            };
            control(c"left", PonkoSequenceControl::PONKO_SEQUENCE_PAUSE);
            control(c"left", PonkoSequenceControl::PONKO_SEQUENCE_RESUME);
            control(c"skipped", PonkoSequenceControl::PONKO_SEQUENCE_SKIP);
            control(c"stopped", PonkoSequenceControl::PONKO_SEQUENCE_STOP);
            assert_eq!(
                ponko_ctx_control_sequence(ctx, c"left".as_ptr(), 4),
                PONKO_INVALID_ARGUMENT
            );
        });
        ponko_world_free(world);
    }
    assert_eq!(logs.each_ref().map(|log| log.ran.len()), [1, 0, 0]);
    assert_eq!(logs.each_ref().map(|log| log.freed), [1, 1, 1]);
}

#[test]
fn a_bad_sequence_leaves_the_data_with_the_caller() {
    let mut log = Log::default();
    let to = &raw mut log;
    let world = run_game(new_game(), 1, |ctx| unsafe {
        let steps = Box::into_raw(Box::new(Steps { log: to, asked: 0 })).cast();
        for json in [c"not json", cr#"[{"dance": 1}]"#] {
            let status =
                ponko_ctx_play_sequence(ctx, c"bad".as_ptr(), json.as_ptr(), Some(step), steps, Some(free_steps));
            assert_eq!(status, PONKO_INVALID_ARGUMENT);
            assert!(last_error().contains("not a sequence"), "{}", last_error());
        }
        assert_eq!((*to).freed, 0);
        free_steps(steps);
        // Without a function there is nothing to keep the data for.
        let steps = Box::into_raw(Box::new(Steps { log: to, asked: 0 })).cast();
        let status = ponko_ctx_play_sequence(ctx, c"plain".as_ptr(), c"[]".as_ptr(), None, steps, Some(free_steps));
        assert_eq!(status, PONKO_OK);
        assert_eq!((*to).freed, 2);
    });
    // SAFETY: the world the run returned, freed once.
    unsafe { ponko_world_free(world) };
}
