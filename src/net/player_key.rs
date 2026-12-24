//! How a host knows a player again who comes back to a saved game.
//!
//! Every player has a secret, made the first time it is needed and kept in
//! the game's [`Storage`]. It never leaves their machine: each saved world
//! has a number of its own, and is shown a key made from the secret and
//! that number. What one host is shown is of no use in another world. The
//! save holds only what the key turns into ([`kept`]), so who has the file
//! can't show the key either.

use std::hash::Hasher;

use siphasher::sip128::{Hasher128, SipHasher24};

use crate::storage::Storage;

/// A player's secret, what a world is shown of it, or a world's number.
pub(crate) type Key = [u8; 16];

/// Where the secret is, in the game's storage.
pub(crate) const FILE: &str = "ponko/player.key";

fn mac(key: &Key, what: &[u8], data: &[u8]) -> Key {
    let mut mac = SipHasher24::new_with_key(key);
    mac.write(what);
    mac.write(data);
    mac.finish128().as_bytes()
}

/// What the player with `secret` shows the world numbered `world`.
pub(crate) fn shown(secret: &Key, world: &Key) -> Key {
    mac(secret, b"world", world)
}

/// What a save holds of a key it was shown.
pub(crate) fn kept(shown: &Key) -> String {
    to_text(&mac(shown, b"kept", &[]))
}

pub(crate) fn to_text(key: &Key) -> String {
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
    fn a_key_opens_one_world_and_a_save_doesnt_give_it_away() {
        let (jo, mo, a, b) = ([1; 16], [2; 16], [3; 16], [4; 16]);
        assert_eq!(shown(&jo, &a), shown(&jo, &a));
        assert_ne!(shown(&jo, &a), shown(&jo, &b));
        assert_ne!(shown(&jo, &a), shown(&mo, &a));
        assert_ne!(kept(&shown(&jo, &a)), to_text(&shown(&jo, &a)));
        assert_eq!(from_text(&to_text(&jo)), Some(jo));
        for bad in ["", "12", "zz", &"g".repeat(32), &"é".repeat(16)] {
            assert_eq!(from_text(bad), None, "{bad}");
        }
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
