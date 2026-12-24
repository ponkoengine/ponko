//! How a host knows a player again who comes back, to the same round or to
//! a saved game.
//!
//! Every player has a secret, made the first time it is needed and kept in
//! the game's [`Storage`]. It never leaves their machine: the player proves
//! to each world who they are there, with a key made for that world alone
//! (`identity.rs` in `ponko_net`). A save holds the public half.
//!
//! Two windows of a game share its storage and are two players all the same:
//! the first one takes seat 0, the next one seat 1, and each seat has a
//! secret of its own. A seat is a locked file, so it is free again however
//! the program ended, and who starts the game again gets their seat back.

use std::fs::File;
use std::hash::Hasher;

use siphasher::sip128::{Hasher128, SipHasher24};

use crate::storage::Storage;

/// A player's secret, or a world's number.
pub(crate) type Key = [u8; 16];

/// Where the secret is, in the game's storage.
pub(crate) const FILE: &str = "ponko/player.key";

fn mac(key: &Key, what: &[u8], data: &[u8]) -> Key {
    let mut mac = SipHasher24::new_with_key(key);
    mac.write(what);
    mac.write(data);
    mac.finish128().as_bytes()
}

/// The player at this machine, as long as the game runs.
#[derive(Debug)]
pub(crate) struct Me {
    pub(crate) secret: Key,
    /// Locked while this is there.
    _seat: Option<File>,
}

impl Me {
    pub(crate) fn new(storage: &mut Storage) -> Self {
        let (seat, file) = take_seat(storage);
        let mut key = secret(storage);
        if seat > 0 {
            key = mac(&key, b"seat", &[seat]);
        }
        Self {
            secret: key,
            _seat: file,
        }
    }
}

/// The first seat no other running copy of the game has.
fn take_seat(storage: &Storage) -> (u8, Option<File>) {
    let Some(dir) = storage.dir().map(|d| d.join("ponko")) else {
        return (0, None); // a browser: the host tells two pages apart
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return (0, None);
    }
    for seat in 0..64 {
        let Ok(file) = File::create(dir.join(format!("player{seat}.lock"))) else {
            break;
        };
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => {}
            _ => return (seat, Some(file)),
        }
    }
    (0, None)
}

pub(crate) fn to_text(key: &[u8]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn from_text(text: &str) -> Option<Key> {
    let text = text.trim();
    let mut key = [0; 16];
    if text.len() != 2 * key.len() || !text.is_ascii() {
        return None;
    }
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(key)
}

/// This player's secret: the one the game's storage has, or a new one. With
/// no storage it lasts as long as the game runs.
pub(crate) fn secret(storage: &mut Storage) -> Key {
    let read = |bytes: Vec<u8>| from_text(std::str::from_utf8(&bytes).ok()?);
    let known = storage.read(FILE).ok().and_then(read);
    if let Some(key) = known.or_else(|| storage.read_backup(FILE).ok().and_then(read)) {
        return key;
    }
    let key = ponko_net::internal::secret();
    if storage.is_available()
        && let Err(e) = storage.write(FILE, to_text(&key).as_bytes())
    {
        ponko_base::say!(
            Warn,
            "{FILE} can't be kept, so saved games won't know this player again: {e}"
        );
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_as_text() {
        let jo = [1; 16];
        assert_eq!(from_text(&to_text(&jo)), Some(jo));
        for bad in ["", "12", "zz", &"g".repeat(32), &"é".repeat(16)] {
            assert_eq!(from_text(bad), None, "{bad}");
        }
    }

    #[test]
    fn two_windows_are_two_players_and_each_is_who_they_were_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("ponko-player-seat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let start = || Me::new(&mut Storage::in_folder(&dir));
        let (one, two) = (start(), start());
        let (first, second) = (one.secret, two.secret);
        assert_ne!(first, second);
        drop(one);
        let again = start();
        assert_eq!(again.secret, first);
        drop(two);
        assert_eq!(start().secret, second);
        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_secret_stays_the_same_and_survives_a_damaged_file() {
        let dir = std::env::temp_dir().join(format!("ponko-player-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage::in_folder(&dir);
        let first = secret(&mut storage);
        assert_eq!(secret(&mut Storage::in_folder(&dir)), first);
        storage.write(FILE, b"damaged").unwrap();
        assert_eq!(secret(&mut storage), first, "from the backup");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
