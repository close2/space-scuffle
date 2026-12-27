//! What a player needs to come back into a running match after their game was closed.
//!
//! # Responsibility
//! [`Handover`] is what the side that stayed knows and its record of the match does not: where the
//! match stands and which turns are under way. [`RejoinError`] says why somebody cannot come back.
//!
//! # The way back
//! 1. The partner calls [`Lockstep::readmit`](crate::Lockstep::readmit), which gives the handover.
//! 2. The returning side builds the starting world of [`Handover::setup`] and runs it through the
//!    partner's record of the ticks before [`Handover::tick`].
//! 3. It opens a session as at the start of a match and calls
//!    [`Lockstep::rejoin`](crate::Lockstep::rejoin) with that world's tick and checksum.
//!
//! # Invariants
//! - A turn the partner has received whole is never sealed again: the partner may have run it. One
//!   that reached it in part, or not at all, was run by nobody who is left, so it is sealed anew.
//! - Both connections get new tokens, and both streams start again. So nothing the closed game
//!   sent, and nothing sent to it, is taken for a part of the new streams.
//! - The partner may go on running the turns it has between the handover and the return.
//!
//! # What it does not prove
//! The returning side has no memory of its own to hold against the partner's word. The checksum
//! shows that the world was rebuilt as the partner has it, not that the match went that way.

use crate::identity::MatchSetup;
use crate::play::Standing;
use sim_types::Tick;

/// Where a match stands for the player who comes back. See the [module docs](self).
#[derive(Clone, Debug)]
pub struct Handover {
    pub(crate) setup: MatchSetup,
    pub(crate) standing: Standing,
}

impl Handover {
    /// The match, from which the returning side builds the starting world.
    #[must_use]
    pub const fn setup(&self) -> &MatchSetup {
        &self.setup
    }

    /// The tick the partner runs next. The returning side needs the record of every tick before.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        Tick(self.standing.tick)
    }
}

/// Why a player cannot come back into a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RejoinError {
    /// Partner: no match is past its first tick, a tick is not finished, or the other player left.
    #[error("there is no match to come back to")]
    NoMatch,
    /// Returning side: the session has a match, or has ended.
    #[error("the session cannot take over a match")]
    NotOpen,
    /// The rebuilt world is not at the partner's tick, so the record is too short or too long.
    #[error("the record leads to tick {}, but the match stands at {}", .rebuilt.0, .partner.0)]
    WrongTick {
        /// The rebuilt world's tick.
        rebuilt: Tick,
        /// The partner's.
        partner: Tick,
    },
    /// The rebuilt world differs from the partner's, so the record or the game's files are wrong.
    #[error("the rebuilt world is {rebuilt:016x}, the partner's {partner:016x}")]
    WrongWorld {
        /// The rebuilt world's checksum.
        rebuilt: u64,
        /// The partner's.
        partner: u64,
    },
}
