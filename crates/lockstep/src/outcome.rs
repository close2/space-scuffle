//! How a match ended, as the side that stayed tells the one that comes back.
//!
//! # Responsibility
//! [`Outcome`], and how it is told: each side keeps it from its own point of view, sends that, and
//! turns what it receives round ([`Outcome::from_peer`]).
//!
//! # How it fits
//! ```text
//! verdict shown        the caller says what its world shows (`Lockstep::set_outcome`)
//! session ends         otherwise its reason tells ([`of_ending`])
//! returning --Return-->  the side that stayed, whose match is decided or over
//!           <--Over----  with the outcome; the way back ends with `EndReason::NoMatch`
//! both returning       each answers the other's Return: both games were closed
//! ```
//! It can be asked for as long as the farewell of the match is kept: on the result window, back on the
//! setup screen and in another match, for as long as a closed game may come back
//! ([`OUTAGE_LIMIT`](crate::OUTAGE_LIMIT)). A side that was told that the other one gave up answers as long,
//! but only until its player turns to another match (`UdpLink::forget_returning`). When that program is closed too, nobody knows.
//!
//! # Invariants
//! - It is told only to who proves to have played the match (`MatchKey::proof`).
//! - It is the other side's word. It changes what the player reads and nothing else.
//! - A side that has the match believes its own world. A win, a defeat or a draw that a leaving peer tells
//!   of and that world does not come to ends in [`EndReason::Disputed`]. Only a player whose game was
//!   closed has nothing to hold the word against, and reads whose it is.

use crate::message::Goodbye;
use crate::session::EndReason;
use crate::wire::{Reader, WireError, Writer};

/// One of the two players, seen from the side that holds the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// This side's player.
    Own,
    /// The other one.
    Peer,
}

impl Side {
    const fn turned(self) -> Self {
        match self {
            Self::Own => Self::Peer,
            Self::Peer => Self::Own,
        }
    }
}

/// How a match was won.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WonBy {
    /// The loser had no structure left.
    Destruction,
    /// The loser surrendered.
    Surrender,
    /// The loser left the running match.
    Leaving,
}

/// Why nobody won a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoWinner {
    /// Nobody made progress for too long.
    Stalemate,
    /// Both players lost their last structure at once.
    BothFell,
    /// This player left the interrupted match.
    GaveUp(Side),
    /// The match was interrupted for too long.
    Outage,
    /// The two games no longer understood each other or no longer agreed.
    Apart,
    /// Both games were closed, so nobody has the match any more.
    BothClosed,
}

/// How a match ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// One player won.
    Won {
        /// Who.
        winner: Side,
        /// How.
        by: WonBy,
    },
    /// Nobody did.
    Nobody(NoWinner),
}

/// Every outcome. Its number on the wire is its place here, counted from 1.
const ALL: [Outcome; 13] = [
    won(Side::Own, WonBy::Destruction),
    won(Side::Peer, WonBy::Destruction),
    won(Side::Own, WonBy::Surrender),
    won(Side::Peer, WonBy::Surrender),
    won(Side::Own, WonBy::Leaving),
    won(Side::Peer, WonBy::Leaving),
    Outcome::Nobody(NoWinner::Stalemate),
    Outcome::Nobody(NoWinner::BothFell),
    Outcome::Nobody(NoWinner::GaveUp(Side::Own)),
    Outcome::Nobody(NoWinner::GaveUp(Side::Peer)),
    Outcome::Nobody(NoWinner::Outage),
    Outcome::Nobody(NoWinner::Apart),
    Outcome::Nobody(NoWinner::BothClosed),
];

const fn won(winner: Side, by: WonBy) -> Outcome {
    Outcome::Won { winner, by }
}

impl Outcome {
    /// What the peer has told, from this side's point of view.
    #[must_use]
    pub const fn from_peer(self) -> Self {
        match self {
            Self::Won { winner, by } => won(winner.turned(), by),
            Self::Nobody(NoWinner::GaveUp(who)) => Self::Nobody(NoWinner::GaveUp(who.turned())),
            Self::Nobody(_) => self,
        }
    }

    pub(crate) fn write(outcome: Option<Self>, writer: &mut Writer) {
        let place = ALL.iter().position(|&it| Some(it) == outcome);
        writer.unsigned(place.map_or(0, |place| place as u64 + 1));
    }

    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Option<Self>, WireError> {
        let number = reader.count(ALL.len(), "an outcome")?;
        Ok(number.checked_sub(1).map(|place| ALL[place]))
    }
}

/// How a match has ended whose session is over for `reason`, with `goodbye` to the peer, unless it was
/// decided before. `None` if that says nothing of it.
pub(crate) const fn of_ending(reason: &EndReason, goodbye: Option<Goodbye>) -> Option<Outcome> {
    Some(match (reason, goodbye) {
        (EndReason::PeerLeft, _) => won(Side::Own, WonBy::Leaving),
        (EndReason::Left, Some(Goodbye::Left)) => won(Side::Peer, WonBy::Leaving),
        (EndReason::Left, Some(Goodbye::GaveUp)) => Outcome::Nobody(NoWinner::GaveUp(Side::Own)),
        (EndReason::PeerGaveUp, _) => Outcome::Nobody(NoWinner::GaveUp(Side::Peer)),
        (EndReason::TimedOut, _) => Outcome::Nobody(NoWinner::Outage),
        (
            EndReason::Desync(_)
            | EndReason::Violation(_)
            | EndReason::Rejected
            | EndReason::Disputed(_),
            _,
        ) => Outcome::Nobody(NoWinner::Apart),
        (EndReason::NoMatch(outcome), _) => return *outcome,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outcome_survives_the_wire_and_a_look_from_each_side() -> Result<(), WireError> {
        for outcome in ALL.map(Some).into_iter().chain([None]) {
            let mut writer = Writer::default();
            Outcome::write(outcome, &mut writer);
            let mut reader = Reader::new(writer.as_bytes());
            assert_eq!(Outcome::read(&mut reader)?, outcome);
            reader.finish()?;
            let there_and_back = outcome.map(|it| it.from_peer().from_peer());
            assert_eq!(there_and_back, outcome);
        }
        let unknown = Outcome::read(&mut Reader::new(&[14]));
        assert!(matches!(unknown, Err(WireError::OutOfRange(_))));
        Ok(())
    }

    #[test]
    fn who_won_and_who_left_is_told_from_the_other_side() {
        let lost = won(Side::Peer, WonBy::Surrender);
        assert_eq!(won(Side::Own, WonBy::Surrender).from_peer(), lost);
        let left = |who| Outcome::Nobody(NoWinner::GaveUp(who));
        assert_eq!(left(Side::Own).from_peer(), left(Side::Peer));
        let outage = Outcome::Nobody(NoWinner::Outage);
        assert_eq!(outage.from_peer(), outage);
    }
}
