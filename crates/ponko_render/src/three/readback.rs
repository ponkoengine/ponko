//! Reading compute results back on the CPU: a [`GpuBuffer`] range or a
//! [`RenderTarget`] rectangle, asked for on one frame and answered on a
//! later one (`Graphics::read_gpu_buffer`, `Graphics::read_render_target`,
//! `Graphics::readback`).
//!
//! The engine side lives here: each read's slot, its state and its values,
//! reused once the game has read them. The renderer copies the data into a
//! staging buffer after the frame's passes and maps it
//! (`render/readback.rs`); `Graphics::collect_readbacks` picks up what
//! arrived at the start of each frame.

use crate::error::ErrorKind;
use glam::Vec4;
use ponko_base::slots::{INDEX_MASK, SlotIds};

/// A read of GPU memory back to the CPU that is under way: made by
/// `Graphics::read_gpu_buffer` or `Graphics::read_render_target`, and
/// answered by `Graphics::readback` on a later frame. A plain id, cheap
/// to copy and keep in a resource or a component.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let totals = ctx.gfx.create_gpu_buffer(4, &[]);
///     let pending: ponko::render::Readback = ctx.gfx.read_gpu_buffer(totals, 0..4);
///     // Never answered on the frame it was asked for.
///     assert!(ctx.gfx.readback(pending).is_none());
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)] // shared with C/C++ (`PonkoReadback`)
pub struct Readback {
    #[doc(hidden)]
    pub id: u32,
}

/// Where a read stands.
#[derive(Debug)]
#[doc(hidden)]
pub enum State {
    /// Waiting for the GPU.
    Pending,
    /// Arrived: the values are in the slot.
    Done,
    /// Can't be answered: what went wrong.
    Failed(ErrorKind, &'static str),
}

/// One read: its state, the frame it was asked for, the frame the game
/// first got its answer (it is reused after that frame), and its values.
#[derive(Debug)]
#[doc(hidden)]
pub struct Slot {
    #[doc(hidden)]
    pub state: State,
    #[doc(hidden)]
    pub asked: u64,
    #[doc(hidden)]
    pub answered: Option<u64>,
    /// Kept between reads, so a slot used again doesn't allocate.
    #[doc(hidden)]
    pub values: Vec<Vec4>,
    live: bool,
}

/// More finished reads than this, none of them read yet, is a game that
/// asks and never collects: the engine says so once per run (never drops
/// them; there is no way to free a read but to read it).
pub(crate) const UNCOLLECTED_LIMIT: usize = 64;

/// Every read of the game, by slot (see [`Readback`]).
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct Readbacks {
    #[doc(hidden)]
    pub slots: Vec<Slot>,
    ids: SlotIds,
    /// The uncollected-results warning was given (once per run).
    warned: bool,
}

/// Why a read can't be answered where no GPU runs.
const NO_GPU: &str = "no GPU reads anything back here: a headless run or a build without the `window` feature runs no compute passes; \
                      test GPU results with a windowed or offscreen run";

impl Readbacks {
    /// A new read asked for on `frame`.
    #[doc(hidden)]
    pub fn start(&mut self, frame: u64) -> Readback {
        let id = self.ids.make(self.slots.len(), "readback");
        let slot = (id & INDEX_MASK) as usize;
        if slot == self.slots.len() {
            self.slots.push(Slot {
                state: State::Pending,
                asked: frame,
                answered: None,
                values: Vec::new(),
                live: true,
            });
        }
        let s = &mut self.slots[slot];
        s.state = State::Pending;
        s.asked = frame;
        s.answered = None;
        s.values.clear();
        s.live = true;
        Readback { id }
    }

    #[doc(hidden)]
    pub fn slot_mut(&mut self, read: Readback) -> Option<&mut Slot> {
        let slot = self.ids.slot(read.id)?;
        self.slots.get_mut(slot).filter(|s| s.live)
    }

