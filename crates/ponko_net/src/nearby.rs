//! Games on the local network: who looks for one asks everybody there, once a
//! second, and the machines that host the same game answer.
//!
//! The question goes to a few fixed ports ([`PORTS`]), whatever port a game
//! itself is on; each host on a machine takes one of them. An answer goes only
//! to the local network and is never larger than its question.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use ponko_base::clock::Instant;
use ponko_base::error::Error;

use crate::messages::{is_near, one_line};

/// Where hosts listen for the question: so many can host on one machine.
pub const PORTS: [u16; 8] = [7780, 7781, 7782, 7783, 7784, 7785, 7786, 7787];
const QUESTION: &[u8; 8] = b"PONKO?\x01\0";
const ANSWER: &[u8; 8] = b"PONKO!\x01\0";
/// The size of every question. An answer is at most as long.
const ASKED: usize = 192;
/// Before the texts of an answer.
const HEAD: usize = 46;
const MAX_NAME: usize = 96;
const MAX_CODE: usize = 24;
const ASK_EVERY: Duration = Duration::from_secs(1);
/// Three questions without an answer: it is gone.
const FORGET: Duration = Duration::from_millis(3500);
const MAX_GAMES: usize = 64;
/// Packets read in one frame.
const MAX_READ: usize = 64;
/// Answers a second, to one address and to all.
const PER_ADDRESS: u32 = 8;
const PER_SECOND: u32 = 64;

/// What a host says about its game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Which build: two that differ can't play together.
    pub version: u64,
    /// Who plays now.
    pub players: u16,
    /// The most players.
    pub max_players: u16,
    /// What the host is called.
    pub name: String,
    /// The port to join, or the code instead.
    pub port: u16,
    /// The room's code, or nothing.
    pub code: String,
}

/// A game that answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub offer: Offer,
    /// What to join: a code or an address.
    pub to: String,
    pub ping: Duration,
    host: u64,
    ip: IpAddr,
    heard: Instant,
}

