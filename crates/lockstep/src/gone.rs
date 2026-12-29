//! What a side can tell of a silent peer: how long it has been silent, and whether its game still runs.
//!
//! # Responsibility
//! [`Silence`], which counts the time. [`GoneHint`], and [`Suspicion`], which keeps the hint of one interruption and says when a guest
//! asks the host's address whether anybody waits there.
//!
//! A game that crashed comes back into its match only if its player starts it again, but its silence
//! sounds like that of a failed line. Three things sound different: a guest that asks for a new match, a host's address
//! that answers a hello as if there were no match, and a computer that says that nobody listens.
//!
//! # Invariants
//! - A hint proves nothing: whoever knows a name or sits on the way can cause one. It changes what
//!   the player reads and never ends a match.
//! - The peer's next update takes it back.

use crate::session::OUTAGE_NOTICE;
use std::time::Duration;

/// Shortest and longest time between two questions of a guest in an interrupted match. A quarter of the
/// host's silence lies between: a host that only stands still finds them all in its socket.
const ASK_AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// How long the peer has not been heard, counted in this side's steps.
///
/// A side reads what has arrived once a step and learns only then that the peer has spoken. A step in
/// which it did is no silence, however long it was: a program that draws one picture a second would
/// otherwise take each of its own pictures for a peer that has gone.
#[derive(Debug, Default)]
pub(crate) struct Silence {
    length: Duration,
    /// Whether the peer was heard since time last passed.
    is_heard: bool,
}

impl Silence {
    pub(crate) const fn length(&self) -> Duration {
        self.length
    }

    /// The peer was heard. Returns how long it had been silent.
    pub(crate) fn end(&mut self) -> Duration {
        self.is_heard = true;
        std::mem::take(&mut self.length)
    }

    /// Lets a step of `elapsed` pass, after what arrived in it was read, and returns the length.
    pub(crate) fn pass(&mut self, elapsed: Duration) -> Duration {
        if !std::mem::take(&mut self.is_heard) {
            self.length += elapsed;
        }
        self.length
    }
}

/// What speaks for the silent peer's game having been closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoneHint {
    /// The peer's computer answers that no program listens at its port.
    PortClosed,
    /// Host: a guest of the same name asks for a new match.
    AsksAgain,
    /// Guest: the game at the host's address answers, but knows nothing of this match.
    Forgotten,
}

/// What this side makes of the peer's silence.
#[derive(Debug)]
pub(crate) struct Suspicion {
    hint: Option<GoneHint>,
    /// The silence after which a guest asks next.
    ask_at: Duration,
}

impl Default for Suspicion {
    fn default() -> Self {
        Self {
            hint: None,
            ask_at: OUTAGE_NOTICE,
        }
    }
}

impl Suspicion {
    pub(crate) const fn hint(&self) -> Option<GoneHint> {
        self.hint
    }

    /// Keeps `hint`. That a port is closed says less than either of the others.
    pub(crate) fn note(&mut self, hint: GoneHint) {
        if self.hint.is_none() || hint != GoneHint::PortClosed {
            self.hint = Some(hint);
        }
    }

    /// Whether a guest whose host has been silent for `silence` asks now.
    pub(crate) fn asks(&mut self, silence: Duration) -> bool {
        let asks = silence >= self.ask_at;
        if asks {
            let [shortest, longest] = ASK_AGAIN;
            self.ask_at = silence + (silence / 4).clamp(shortest, longest);
        }
        asks
    }
}
