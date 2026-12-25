//! Threads that help with a parallel loop which was started outside a thread
//! pool, as the game's own thread does.
//!
//! Rayon runs such a loop on its pool while the thread that asks for it
//! sleeps: a loop takes at least as long as waking that pool, and as long as
//! the pool's threads are busy with something else, an asset being decoded
//! for instance. Here the caller works on the loop from the start, the
//! helpers join in as they wake up, and the caller waits only for those that
//! are in the middle of a piece. So a short loop is about as fast as without
//! threads at worst, and heavy loops over a few hundred rows are worth
//! sharing out.
//!
//! On a machine that is busy with other programs a helper can lose its core in
//! the middle of a piece, and the caller waits for it, 10 ms and more. A loop
//! that waited like that makes the shorter loops of the next moments stay on
//! their own thread ([`strained`]).
//!
//! One loop at a time: another one that starts meanwhile (within a piece of
//! the first, or on another thread) runs on rayon.

use std::any::Any;
use std::cell::UnsafeCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::Thread;
use std::time::{Duration, Instant};

/// How often a helper looks for the next loop before it sleeps: loops come in
/// a row within a frame, and waking a thread takes longer than most of them.
const LOOKS: u32 = if cfg!(miri) { 4 } else { 200 };

/// A caller that waits longer than this for the last piece, and four times as
/// long as its own took, has met a busy machine.
const STALL: Duration = Duration::from_millis(1);
/// How long shorter loops stay on one thread after a second stall within as
/// long: twice as long each time, as long as stalls keep coming. One alone is
/// nothing.
const REST: [Duration; 2] = [Duration::from_millis(250), Duration::from_secs(8)];

type Piece = dyn Fn(usize) + Sync;

/// Until when the machine counts as busy, and how long it did the last time:
/// not at all after a first stall.
static STRAIN: Mutex<Option<(Instant, Duration)>> = Mutex::new(None);
/// Whether there is something in `STRAIN`.
static STRAINED: AtomicBool = AtomicBool::new(false);

/// Whether a loop had to wait for a thread without a core just now, so that
/// one of a few milliseconds is better off alone.
pub(crate) fn strained() -> bool {
    if !STRAINED.load(Relaxed) {
        return false;
    }
    let strain = *STRAIN.lock().unwrap_or_else(PoisonError::into_inner);
    strain.is_some_and(|(until, _)| Instant::now() < until)
}

fn note_stall() {
    let mut strain = STRAIN.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let rest = match *strain {
        Some((until, rest)) if now < until + rest.max(REST[0]) => (rest * 2).clamp(REST[0], REST[1]),
        _ => Duration::ZERO,
    };
    *strain = Some((now + rest, rest));
    STRAINED.store(true, Relaxed);
}

struct Crew {
    /// A caller has the crew.
    taken: AtomicBool,
    /// Which loop it is, from 1; one that is `open` can be joined.
    turn: AtomicU32,
    open: AtomicBool,
    /// How many helpers are looking at the loop.
    inside: AtomicUsize,
    /// The next piece, and how many there are.
    next: AtomicUsize,
    pieces: AtomicUsize,
    /// How many helpers the loop is for.
    wanted: AtomicUsize,
    /// The loop, for whoever came in while it is open.
    piece: UnsafeCell<Option<*const Piece>>,
    /// What a helper's piece panicked with.
    panic: Mutex<Option<Box<dyn Any + Send>>>,
    helpers: OnceLock<Vec<Thread>>,
}

// SAFETY: `piece` is the only field that isn't `Sync`. The caller that has
// the crew writes it while the loop is closed and nobody is inside; a helper
// reads it only between coming in and going out, once it has seen the loop
// open (see `join_in`). What it points to is `Sync`.
unsafe impl Sync for Crew {}

static CREW: Crew = Crew {
    taken: AtomicBool::new(false),
    turn: AtomicU32::new(0),
    open: AtomicBool::new(false),
    inside: AtomicUsize::new(0),
    next: AtomicUsize::new(0),
    pieces: AtomicUsize::new(0),
    wanted: AtomicUsize::new(0),
    piece: UnsafeCell::new(None),
    panic: Mutex::new(None),
    helpers: OnceLock::new(),
};

/// Runs `piece(0..pieces)`, each once, on this thread and on up to `threads -
/// 1` others, and returns once all are done. `false`, with nothing run, if
/// the crew has another loop.
///
/// # Panics
/// With what a piece panicked with, once no other thread is in one. Pieces
/// that nobody had begun are left out.
pub(crate) fn run(threads: usize, pieces: usize, piece: &(dyn Fn(usize) + Sync)) -> bool {
    let crew = &CREW;
    if crew.taken.swap(true, SeqCst) {
        return false;
    }
    let helpers = crew.helpers.get_or_init(|| hire(threads.saturating_sub(1)));
    // SAFETY: only the lifetime changes. Nobody uses the pointer after the
    // loop is closed and empty, which this function waits for below.
    let shared = unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const Piece>(piece) };
    // SAFETY: the crew is this caller's (`taken`), the last one left it
    // closed and empty, and a helper that comes in now sees it closed.
    unsafe { *crew.piece.get() = Some(shared) };
    crew.next.store(0, Relaxed);
    crew.pieces.store(pieces, Relaxed);
    let wanted = helpers
        .len()
        .min(threads.saturating_sub(1))
        .min(pieces.saturating_sub(1));
    crew.wanted.store(wanted, Relaxed);
    crew.turn.fetch_add(1, Relaxed);
    crew.open.store(true, SeqCst);
    wake(helpers, wanted, 0);

    let start = Instant::now();
    let own = catch_unwind(AssertUnwindSafe(|| take_pieces(crew, piece)));
    if own.is_err() {
        crew.next.store(pieces, Relaxed);
    }
    crew.open.store(false, SeqCst);
    let mut looks = 0u32;
    let mut waits = None;
    while crew.inside.load(SeqCst) != 0 {
        looks += 1;
        if looks < 200 {
            std::hint::spin_loop();
        } else {
            waits.get_or_insert_with(Instant::now);
            std::thread::yield_now();
        }
    }
    if let Some(waits) = waits {
        let waited = waits.elapsed();
        // On average: how long one of this thread's pieces took.
        let own = own.as_ref().map_or(0, |&own| own);
        let piece = (waits - start) / own.max(1) as u32;
        if waited > STALL && waited > piece * 4 {
            note_stall();
        }
    }
    let theirs = crew.panic.lock().unwrap_or_else(PoisonError::into_inner).take();
    crew.taken.store(false, SeqCst);
    if let Err(panic) = own {
        resume_unwind(panic);
    }
    if let Some(panic) = theirs {
        resume_unwind(panic);
    }
    true
}

