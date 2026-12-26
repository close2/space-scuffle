//! What moves a session's datagrams.
//!
//! # Responsibility
//! [`Carrier`]: the border between a match and its network. Play uses [`UdpLink`]; tests use a
//! network in memory.

use std::io;
use std::time::Duration;

use lockstep::{Farewell, Lockstep, UdpLink};

/// Moves datagrams between a session and the other machine.
pub trait Carrier: Send + Sync + 'static {
    /// Passes everything that has arrived to `session`, then lets `elapsed` real time pass there.
    /// Never blocks.
    ///
    /// # Errors
    /// A failure of the carrier itself, which ends the match. A silent peer is none: the session
    /// notices the silence.
    fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()>;

    /// Sends everything `session` has to say. Never blocks.
    ///
    /// # Errors
    /// As [`Self::receive`].
    fn send(&mut self, session: &mut Lockstep) -> io::Result<()>;

    /// The socket, which may still carry news of earlier sessions. `None` for a carrier without one.
    fn socket(&mut self) -> Option<&mut UdpLink> {
        None
    }

    /// Parts from a session that is over and gives the socket on, with what `farewell` still has
    /// to say and what sessions before it have. `None` for a carrier without a socket, whose last
    /// words were said.
    #[must_use]
    fn part(self: Box<Self>, farewell: Option<Farewell>) -> Option<UdpLink> {
        drop(farewell);
        None
    }
}

impl Carrier for UdpLink {
    fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        Self::receive(self, session, elapsed)
    }

    fn send(&mut self, session: &mut Lockstep) -> io::Result<()> {
        Self::send(self, session)
    }

    fn socket(&mut self) -> Option<&mut UdpLink> {
        Some(self)
    }

    fn part(mut self: Box<Self>, farewell: Option<Farewell>) -> Option<UdpLink> {
        Self::part(&mut self, farewell);
        Some(*self)
    }
}
