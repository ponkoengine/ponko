//! How much time frames took between ticks: a rollback runs ticks again, but
//! no frames, and what frames play (animations, particles) has to end up as
//! far as it was.

use std::collections::VecDeque;

/// The frames' time so far, and as each of the last ticks began.
#[derive(Debug, Default)]
pub(crate) struct FrameTimes {
    /// Seconds. f64: the small differences are what counts.
    total: f64,
    at_tick: VecDeque<(u64, f64)>,
}

impl FrameTimes {
    /// A frame of `dt` seconds.
    pub(crate) fn frame(&mut self, dt: f32) {
        self.total += f64::from(dt);
    }

    /// Tick `tick` is about to run for the first time; the `keep` before it
    /// may run again.
    pub(crate) fn tick(&mut self, tick: u64, keep: u32) {
        // A session that waited tries the same tick again; one that started
        // after a load may be anywhere.
        while self.at_tick.back().is_some_and(|&(last, _)| last >= tick) {
            self.at_tick.pop_back();
        }
        while self.at_tick.len() > keep as usize {
            self.at_tick.pop_front();
        }
        self.at_tick.push_back((tick, self.total));
    }

    /// The frames' seconds between tick `tick` and the one after it, 0 if
    /// they aren't known.
    pub(crate) fn after(&self, tick: u64) -> f32 {
        let at = |tick| {
            let i = self.at_tick.binary_search_by_key(&tick, |&(t, _)| t).ok()?;
            Some(self.at_tick[i].1)
        };
        match (at(tick), at(tick + 1)) {
            (Some(from), Some(to)) => (to - from) as f32,
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_between_two_ticks_is_that_of_their_frames() {
        let mut times = FrameTimes::default();
        times.tick(10, 4);
        times.frame(0.25);
        times.frame(0.5);
        // Two ticks in one frame, and one that had to wait for a frame.
        times.tick(11, 4);
        times.tick(12, 4);
        times.frame(1.0);
        times.tick(13, 4);
        times.frame(2.0);
        times.tick(13, 4);
        assert_eq!([10, 11, 12, 13].map(|t| times.after(t)), [0.75, 0.0, 3.0, 0.0]);
        for t in 14..30 {
            times.tick(t, 4);
        }
        assert_eq!(times.at_tick.len(), 5, "only what may run again");
        assert_eq!(times.after(10), 0.0);
    }
}
