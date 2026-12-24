//! Who a player is, without accounts, and a link that nobody else can speak
//! on ([`NetMessages`](crate::NetMessages)).
//!
//! A player has one secret, which never leaves the machine. From it and the
//! number of a host's world comes a key pair for that world alone. What
//! travels is the public half and a signature over this one connection: the
//! host's and the player's one-time keys, the world, and the host's cookie.
//! So
//!
//! - who listens learns nothing they could join with,
//! - a host learns nothing that is of use at another host, whatever world it
//!   says it is: the signature names the one-time key of the host it was
//!   made for,
//! - who has a save, which keeps public keys, can't pose as its players.
//!
//! The two one-time keys agree on a key for the link. Every datagram after
//! the handshake carries a tag made with it, in the place of a fixed number,
//! so a connection can't be passed on to somebody else, nor written into.
//! The contents aren't encrypted.

use std::hash::Hasher;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use siphasher::sip::SipHasher24;
use x25519_dalek::{PublicKey, StaticSecret};

/// A player's secret, from which their key for each world is made.
pub type Identity = [u8; 16];
/// The number of a host's world.
pub type World = [u8; 16];
/// The public half of a player's key in one world: who they are there.
pub type PlayerKey = [u8; 32];

/// Bytes of a one-time public key.
pub(crate) const ONE_TIME: usize = 32;
/// Bytes of what a player shows a host: their public key and a signature.
pub const PROOF: usize = 32 + 64;

fn hash(what: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update([what.len() as u8]);
    h.update(what);
    for part in parts {
        h.update((part.len() as u32).to_le_bytes());
        h.update(part);
    }
    h.finalize().into()
}

fn signing_key(identity: &Identity, world: &World) -> SigningKey {
    SigningKey::from_bytes(&hash("ponko player", &[identity, world]))
}

/// Who the player with `identity` is in `world`.
pub fn player_key(identity: &Identity, world: &World) -> PlayerKey {
    signing_key(identity, world).verifying_key().to_bytes()
}

/// What the player with `identity` shows `world` over the connection that
/// `connection` names.
pub(crate) fn prove(identity: &Identity, world: &World, connection: &[&[u8]]) -> [u8; PROOF] {
    let key = signing_key(identity, world);
    let signature = key.sign(&what_is_signed(world, connection));
    let mut proof = [0; PROOF];
    proof[..32].copy_from_slice(key.verifying_key().as_bytes());
    proof[32..].copy_from_slice(&signature.to_bytes());
    proof
}

/// Who showed `proof` to `world` over that connection, if it is good.
pub(crate) fn check(proof: &[u8; PROOF], world: &World, connection: &[&[u8]]) -> Option<PlayerKey> {
    let (key, signature) = proof.split_first_chunk::<32>()?;
    let signature = Signature::from_bytes(signature.try_into().ok()?);
    let verifying = VerifyingKey::from_bytes(key).ok()?;
    verifying
        .verify_strict(&what_is_signed(world, connection), &signature)
        .ok()?;
    Some(*key)
}

fn what_is_signed(world: &World, connection: &[&[u8]]) -> [u8; 32] {
    hash("ponko proof", &[world, &hash("ponko connection", connection)])
}

/// One side's one-time key pair for a connection (a host has one for all it
/// takes).
pub(crate) struct OneTime {
    secret: StaticSecret,
    pub(crate) public: [u8; ONE_TIME],
}

impl OneTime {
    pub(crate) fn new() -> Self {
        let (a, b) = (crate::messages::secret(), crate::messages::secret());
        let secret = StaticSecret::from(hash("ponko one-time", &[&a, &b]));
        let public = PublicKey::from(&secret).to_bytes();
        Self { secret, public }
    }

    /// The link's keys, the same on both sides: `theirs` is the other
    /// side's public key and `connection` what else tells this link apart.
    /// `None` for a public key that agrees with everybody.
    pub(crate) fn agree(&self, theirs: &[u8; ONE_TIME], connection: &[&[u8]]) -> Option<Seal> {
        let shared = self.secret.diffie_hellman(&PublicKey::from(*theirs));
        if !shared.was_contributory() {
            return None;
        }
        let connection = hash("ponko connection", connection);
        let key = |what| hash(what, &[shared.as_bytes(), &connection]);
        let sip = |what| key(what)[..16].try_into().unwrap_or([0; 16]);
        Some(Seal {
            from_host: sip("ponko from host"),
            from_client: sip("ponko from client"),
            name: key("ponko link"),
        })
    }
}

/// The keys of one link: only its two ends can write on it.
#[derive(Clone, Copy)]
pub(crate) struct Seal {
    from_host: [u8; 16],
    from_client: [u8; 16],
    /// Names this link in a proof made over it later.
    pub(crate) name: [u8; 32],
}

impl Seal {
    /// The tag of a datagram of `kind` holding `data`, written by the host
    /// or the client.
    pub(crate) fn tag(&self, by_host: bool, kind: u8, data: &[u8]) -> u64 {
        let key = if by_host { &self.from_host } else { &self.from_client };
        let mut mac = SipHasher24::new_with_key(key);
        mac.write_u8(kind);
        mac.write(data);
        mac.finish()
    }

    /// Whether `tag` is that datagram's.
    pub(crate) fn opens(&self, by_host: bool, kind: u8, data: &[u8], tag: u64) -> bool {
        use subtle::ConstantTimeEq;
        let good = self.tag(by_host, kind, data).to_le_bytes();
        good.ct_eq(&tag.to_le_bytes()).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proof_is_good_for_one_player_world_and_connection() {
        let (jo, mo, a, b) = ([1; 16], [2; 16], [3; 16], [4; 16]);
        let here: &[&[u8]] = &[b"the host's key", b"mine"];
        let proof = prove(&jo, &a, here);
        assert_eq!(check(&proof, &a, here), Some(player_key(&jo, &a)));
        assert_eq!(check(&proof, &b, here), None, "another world");
        assert_eq!(check(&proof, &a, &[b"another host's", b"mine"]), None);
        assert_ne!(player_key(&jo, &a), player_key(&jo, &b), "nobody can follow Jo");
        assert_ne!(player_key(&jo, &a), player_key(&mo, &a));
        for i in 0..PROOF {
            let mut bad = proof;
            bad[i] ^= 1;
            assert_eq!(check(&bad, &a, here), None, "byte {i}");
        }
        assert_eq!(check(&[0; PROOF], &a, here), None);
    }

    #[test]
    fn both_ends_agree_on_a_seal_and_nobody_else_has_it() {
        let (host, client, other) = (OneTime::new(), OneTime::new(), OneTime::new());
        let (h, c) = (
            host.agree(&client.public, &[b"1"]).unwrap(),
            client.agree(&host.public, &[b"1"]).unwrap(),
        );
        let tag = h.tag(true, 3, b"state");
        assert!(c.opens(true, 3, b"state", tag));
        for bad in [
            c.opens(false, 3, b"state", tag),
            c.opens(true, 4, b"state", tag),
            c.opens(true, 3, b"stale", tag),
            other
                .agree(&client.public, &[b"1"])
                .unwrap()
                .opens(true, 3, b"state", tag),
            client
                .agree(&host.public, &[b"2"])
                .unwrap()
                .opens(true, 3, b"state", tag),
        ] {
            assert!(!bad);
        }
        assert!(host.agree(&[0; 32], &[]).is_none(), "a key that fits everybody");
    }
}