    /// The renderer's answer to read `id` (its whole id, as the renderer
    /// was given it): ignored when the read was given up meanwhile.
    #[doc(hidden)]
    pub fn arrive(&mut self, id: u32, values: Result<&[Vec4], (ErrorKind, &'static str)>) {
        let Some(slot) = self.slot_mut(Readback { id }) else {
            return;
        };
        if !matches!(slot.state, State::Pending) {
            return;
        }
        match values {
            Ok(values) => {
                slot.values.clear();
                slot.values.extend_from_slice(values);
                slot.state = State::Done;
            }
            Err((kind, why)) => slot.state = State::Failed(kind, why),
        }
    }

    /// Start of frame `frame`: reads answered on an earlier frame are
    /// reused from now on, and with no GPU (`gpu: false`), every read
    /// still waiting fails.
    #[doc(hidden)]
    pub fn settle(&mut self, frame: u64, gpu: bool) {
        let mut uncollected = 0;
        for (slot, s) in self.slots.iter_mut().enumerate() {
            if !s.live {
                continue;
            }
            if s.answered.is_some_and(|f| f < frame) {
                s.live = false;
                let id = self.ids.id_in(slot);
                self.ids.release(id);
                continue;
            }
            if !gpu && matches!(s.state, State::Pending) {
                s.state = State::Failed(ErrorKind::Unsupported, NO_GPU);
            }
            if s.answered.is_none() && !matches!(s.state, State::Pending) {
                uncollected += 1;
            }
        }
        if uncollected > UNCOLLECTED_LIMIT && !self.warned {
            self.warned = true;
            Self::warn_uncollected(uncollected);
        }
    }

    /// Says (once per run) that `waiting` finished reads wait for the game.
    fn warn_uncollected(waiting: usize) {
        let message = format!(
            "ponko: {waiting} readback results are waiting to be collected (more than {UNCOLLECTED_LIMIT}): \
             the game asks for GPU data and never reads it, so they pile up in memory and nothing frees them. \
             Read each result with `ctx.gfx.readback(read)`, which also frees it, or stop asking for \
             results you don't read"
        );
        ponko_base::messages::say_plain(ponko_base::messages::Level::Warn, None, &message);
    }

    /// How many reads are live (asked for and not reused yet).
    #[cfg(any(test, feature = "test-support"))]
    fn live(&self) -> usize {
        self.slots.iter().filter(|s| s.live).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_are_answered_once_and_their_slots_reused() {
        let mut r = Readbacks::default();
        let a = r.start(1);
        r.arrive(a.id, Ok(&[Vec4::X]));
        assert!(matches!(r.slot_mut(a).unwrap().state, State::Done));
        // Answered on frame 2: kept for frame 2, reused from frame 3.
        r.slot_mut(a).unwrap().answered = Some(2);
        r.settle(2, true);
        assert_eq!(r.live(), 1);
        r.settle(3, true);
        assert_eq!(r.live(), 0);
        let b = r.start(3);
        assert_eq!(b.id & INDEX_MASK, a.id & INDEX_MASK, "the slot is reused");
        assert_ne!(a, b, "under a new id");
        assert!(r.slot_mut(a).is_none());
        // An answer for the old id doesn't land in the new read.
        r.arrive(a.id, Ok(&[Vec4::Y]));
        assert!(matches!(r.slot_mut(b).unwrap().state, State::Pending));
    }

    #[test]
    fn more_than_the_limit_of_uncollected_results_warns_once() {
        let mut r = Readbacks::default();
        let reads: Vec<_> = (0..UNCOLLECTED_LIMIT).map(|_| r.start(1)).collect();
        for read in &reads {
            r.arrive(read.id, Ok(&[Vec4::X]));
        }
        r.settle(2, true);
        assert!(!r.warned, "exactly the limit is fine");
        // Reads still waiting for the GPU don't count: they aren't results yet.
        let pending = r.start(2);
        r.settle(3, true);
        assert!(!r.warned);
        let one_more = r.start(2);
        r.arrive(one_more.id, Ok(&[Vec4::Y]));
        r.settle(3, true);
        assert!(r.warned, "one over the limit warns");
        // Nothing is dropped: every result is still there to be read.
        assert_eq!(r.live(), UNCOLLECTED_LIMIT + 2);
        assert!(matches!(r.slot_mut(reads[0]).unwrap().state, State::Done));
        assert!(matches!(r.slot_mut(pending).unwrap().state, State::Pending));
    }

    #[test]
    fn results_that_are_read_never_count_as_uncollected() {
        let mut r = Readbacks::default();
        // A game that asks every frame and reads each answer: never warns.
        for frame in 1..=200u64 {
            let read = r.start(frame);
            r.arrive(read.id, Ok(&[Vec4::X]));
            r.slot_mut(read).unwrap().answered = Some(frame + 1);
            r.settle(frame + 1, true);
        }
        assert!(!r.warned);
        assert!(r.live() <= 2, "slots are reused: {} live", r.live());
    }

    #[test]
    fn without_a_gpu_waiting_reads_fail() {
        let mut r = Readbacks::default();
        let a = r.start(1);
        r.settle(1, true);
        assert!(matches!(r.slot_mut(a).unwrap().state, State::Pending));
        r.settle(2, false);
        assert!(matches!(
            r.slot_mut(a).unwrap().state,
            State::Failed(ErrorKind::Unsupported, _)
        ));
    }
}
