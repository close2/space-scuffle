//! What two players know of each other between a match and the next one.
//!
//! # Responsibility
//! [`MatchKey`] proves to the host of a match that a guest is the one it has just played with, and
//! [`Whereabouts`] is what each side tells the other after a match that was played to its end.
//!
//! # How it fits
//! ```text
//! verdict shown        each side: set_whereabouts(Result); every update carries it
//! a player goes on     Setup, Again, Elsewhere or Closed, told by the match's farewell
//! guest --Hello-->     with the proof of the last match's key, from a new socket
//!       <--Busy---     while the host has not hosted again, also from its setup screen (`udp`)
//!       <--Offer--     at once, if the host waits for that very guest (`Lockstep::again_after`)
//! ```
//!
//! # Invariants
//! - The key is made of both tokens of the match, so only somebody who read its handshake could
//!   prove it. It is no stronger than the tag of a datagram (`message`).
//! - The key itself is never sent nor shown, and a proof fits one session of whoever shows it only.
//! - It stays the match's when a player comes back into it (`rejoin`), who shows it for that too.

use rand_chacha::rand_core::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::fmt;

/// Tells one match from every other, and is known to its two sides only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MatchKey(u64);

/// Hides the number, so that no log or failed test tells it.
impl fmt::Debug for MatchKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MatchKey(hidden)")
    }
}

impl MatchKey {
    /// The key of the match whose host and guest drew these tokens.
    #[must_use]
    pub fn of(host_token: u64, guest_token: u64) -> Self {
        Self(mix(host_token, guest_token))
    }

    /// The key as bytes, for the player's own disk only: whoever has them can take the player's place
    /// in the match.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 8] {
        self.0.to_le_bytes()
    }

    /// The key that [`Self::to_bytes`] gave.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 8]) -> Self {
        Self(u64::from_le_bytes(bytes))
    }

    /// What a player whose new session has `token` shows to the other one of the match of this key.
    pub(crate) fn proof(self, token: u64) -> u64 {
        mix(self.0, token)
    }
}

/// The token of a side that had `token`, towards a session of its peer with `peer_token` that takes
/// the place of a lost one (`rejoin`). Nobody else can tell it, and each such session has its own.
pub(crate) fn renewed(token: u64, peer_token: u64) -> u64 {
    mix(token, peer_token)
}

/// A number that tells nothing of the two it is made of.
fn mix(first: u64, second: u64) -> u64 {
    let mut seed = [0; 32];
    seed[..8].copy_from_slice(&first.to_le_bytes());
    seed[8..16].copy_from_slice(&second.to_le_bytes());
    ChaCha8Rng::from_seed(seed).next_u64()
}

/// Where a player is after a match that was played to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    /// Still at the result of the match.
    Result,
    /// On the setup screen.
    Setup,
    /// Waiting for the other one to play again.
    Again,
    /// In another match, or on the way to one with somebody else.
    Elsewhere,
    /// The player has closed the game.
    Closed,
}

impl Whereabouts {
    /// Whether the player has parted from the other one, so that no news of them follows.
    #[must_use]
    pub const fn is_final(self) -> bool {
        matches!(self, Self::Elsewhere | Self::Closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proof_fits_one_match_and_one_session() {
        let key = MatchKey::of(1, 2);
        assert_eq!(key, MatchKey::of(1, 2), "both sides make the same");
        assert_ne!(key, MatchKey::of(2, 1));
        assert_ne!(key.proof(3), key.proof(4));
        assert_ne!(key.proof(3), MatchKey::of(1, 3).proof(3));
    }

    #[test]
    fn a_key_survives_as_bytes_and_shows_no_number() {
        let key = MatchKey::of(1, 2);
        assert_eq!(MatchKey::from_bytes(key.to_bytes()), key);
        assert_eq!(format!("{key:?}"), "MatchKey(hidden)");
    }
}
