//! How fast the server sends to one client: as much as its connection
//! carries, at most the budget.
//!
//! A connection that gets more than it carries keeps the rest in a queue
//! (a router's, a WebSocket's), and everything in it arrives late: the
//! round trip grows. So the server looks at the round trips four times a
//! second, at the lowest of the newest. Once it is well above the lowest of the last seconds, the
//! acknowledged bytes say what the connection carries; the server sends half
//! of that until the queue is empty, then nearly all of it, and a little
//! more each time as long as nothing queues.

/// How long it measures before it decides, in seconds (a round trip, if
/// that is longer).
const INTERVAL: f64 = 0.25;
/// A round trip this much above the lowest is a queue: 0.1 s, or half of
/// the lowest if that is more.
const QUEUE: f64 = 0.1;
/// The lowest round trip is of the last 10 to 20 seconds: a player may
/// change from Wi-Fi to a phone's line.
const BASE_SECONDS: f64 = 10.0;
/// A round trip that stays high while this little is sent, for this long,
/// isn't a queue of ours: the way got longer.
const DRAIN_SECONDS: f64 = 5.0;
/// This share lost, beyond what the connection loses anyway, is a sign of
/// too much: some routers drop instead of queueing.
const HEAVY_LOSS: f64 = 0.25;
/// It looks at this many round trips: a single late packet is no queue.
const NEWEST: usize = 4;
/// Bytes a second a client gets on any connection: enough for its own
/// things.
const LEAST: f64 = 4096.0;

#[derive(Default)]
pub(super) struct Pace {
    /// Bytes a second now; 0 before the first tick.
    rate: f64,
    /// Seconds a tick of the server takes.
    tick: f64,
    /// What the connection carries, as far as known.
    capacity: f64,
    // Of the interval that runs.
    began: f64,
    /// Its last tick.
    last: f64,
    acked: f64,
    lost: f64,
    lowest: f64,
    /// The newest round trips, and how many there were.
    newest: [f64; NEWEST],
    count: usize,
    /// More would have gone than the rate allowed.
    short: bool,
    /// The lowest round trip, and the lowest since `renewed`.
    base: f64,
    next_base: f64,
    renewed: f64,
    /// Since when a queue is let drain.
    draining: Option<f64>,
    /// Losses until then are of before the rate changed.
    settled: f64,
    /// The share this connection loses at any rate.
    usual_loss: f64,
}

impl Pace {
    /// The client has a packet of `bytes`, `ticks` after it went.
    pub(super) fn acked(&mut self, bytes: usize, ticks: u64) {
        let round_trip = ticks as f64 * self.tick;
        self.acked += bytes as f64;
        self.lowest = self.lowest.min(round_trip);
        self.newest[self.count % NEWEST] = round_trip;
        self.count += 1;
    }

    /// A packet of `bytes` got lost.
    pub(super) fn lost(&mut self, bytes: usize) {
        self.lost += bytes as f64;
    }

    /// More would have gone this tick.
    pub(super) fn held_back(&mut self) {
        self.short = true;
    }

    /// Every tick, `hz` a second: bytes a second to send now, at most
    /// `budget`. `round_trip` in ticks; `overdue`: a packet's
    /// acknowledgement should have come long ago.
    pub(super) fn update(&mut self, tick: u64, hz: f64, budget: f64, round_trip: f32, overdue: bool) -> f64 {
        self.tick = 1.0 / hz;
        let now = tick as f64 * self.tick;
        let round_trip = f64::from(round_trip) * self.tick;
        if self.rate == 0.0 {
            // All of it within two seconds, if the line takes it.
            (self.rate, self.capacity) = (budget / 4.0, budget / 2.0);
            (self.base, self.next_base, self.renewed) = (f64::INFINITY, f64::INFINITY, now);
            self.last = now;
            self.start(now);
        }
        if now - self.last > 2.0 * INTERVAL {
            // It got nothing for a while: another level loaded.
            self.start(now);
        }
        self.last = now;
        self.rate = self.rate.min(budget);
        let took = now - self.began;
        if took >= round_trip.clamp(INTERVAL, 1.0) {
            self.decide(now, took, budget, round_trip, overdue);
            self.rate = self.rate.clamp(LEAST.min(budget), budget);
            self.start(now);
        }
        self.rate
    }

    fn start(&mut self, now: f64) {
        self.began = now;
        (self.acked, self.lost, self.count, self.short) = (0.0, 0.0, 0, false);
        self.lowest = f64::INFINITY;
    }

