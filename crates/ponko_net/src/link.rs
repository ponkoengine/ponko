//! A bad connection on purpose: [`LinkQuality`] says how bad, and `Line`
//! holds the packets of one endpoint back, below everything that resends, so
//! the game meets what it would meet on a real line.

use std::net::SocketAddr;
use std::time::Duration;

/// How good a connection is: how late packets come and how many never do.
/// `ctx.net.simulate_link` plays a
/// running game over it, [`NetMessages::loopback_link`](crate::NetMessages::loopback_link)
/// connects endpoints of a test with it.
///
/// Everything counts one way, for each packet: with a delay of 50 ms an
/// answer takes 100 ms more than without.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::LinkQuality;
/// let hotel = LinkQuality::new().delay_ms(80.0).jitter_ms(30.0).loss(0.02);
/// assert_ne!(hotel, LinkQuality::MOBILE);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkQuality {
    delay: Duration,
    jitter: Duration,
    loss: f64,
    seed: u64,
}

impl LinkQuality {
    /// A cable, in the same country: 15 ms, up to 5 more, nothing lost.
    pub const GOOD: Self = Self::of(15, 5, 0.0);
    /// Wi-Fi in a full flat: 20 ms, up to 20 more, 1 packet in 200 lost.
    pub const WIFI: Self = Self::of(20, 20, 0.005);
    /// A phone: 50 ms, up to 30 more, 1 packet in 50 lost.
    pub const MOBILE: Self = Self::of(50, 30, 0.02);
    /// The other end of the world over a bad line: 120 ms, up to 80 more,
    /// 1 packet in 20 lost.
    pub const BAD: Self = Self::of(120, 80, 0.05);

    /// The presets and their names, from good to bad.
    pub const PRESETS: [(&'static str, Self); 4] = [
        ("good", Self::GOOD),
        ("wifi", Self::WIFI),
        ("mobile", Self::MOBILE),
        ("bad", Self::BAD),
    ];

    const fn of(delay: u64, jitter: u64, loss: f64) -> Self {
        Self {
            delay: Duration::from_millis(delay),
            jitter: Duration::from_millis(jitter),
            loss,
            seed: 0,
        }
    }

    /// A perfect link: nothing lost, nothing delayed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every packet arrives this many milliseconds after it was sent, at the
    /// earliest. Below 0 counts as 0, and a minute is the most.
    #[must_use]
    pub fn delay_ms(mut self, delay: f32) -> Self {
        self.delay = milliseconds(delay);
        self
    }

    /// And up to this many milliseconds later, picked for each packet: one
    /// that waits longer than the gap to the next arrives after it.
    #[must_use]
    pub fn jitter_ms(mut self, jitter: f32) -> Self {
        self.jitter = milliseconds(jitter);
        self
    }

    /// Loses this share of the packets, `0.0..=1.0`.
    ///
    /// # Panics
    ///
    /// If `share` is outside `0.0..=1.0`.
    #[must_use]
    pub fn loss(mut self, share: f64) -> Self {
        assert!((0.0..=1.0).contains(&share), "loss must be a share from 0.0 to 1.0");
        self.loss = share;
        self
    }

    /// Another seed picks other packets to lose and delay.
    #[must_use]
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// The delay, the jitter (both in milliseconds) and the share lost.
    #[must_use]
    pub fn numbers(&self) -> (f32, f32, f64) {
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        (ms(self.delay), ms(self.jitter), self.loss)
    }

    /// Whether the link loses and delays nothing.
    pub(super) fn is_perfect(&self) -> bool {
        self.loss == 0.0 && self.delay.is_zero() && self.jitter.is_zero()
    }

    /// When packet number `n` from endpoint `me`, sent at `now`, arrives;
    /// `None` if it is lost.
    pub(super) fn arrival(&self, me: usize, n: u64, now: Duration) -> Option<Duration> {
        let roll = |salt: u64| {
            let z = mix(self.seed ^ mix((me as u64) << 32 ^ n) ^ salt);
            (z >> 11) as f64 / (1u64 << 53) as f64
        };
        if self.loss > 0.0 && roll(1) < self.loss {
            return None;
        }
        if self.delay.is_zero() && self.jitter.is_zero() {
            return Some(Duration::ZERO);
        }
        Some(now + self.delay + self.jitter.mul_f64(roll(2)))
    }
}

/// A preset's name, or `delay,jitter,loss`: `mobile`, `80,30,0.02`.
///
/// ```
/// # use ponko_net::ponko;
/// use ponko::net::LinkQuality;
/// assert_eq!("mobile".parse(), Ok(LinkQuality::MOBILE));
/// assert_eq!("80,30,0.02".parse(), Ok(LinkQuality::new().delay_ms(80.0).jitter_ms(30.0).loss(0.02)));
/// assert!("slow".parse::<LinkQuality>().is_err());
/// ```
impl std::str::FromStr for LinkQuality {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some((_, preset)) = Self::PRESETS.iter().find(|(name, _)| name.eq_ignore_ascii_case(text)) {
            return Ok(*preset);
        }
        let numbers: Vec<f64> = text.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        match numbers[..] {
            [delay, jitter, loss] if (0.0..=1.0).contains(&loss) => {
                Ok(Self::new().delay_ms(delay as f32).jitter_ms(jitter as f32).loss(loss))
            }
            _ => Err(format!(
                "\"{text}\" isn't a connection: use good, wifi, mobile, bad, or three numbers \
                 like 80,30,0.02 (delay and jitter in milliseconds, share lost)"
            )),
        }
    }
}

