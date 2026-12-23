//! How good the connection to each peer is, measured by the heartbeats every
//! transport of [`NetMessages`](super::NetMessages) carries.

use std::time::Duration;

/// How good the connection to a peer is
/// ([`NetMessages::quality`](super::NetMessages::quality)), over the last
/// seconds.
///
/// ```
/// use ponko::net::{LinkQuality, NetMessages, PeerId};
/// use std::time::Duration;
///
/// let line = LinkQuality::new().delay(Duration::from_millis(50));
/// let mut nets = NetMessages::loopback_link(2, line);
/// for _ in 0..200 {
///     nets.iter_mut().for_each(|n| n.poll_elapsed(Duration::from_millis(10)).unwrap());
/// }
/// let quality = nets[1].quality(PeerId::HOST).unwrap();
/// assert!(quality.round_trip >= Duration::from_millis(100), "50 ms each way");
/// assert_eq!(quality.loss, 0.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PeerQuality {
    /// From here to the peer and back: what a scoreboard shows as ping. It
    /// includes what a player feels too, the wait for the next poll (frame)
    /// at either end.
    pub round_trip: Duration,
    /// How much the round trip changes from one packet to the next, on
    /// average.
    pub jitter: Duration,
    /// The share of the peer's packets that got lost on their way here, 0 to
    /// 1. What gets lost the other way, the peer knows. Always 0 where the
    /// transport delivers everything (a browser's WebSocket).
    pub loss: f32,
}

/// The bytes of a heartbeat.
pub(super) const HEARTBEAT_BYTES: usize = 16;
/// The time a heartbeat gives back when there is none yet.
const NOTHING: u32 = u32::MAX;
/// How much a heartbeat's share of the loss is forgotten with each that
/// follows, ten a second: about two seconds count.
const KEEP: f32 = 0.95;

/// The peer's last heartbeat.
#[derive(Clone, Copy)]
struct Theirs {
    /// Their clock.
    time: u32,
    /// Ours when it came.
    at: Duration,
    /// Datagrams they had sent, and of those we had received.
    sent: u32,
    received: u32,
}

/// Measures one link.
#[derive(Default)]
pub(super) struct Meter {
    pub(super) sent: u32,
    pub(super) received: u32,
    theirs: Option<Theirs>,
    /// Seconds: smoothed, its change, and the last one alone.
    round_trip: Option<(f32, f32, f32)>,
    expected: f32,
    arrived: f32,
}

fn micros(t: Duration) -> u32 {
    t.as_micros() as u32
}

impl Meter {
    /// The heartbeat to send at `now`, counted by the caller afterwards.
    pub(super) fn heartbeat(&self, now: Duration) -> [u8; HEARTBEAT_BYTES] {
        let (echo, held) = self.theirs.map_or((0, NOTHING), |t| {
            (t.time, micros(now.saturating_sub(t.at)).min(NOTHING - 1))
        });
        let mut out = [0; HEARTBEAT_BYTES];
        for (to, n) in out
            .chunks_exact_mut(4)
            .zip([micros(now), echo, held, self.sent.wrapping_add(1)])
        {
            to.copy_from_slice(&n.to_le_bytes());
        }
        out
    }

    /// A heartbeat came, which is counted in `received` already.
    pub(super) fn heard(&mut self, now: Duration, bytes: &[u8]) {
        let Some(bytes) = bytes.get(..HEARTBEAT_BYTES) else {
            return;
        };
        let mut numbers = [0; 4];
        for (n, from) in numbers.iter_mut().zip(bytes.chunks_exact(4)) {
            *n = from.try_into().map_or(0, u32::from_le_bytes);
        }
        let [time, echo, held, sent] = numbers;
        if let Some(last) = self.theirs {
            let new = sent.wrapping_sub(last.sent);
            if new == 0 || new > u32::MAX / 2 {
                return; // An older one that was overtaken.
            }
            self.expected = self.expected * KEEP + new as f32;
            self.arrived = self.arrived * KEEP + self.received.wrapping_sub(last.received) as f32;
        }
        self.theirs = Some(Theirs {
            time,
            at: now,
            sent,
            received: self.received,
        });
        if held != NOTHING {
            let there_and_back = micros(now).wrapping_sub(echo);
            let sample = there_and_back.saturating_sub(held) as f32 / 1e6;
            self.round_trip = Some(match self.round_trip {
                None => (sample, 0.0, sample),
                Some((mean, jitter, last)) => (
                    mean + (sample - mean) / 8.0,
                    jitter + ((sample - last).abs() - jitter) / 8.0,
                    sample,
                ),
            });
        }
    }

    pub(super) fn quality(&self) -> Option<PeerQuality> {
        let (round_trip, jitter, _) = self.round_trip?;
        let loss = if self.expected > 0.0 {
            (1.0 - self.arrived / self.expected).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(PeerQuality {
            round_trip: Duration::from_secs_f32(round_trip),
            jitter: Duration::from_secs_f32(jitter),
            loss,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two meters `delay` apart (each way), of whose packets every `nth` is
    /// lost on the way from `a` to `b`.
    fn talk(delay: Duration, nth: u32) -> (Meter, Meter) {
        // Clocks that began at other times, one about to wrap around.
        let (began_a, began_b) = (Duration::from_micros(u64::from(u32::MAX) - 900_000), Duration::ZERO);
        let (mut a, mut b) = (Meter::default(), Meter::default());
        let mut wires: [Vec<(Duration, [u8; 16])>; 2] = Default::default();
        let mut n = 0;
        for step in 0..400 {
            let now = Duration::from_millis(10 * step);
            for (at, bytes) in wires[0].extract_if(.., |(at, _)| *at <= now).collect::<Vec<_>>() {
                let _ = at;
                b.received += 1;
                b.heard(began_b + now, &bytes);
            }
            for (_, bytes) in wires[1].extract_if(.., |(at, _)| *at <= now).collect::<Vec<_>>() {
                a.received += 1;
                a.heard(began_a + now, &bytes);
            }
            if step % 10 == 0 {
                n += 1;
                let beat = a.heartbeat(began_a + now);
                a.sent += 1;
                if nth == 0 || n % nth != 0 {
                    wires[0].push((now + delay, beat));
                }
            }
            if step % 10 == 3 {
                let beat = b.heartbeat(began_b + now);
                b.sent += 1;
                wires[1].push((now + delay, beat));
            }
        }
        (a, b)
    }

    #[test]
    fn a_heartbeat_measures_the_line_and_not_the_wait_at_the_other_end() {
        let (a, b) = talk(Duration::from_millis(40), 0);
        for q in [a.quality().unwrap(), b.quality().unwrap()] {
            assert!((q.round_trip.as_secs_f32() - 0.08).abs() < 0.001, "{q:?}");
            assert!(q.jitter < Duration::from_millis(1), "{q:?}");
            assert_eq!(q.loss, 0.0);
        }
    }

    #[test]
    fn the_side_that_misses_packets_sees_the_loss() {
        let (a, b) = talk(Duration::from_millis(40), 4);
        assert_eq!(a.quality().unwrap().loss, 0.0);
        let loss = b.quality().unwrap().loss;
        assert!((0.15..0.35).contains(&loss), "{loss}");
    }

    #[test]
    fn a_short_heartbeat_says_nothing() {
        let mut meter = Meter::default();
        meter.heard(Duration::ZERO, &[1; 15]);
        assert!(meter.theirs.is_none() && meter.quality().is_none());
    }
}