    fn decide(&mut self, now: f64, took: f64, budget: f64, round_trip: f64, overdue: bool) {
        if self.count == 0 {
            if overdue {
                self.rate /= 2.0;
            }
            return;
        }
        let seen = &self.newest[..self.count.min(NEWEST)];
        let now_takes = seen.iter().copied().fold(f64::INFINITY, f64::min);
        if now - self.renewed >= BASE_SECONDS {
            (self.base, self.next_base, self.renewed) = (self.next_base, f64::INFINITY, now);
        }
        self.base = self.base.min(self.lowest);
        self.next_base = self.next_base.min(self.lowest);
        let queue = now_takes - self.base;
        let too_much = QUEUE.max(self.base / 2.0);
        let delivered = (self.acked / took).max(LEAST);
        let loss = self.lost / (self.lost + self.acked).max(1.0);

        if let Some(since) = self.draining {
            let longer_way = now - since >= DRAIN_SECONDS;
            if longer_way {
                (self.base, self.next_base, self.renewed) = (now_takes, now_takes, now);
            }
            if longer_way || queue < too_much / 2.0 {
                self.draining = None;
                self.rate = self.capacity * 0.9;
            } else {
                self.rate = self.drain(queue);
            }
            return;
        }
        if queue > too_much {
            self.capacity = delivered.min(self.capacity);
            self.rate = self.drain(queue);
            self.draining = Some(now);
            return;
        }
        if now >= self.settled {
            if loss > self.usual_loss + HEAVY_LOSS {
                if self.settled > 0.0 && now - self.settled < 2.0 {
                    // Less didn't help: it loses that much anyway.
                    self.usual_loss = loss;
                } else {
                    self.capacity = delivered.max(budget / 8.0);
                    self.rate = self.capacity;
                    self.settled = now + round_trip + INTERVAL;
                    return;
                }
            } else {
                self.usual_loss = self.usual_loss.min(loss);
            }
        }
        if self.short {
            // Fast to where it was, then carefully beyond.
            let known = self.capacity * 0.9;
            self.rate = (self.rate * 1.15).max((self.rate * 1.5).min(known));
            self.capacity = self.capacity.max(self.rate.min(budget));
        }
    }

    /// What to send while `queue` seconds of it wait: the longer the queue,
    /// the less.
    fn drain(&self, queue: f64) -> f64 {
        self.capacity * (0.6 - queue).clamp(0.1, 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const HZ: f64 = 30.0;
    const BUDGET: f64 = 65_536.0;

    /// A line that carries some bytes a second and queues the rest.
    struct Line {
        pace: Pace,
        tick: u64,
        delay: f64,
        free_at: f64,
        flying: VecDeque<(f64, u64, usize)>,
        /// Every `lose`th packet is lost; 0: none.
        lose: u64,
    }

    impl Line {
        fn new(delay: f64) -> Self {
            Self {
                pace: Pace::default(),
                tick: 0,
                delay,
                free_at: 0.0,
                flying: VecDeque::new(),
                lose: 0,
            }
        }
        /// Seconds of sending all it may at `carries` bytes a second: the
        /// longest a packet took, and the bytes a second that arrived.
        fn run(&mut self, seconds: f64, carries: f64) -> (f64, f64) {
            let (mut worst, mut arrived) = (0.0f64, 0.0);
            for _ in 0..(seconds * HZ) as u64 {
                self.tick += 1;
                let now = self.tick as f64 / HZ;
                while let Some(&(due, sent, bytes)) = self.flying.front()
                    && due <= now
                {
                    self.flying.pop_front();
                    worst = worst.max((self.tick - sent) as f64 / HZ);
                    arrived += bytes as f64;
                    self.pace.acked(bytes, self.tick - sent);
                }
                let round_trip = (self.delay * 2.0 * HZ) as f32;
                let rate = self.pace.update(self.tick, HZ, BUDGET, round_trip, false);
                let bytes = (rate / HZ) as usize;
                self.pace.held_back();
                if self.lose != 0 && self.tick.is_multiple_of(self.lose) {
                    self.pace.lost(bytes);
                    continue;
                }
                self.free_at = self.free_at.max(now) + bytes as f64 / carries;
                self.flying
                    .push_back((self.free_at + 2.0 * self.delay, self.tick, bytes));
            }
            (worst, arrived / seconds)
        }
    }

    #[test]
    fn a_line_that_carries_the_budget_gets_it() {
        for delay in [0.01, 0.15] {
            let mut line = Line::new(delay);
            line.run(3.0, 1e6);
            let (_, arrived) = line.run(5.0, 1e6);
            assert!(arrived > BUDGET * 0.97, "{arrived}");
        }
    }

    #[test]
    fn a_slow_line_is_used_well_and_nothing_gets_old() {
        for (carries, delay) in [(30_000.0, 0.02), (30_000.0, 0.1), (10_000.0, 0.05)] {
            let mut line = Line::new(delay);
            let (first, _) = line.run(5.0, carries);
            assert!(first < 1.5, "{carries}: {first} s");
            let (worst, arrived) = line.run(30.0, carries);
            assert!(worst < 0.9, "{carries}: {worst} s");
            assert!(arrived > carries * 0.6, "{carries}: {arrived}");
        }
    }

    #[test]
    fn it_follows_a_line_that_gets_worse_and_better() {
        let mut line = Line::new(0.03);
        line.run(3.0, 1e6);
        line.run(3.0, 15_000.0);
        let (worst, _) = line.run(10.0, 15_000.0);
        assert!(worst < 0.8, "{worst} s");
        line.run(12.0, 1e6);
        let (_, arrived) = line.run(3.0, 1e6);
        assert!(arrived > BUDGET * 0.9, "{arrived}");
    }

    #[test]
    fn a_longer_way_is_not_a_queue_for_long() {
        let mut line = Line::new(0.03);
        line.run(3.0, 1e6);
        line.delay = 0.2;
        line.run(15.0, 1e6);
        let (_, arrived) = line.run(3.0, 1e6);
        assert!(arrived > BUDGET * 0.9, "{arrived}");
    }

    #[test]
    fn a_line_that_always_loses_a_third_still_gets_the_budget() {
        let mut line = Line::new(0.03);
        line.lose = 3;
        line.run(10.0, 1e6);
        let (_, arrived) = line.run(5.0, 1e6);
        assert!(arrived > BUDGET * 0.6, "{arrived}");
    }
}