fn milliseconds(ms: f32) -> Duration {
    // Not `clamp`: a NaN from the environment is no delay.
    let ms = if ms > 0.0 { ms.min(60_000.0) } else { 0.0 };
    Duration::from_secs_f64(f64::from(ms) / 1000.0)
}

/// A fixed scramble of `n` (splitmix64): the link's dice.
fn mix(n: u64) -> u64 {
    let mut z = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

struct Held {
    due: Duration,
    /// Its place among all packets: two due at once keep their order.
    n: u64,
    addr: SocketAddr,
    bytes: Vec<u8>,
}

/// The most packets held each way; more are lost, as in a full router.
const HELD: usize = 4096;

/// The packets of one endpoint on their way over a simulated link, out and
/// in. Without a quality it holds nothing, and packets pass by it.
#[derive(Default)]
pub(super) struct Line {
    quality: Option<LinkQuality>,
    n: u64,
    out: Vec<Held>,
    back: Vec<Held>,
}

impl Line {
    /// Another quality from the next packet on; those on their way arrive.
    pub(super) fn set(&mut self, quality: Option<LinkQuality>) {
        self.quality = quality;
    }

    /// Whether packets have to go through here.
    pub(super) fn is_on(&self) -> bool {
        self.quality.is_some() || !self.out.is_empty() || !self.back.is_empty()
    }

    /// Takes a packet to send at `now`.
    pub(super) fn send(&mut self, now: Duration, to: SocketAddr, bytes: &[u8]) {
        hold(&mut self.out, self.quality, &mut self.n, 0, now, to, bytes);
    }

    /// Takes a packet that came in at `now`.
    pub(super) fn receive(&mut self, now: Duration, from: SocketAddr, bytes: &[u8]) {
        hold(&mut self.back, self.quality, &mut self.n, 1, now, from, bytes);
    }

    /// The next packet to really send. `Duration::MAX` empties the line.
    pub(super) fn next_out(&mut self, now: Duration) -> Option<(SocketAddr, Vec<u8>)> {
        next(&mut self.out, now)
    }

    /// The next packet that really arrived.
    pub(super) fn next_in(&mut self, now: Duration) -> Option<(SocketAddr, Vec<u8>)> {
        next(&mut self.back, now)
    }
}

fn hold(
    held: &mut Vec<Held>,
    quality: Option<LinkQuality>,
    n: &mut u64,
    way: usize,
    now: Duration,
    addr: SocketAddr,
    bytes: &[u8],
) {
    *n += 1;
    let due = quality.unwrap_or_default().arrival(way, *n, now);
    if let Some(due) = due.filter(|_| held.len() < HELD) {
        let bytes = bytes.to_vec();
        held.push(Held {
            due,
            n: *n,
            addr,
            bytes,
        });
    }
}

fn next(held: &mut Vec<Held>, now: Duration) -> Option<(SocketAddr, Vec<u8>)> {
    let first = (0..held.len())
        .filter(|&i| held[i].due <= now)
        .min_by_key(|&i| (held[i].due, held[i].n))?;
    let packet = held.swap_remove(first);
    Some((packet.addr, packet.bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_delays_loses_and_reorders_both_ways_and_empties() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 9));
        let ms = Duration::from_millis;
        let mut line = Line::default();
        assert!(!line.is_on());
        line.set(Some(LinkQuality::new().delay_ms(50.0).jitter_ms(30.0).loss(0.1)));
        for i in 0..200u8 {
            line.send(ms(u64::from(i)), addr, &[i]);
            line.receive(ms(u64::from(i)), addr, &[i]);
        }
        for way in [Line::next_out, Line::next_in] {
            assert!(way(&mut line, ms(49)).is_none(), "nothing is early");
            let mut came = Vec::new();
            for now in 50..=279 {
                while let Some((_, bytes)) = way(&mut line, ms(now)) {
                    let waited = now - u64::from(bytes[0]);
                    assert!((50..=80).contains(&waited), "{waited}");
                    came.push(bytes[0]);
                }
            }
            assert!((160..200).contains(&came.len()), "{}", came.len());
            assert!(!came.is_sorted(), "some overtake others");
        }
        line.set(None);
        assert!(!line.is_on(), "nothing is left behind");
    }

    #[test]
    fn a_link_can_be_named_in_an_environment_variable() {
        assert_eq!(" WiFi ".parse(), Ok(LinkQuality::WIFI));
        assert_eq!("0,0,0".parse(), Ok(LinkQuality::new()));
        for wrong in ["", "slow", "1,2", "1,2,3", "a,b,c", "1,2,0.5,4"] {
            let why = wrong.parse::<LinkQuality>().unwrap_err();
            assert!(why.contains("mobile"), "{why}");
        }
    }
}
