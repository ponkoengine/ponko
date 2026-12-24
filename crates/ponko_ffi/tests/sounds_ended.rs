//! Whether a sound still plays and the sounds that ended, from C, in a plain
//! headless run: every sound plays for its length in silence.
use ponko_ffi::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use PonkoSoundState::*;
use PonkoStatus::*;

const OK: PonkoStatus = PONKO_OK;
const BAD: PonkoStatus = PONKO_INVALID_ARGUMENT;

#[derive(Default)]
struct Run {
    ticks: u32,
    /// Stopped at the first tick, and left to end.
    playing: [PonkoPlaying; 2],
    /// Its handle's id, whether it was cut off, and the tick it was told.
    ended: Vec<(u64, bool, u32)>,
}

unsafe fn state(ctx: *mut PonkoCtx, playing: PonkoPlaying) -> PonkoSoundState {
    let mut state = PONKO_SOUND_WAITING;
    assert_eq!(unsafe { ponko_ctx_sound_state(ctx, playing, &mut state) }, OK);
    state
}

unsafe extern "C" fn tick(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let run = &mut *user.cast::<Run>();
        run.ticks += 1;
        let (mut ended, mut count) = (null(), 0);
        assert_eq!(ponko_ctx_sounds_ended(ctx, &mut ended, &mut count), OK);
        for i in 0..count {
            let e: PonkoSoundEnded = *ended.add(i);
            assert_eq!(state(ctx, e.playing), PONKO_SOUND_ENDED);
            run.ended.push((e.playing.id, e.stopped, run.ticks));
        }
        if run.ticks == 1 {
            let samples = [0.0f32; 100];
            for playing in &mut run.playing {
                let mut sound = PonkoSound { id: 0, seconds: 0.0 };
                assert_eq!(ponko_ctx_create_sound(ctx, 1000, samples.as_ptr(), 100, &mut sound), OK);
                assert_eq!(ponko_ctx_play_sound(ctx, sound, null(), playing), OK);
                assert_eq!(state(ctx, *playing), PONKO_SOUND_PLAYING);
            }
            assert_eq!(ponko_ctx_stop_sound(ctx, run.playing[0]), OK);
            assert_eq!(ponko_ctx_sound_state(ctx, run.playing[0], null_mut()), BAD);
            assert_eq!(ponko_ctx_sounds_ended(ctx, null_mut(), &mut count), BAD);
        }
    }
}

#[test]
fn a_system_reads_which_sounds_ended_and_which_were_stopped() {
    let mut run = Run::default();
    unsafe {
        let g = ponko_game_new(c"sounds".as_ptr(), 1, 1);
        assert_eq!(
            ponko_game_sim_system(g, c"tick".as_ptr(), 1, Some(tick), (&raw mut run).cast()),
            OK
        );
        let mut world = null_mut();
        assert_eq!(ponko_game_run_headless(g, 20, None, null_mut(), &mut world), OK);
        ponko_world_free(world);
    }
    let [cut, whole] = run.playing.map(|p| p.id);
    assert_eq!(run.ended.len(), 2, "{:?}", run.ended);
    assert_eq!(run.ended[0].0, cut);
    assert!(run.ended[0].1, "stopped");
    assert_eq!((run.ended[1].0, run.ended[1].1), (whole, false), "played to its end");
    // 0.1 s at 60 ticks a second.
    assert!((6..=9).contains(&run.ended[1].2), "{:?}", run.ended);
}