/// Works on the loop until no piece is left. Returns how many it did.
fn take_pieces(crew: &Crew, piece: &(dyn Fn(usize) + Sync)) -> usize {
    let pieces = crew.pieces.load(Relaxed);
    let mut done = 0;
    loop {
        let at = crew.next.fetch_add(1, Relaxed);
        if at >= pieces {
            return done;
        }
        piece(at);
        done += 1;
    }
}

/// Helper `i` wakes the two after it, `2 i + 1` and `2 i + 2`, so that no
/// thread has to wake them all; the caller is `i` 0, its first helper 1.
fn wake(helpers: &[Thread], wanted: usize, i: usize) {
    for next in [2 * i + 1, 2 * i + 2] {
        if next <= wanted {
            helpers[next - 1].unpark();
        }
    }
}

fn hire(count: usize) -> Vec<Thread> {
    let hire = |i: usize| {
        let builder = std::thread::Builder::new().name(format!("ponko-loop-{i}"));
        // Without the threads the caller does the work.
        Some(builder.spawn(move || help(i)).ok()?.thread().clone())
    };
    (1..=count).map_while(hire).collect()
}

/// What helper `i` does all its life.
fn help(i: usize) {
    let crew = &CREW;
    let mut seen = 0;
    let mut looks = 0;
    loop {
        let turn = crew.turn.load(Relaxed);
        if turn == seen || !crew.open.load(SeqCst) {
            looks += 1;
            if looks < LOOKS {
                std::hint::spin_loop();
            } else {
                // An `unpark` that came before this ends it at once.
                std::thread::park();
                looks = 0;
            }
            continue;
        }
        (seen, looks) = (turn, 0);
        let wanted = crew.wanted.load(Relaxed);
        if i > wanted {
            continue;
        }
        if let Some(helpers) = crew.helpers.get() {
            wake(helpers, wanted, i);
        }
        join_in(crew);
    }
}

fn join_in(crew: &Crew) {
    crew.inside.fetch_add(1, SeqCst);
    // In this order, all `SeqCst`: either this sees the loop closed, or the
    // caller, which closes it and then looks who is inside, sees this helper.
    if crew.open.load(SeqCst) {
        // SAFETY: the loop is open, and its caller doesn't leave before this
        // helper has gone out.
        let piece = unsafe { (*crew.piece.get()).map(|piece| &*piece) };
        if let Some(piece) = piece
            && let Err(panic) = catch_unwind(AssertUnwindSafe(|| take_pieces(crew, piece)))
        {
            crew.next.store(usize::MAX / 2, Relaxed);
            let mut first = crew.panic.lock().unwrap_or_else(PoisonError::into_inner);
            first.get_or_insert(panic);
        }
    }
    crew.inside.fetch_sub(1, SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Other tests of this program may have the crew: until it is free.
    fn run_all(pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        while !run(4, pieces, piece) {
            std::thread::yield_now();
        }
    }

    #[test]
    fn every_piece_runs_once_also_from_two_threads_at_a_time() {
        let turns = if cfg!(miri) { 5 } else { 2_000 };
        let work = move || {
            for turn in 0..turns {
                let done: Vec<AtomicUsize> = (0..1 + turn % 40).map(|_| AtomicUsize::new(0)).collect();
                run_all(done.len(), &|i| {
                    done[i].fetch_add(1, Relaxed);
                });
                assert!(done.iter().all(|n| n.load(Relaxed) == 1));
            }
            run_all(0, &|_| panic!("there is no piece"));
        };
        let other = std::thread::spawn(work);
        work();
        other.join().unwrap();
    }

    #[test]
    fn a_loop_within_a_piece_is_told_that_the_crew_is_busy() {
        let refused = AtomicUsize::new(0);
        run_all(8, &|_| {
            refused.fetch_add(usize::from(!run(4, 2, &|_| {})), Relaxed);
        });
        assert_eq!(refused.load(Relaxed), 8);
    }

    #[test]
    fn a_panic_comes_out_once_nobody_is_in_the_loop() {
        for at in [0, 1, 7] {
            let kept = Arc::new(());
            let held = kept.clone();
            let loops = catch_unwind(AssertUnwindSafe(|| {
                run_all(8, &|i| {
                    let _held = held.clone();
                    std::thread::yield_now();
                    assert!(i != at, "piece {i}");
                });
            }));
            let panic = loops.expect_err("it panicked");
            assert_eq!(panic.downcast_ref::<String>().unwrap(), &format!("piece {at}"));
            assert_eq!(Arc::strong_count(&kept), 2, "no piece runs any more");
        }
        let sum = AtomicUsize::new(0);
        run_all(8, &|i| {
            sum.fetch_add(i, Relaxed);
        });
        assert_eq!(sum.load(Relaxed), 28, "and the next loop is whole");
    }
}
