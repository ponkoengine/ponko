//! Proof of address for lockstep hosts ([`Lockstep::host`](super::Lockstep::host) and
//! [`Lockstep::serve`](super::Lockstep::serve)): the cookies of the message protocol
//! ([`Cookies`]), checked before a hello gets a slot, a capture or any
//! answer larger than itself. Only UDP needs it: the other transports know
//! who is on the other end.
//!
//! A hello's body is the game's seed `u64`, a rejoin token `u64` (0: none),
//! the joiner's nonce `u64` and a cookie (20 bytes, zeros at first). A
//! `CHALLENGE` is that nonce and the cookie to send back. The nonce, random
//! and known to the two sides only, also starts every `WELCOME`, `REJECT`
//! and `BYE`, so nobody else can welcome, refuse or say goodbye for them.

use std::net::SocketAddr;

use super::lockstep::{CHALLENGE, MAGIC, Reader, VERSION};
use super::messages::{COOKIE, Cookies, StrangerBudget};
use ponko_base::clock::Instant;

/// A joiner's hello, read.
pub(super) struct Hello {
    pub(super) seed: u64,
    pub(super) rejoin: u64,
    pub(super) nonce: u64,
    cookie: [u8; COOKIE],
}

impl Hello {
    pub(super) fn read(r: &mut Reader) -> Option<Self> {
        Some(Self {
            seed: r.u64()?,
            rejoin: r.u64()?,
            nonce: r.u64()?,
            cookie: r.take(COOKIE)?.try_into().ok()?,
        })
    }

    pub(super) fn write(out: &mut Vec<u8>, seed: u64, rejoin: u64, nonce: u64, cookie: &[u8; COOKIE]) {
        for word in [seed, rejoin, nonce] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(cookie);
    }
}

pub(super) struct Gate {
    cookies: Cookies,
    budget: StrangerBudget,
    epoch: Instant,
}

impl Gate {
    pub(super) fn new(now: Instant) -> Box<Self> {
        Box::new(Self {
            cookies: Cookies::new(),
            budget: StrangerBudget::new(),
            epoch: now,
        })
    }

    /// Whether `hello` proves that its sender receives at `from`. If not,
    /// `out` is the challenge to answer with, or empty for no answer.
    pub(super) fn admits(&mut self, now: Instant, from: SocketAddr, hello: &Hello, out: &mut Vec<u8>) -> bool {
        out.clear();
        let now = now - self.epoch;
        if self.cookies.check(now, from, hello.nonce, &hello.cookie) {
            return true;
        }
        if self.budget.take(now, from) {
            let cookie = self.cookies.issue(now, from, hello.nonce);
            out.extend_from_slice(&MAGIC);
            out.extend([VERSION, CHALLENGE]);
            out.extend_from_slice(&hello.nonce.to_le_bytes());
            out.extend_from_slice(&cookie);
        }
        false
    }
}