/// The number of a game, from its name: only its hosts answer.
#[must_use]
pub fn game_number(name: &str) -> u64 {
    // FNV-1a: the same on every machine and in every build.
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn word(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}
fn half(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn question(game: u64, number: u64) -> [u8; ASKED] {
    let mut out = [0; ASKED];
    out[..8].copy_from_slice(QUESTION);
    out[8..16].copy_from_slice(&game.to_le_bytes());
    out[16..24].copy_from_slice(&number.to_le_bytes());
    out
}

/// The game a question asks for, and its number.
fn read_question(bytes: &[u8]) -> Option<(u64, u64)> {
    (bytes.len() == ASKED && bytes.starts_with(QUESTION)).then_some(())?;
    Some((word(bytes, 8)?, word(bytes, 16)?))
}

fn cut(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn answer(game: u64, number: u64, host: u64, offer: &Offer) -> Vec<u8> {
    let (name, code) = (cut(&offer.name, MAX_NAME), cut(&offer.code, MAX_CODE));
    let mut out = ANSWER.to_vec();
    for n in [game, number, host, offer.version] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    for n in [offer.players, offer.max_players, offer.port] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.push(code.len() as u8);
    out.extend_from_slice(code.as_bytes());
    out.extend_from_slice(name.as_bytes());
    out
}

/// The question's number, the host's, and what it offers.
fn read_answer(bytes: &[u8], game: u64) -> Option<(u64, u64, Offer)> {
    if bytes.len() > ASKED || !bytes.starts_with(ANSWER) || word(bytes, 8)? != game {
        return None;
    }
    let long = usize::from(*bytes.get(HEAD)?);
    let texts = &bytes[HEAD + 1..];
    let (code, name) = texts.split_at_checked(long).filter(|_| long <= MAX_CODE)?;
    let code = std::str::from_utf8(code).ok()?;
    if !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let offer = Offer {
        version: word(bytes, 32)?,
        players: half(bytes, 40)?,
        max_players: half(bytes, 42)?,
        port: half(bytes, 44)?,
        code: code.into(),
        name: one_line(&String::from_utf8_lossy(name), MAX_NAME),
    };
    (offer.port != 0 || !offer.code.is_empty()).then_some((word(bytes, 16)?, word(bytes, 24)?, offer))
}

/// A number nobody else has.
fn own_number() -> u64 {
    let secret = crate::messages::secret();
    word(&secret, 0).unwrap_or(1)
}

/// A host that can be found.
#[derive(Debug)]
pub struct Host {
    socket: UdpSocket,
    host: u64,
    since: Instant,
    /// Answers in the second since then, by address.
    answered: BTreeMap<IpAddr, u32>,
}

impl Host {
    /// Listens for the question, if a port for it is free.
    pub fn open() -> Option<Self> {
        let socket = PORTS
            .iter()
            .find_map(|&port| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).ok())?;
        socket.set_nonblocking(true).ok()?;
        Some(Self {
            socket,
            host: own_number(),
            since: Instant::now(),
            answered: BTreeMap::new(),
        })
    }

    /// Answers whoever asks for `game`.
    pub fn poll(&mut self, game: u64, offer: impl Fn() -> Offer) {
        let mut bytes = [0; ASKED + 1];
        for _ in 0..MAX_READ {
            let (len, from) = match self.socket.recv_from(&mut bytes) {
                Ok(packet) => packet,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(_) => continue, // an answer that reached nobody
            };
            let Some((_, number)) = read_question(&bytes[..len]).filter(|asked| asked.0 == game) else {
                continue;
            };
            if is_near(from) && self.may_answer(from.ip()) {
                let said = answer(game, number, self.host, &offer());
                debug_assert!(said.len() <= ASKED, "an answer is never larger than its question");
                let _ = self.socket.send_to(&said, from);
            }
        }
    }

    fn may_answer(&mut self, ip: IpAddr) -> bool {
        if self.since.elapsed() >= Duration::from_secs(1) {
            self.since = Instant::now();
            self.answered.clear();
        }
        if self.answered.values().sum::<u32>() >= PER_SECOND {
            return false;
        }
        let answers = self.answered.entry(ip).or_default();
        // Only answers count, or one address could use up what the others get.
        let may = *answers < PER_ADDRESS;
        *answers += u32::from(may);
        may
    }
}

/// Looks for games.
#[derive(Debug)]
pub struct Finder {
    socket: UdpSocket,
    asked: Option<Instant>,
    /// The last question and the ones before it, with their time.
    questions: [(u64, Option<Instant>); 4],
    games: Vec<Found>,
}

impl Finder {
    /// # Errors
    /// No socket that may ask everybody.
    pub fn open() -> Result<Self, Error> {
        let socket = crate::bind::udp("0.0.0.0:0")?;
        socket.set_broadcast(true).map_err(|e| {
            Error::new(
                ponko_base::error::ErrorKind::Network,
                format!("can't look for games here: {e}"),
            )
        })?;
        Ok(Self {
            socket,
            asked: None,
            questions: [(0, None); 4],
            games: Vec::new(),
        })
    }

    /// The games that answered lately, in the order they were found.
    #[must_use]
    pub fn games(&self) -> &[Found] {
        &self.games
    }

    /// Asks once a second, and takes the answers: whether there are any, or a
    /// game is gone.
    pub fn poll(&mut self, game: u64) -> bool {
        let now = Instant::now();
        if self.asked.is_none_or(|t| now.duration_since(t) >= ASK_EVERY) {
            self.asked = Some(now);
            self.questions.rotate_right(1);
            self.questions[0] = (own_number(), Some(now));
            let question = question(game, self.questions[0].0);
            for port in PORTS {
                for to in [Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST] {
                    // Without a network only this machine hears it.
                    let _ = self.socket.send_to(&question, (to, port));
                }
            }
        }
        let mut news = false;
        let mut bytes = [0; ASKED + 1];
        for _ in 0..MAX_READ {
            let (len, from) = match self.socket.recv_from(&mut bytes) {
                Ok(packet) => packet,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => continue, // nobody listens on that port
            };
            if let Some((number, host, offer)) = read_answer(&bytes[..len], game)
                && let Some(asked) = self.questions.iter().find(|q| q.0 == number).and_then(|q| q.1)
                && is_near(from)
            {
                self.heard(host, offer, from.ip(), now, now.duration_since(asked));
                news = true;
            }
        }
        let before = self.games.len();
        self.games.retain(|g| now.duration_since(g.heard) < FORGET);
        news || self.games.len() != before
    }

    fn heard(&mut self, host: u64, offer: Offer, ip: IpAddr, now: Instant, ping: Duration) {
        let to = match offer.code.is_empty() {
            true => SocketAddr::new(ip, offer.port).to_string(),
            false => offer.code.clone(),
        };
        let found = Found {
            offer,
            to,
            ping,
            host,
            ip,
            heard: now,
        };
        let room = self.games.len() < MAX_GAMES;
        match self.games.iter_mut().find(|g| g.host == host) {
            // It answers by every way it was asked: this machine's own first.
            Some(g) if g.ip.is_loopback() && !ip.is_loopback() => {}
            Some(g) => *g = found,
            None if room => self.games.push(found),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer() -> Offer {
        Offer {
            version: 7,
            players: 2,
            max_players: 4,
            name: "Mara".into(),
            port: 7777,
            code: String::new(),
        }
    }

    #[test]
    fn an_answer_is_read_back_and_never_larger_than_the_question() {
        let long = Offer {
            name: "é".repeat(200),
            code: "K7PQ".into(),
            ..offer()
        };
        for offer in [offer(), long] {
            let said = answer(1, 2, 3, &offer);
            assert!(said.len() <= ASKED);
            let (number, host, read) = read_answer(&said, 1).unwrap();
            assert_eq!((number, host, read.port), (2, 3, 7777));
            assert!(offer.name.starts_with(&read.name) && read.code == offer.code);
        }
    }

    #[test]
    fn damaged_packets_are_no_answer_and_no_question() {
        let said = answer(1, 2, 3, &offer());
        assert!(read_answer(&said, 9).is_none(), "another game's");
        for len in 0..HEAD + 1 {
            assert!(read_answer(&said[..len], 1).is_none(), "{len}");
        }
        for at in 0..said.len() {
            for bits in [1, 0x80, 0xff] {
                let mut bad = said.clone();
                bad[at] ^= bits;
                if let Some((.., offer)) = read_answer(&bad, 1) {
                    assert!(!offer.name.contains(char::is_control) && offer.code.is_ascii());
                }
            }
        }
        let asked = question(1, 2);
        assert_eq!(read_question(&asked), Some((1, 2)));
        assert_eq!(
            read_question(&asked[..ASKED - 1]),
            None,
            "a short question gets no answer"
        );
    }

    #[test]
    fn a_host_answers_an_address_only_so_often() {
        let Some(mut host) = Host::open() else { return };
        let ip = |n| IpAddr::V4(Ipv4Addr::new(192, 168, 1, n));
        assert_eq!(
            (0..100).filter(|_| host.may_answer(ip(1))).count(),
            PER_ADDRESS as usize
        );
        assert!(host.may_answer(ip(2)));
    }
}
