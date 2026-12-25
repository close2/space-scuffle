//! A session's datagrams over a UDP socket.
//!
//! # Responsibility
//! [`UdpLink`] owns a non-blocking socket and moves datagrams between it and a [`Lockstep`]. It
//! adds nothing to them.
//!
//! # Why UDP
//! TCP resends a lost segment after a round trip or more and holds back everything behind it, so
//! one loss stops the match. The session repeats what is unconfirmed in every datagram and needs
//! neither the order nor the repeats of TCP.
//!
//! # Invariants
//! - A host answers whoever writes to it until the session accepts a guest. From then on the
//!   socket hears and answers that address only.
//! - No call blocks, and each reads a bounded number of datagrams.

use crate::message::MAX_DATAGRAM;
use crate::session::{Lockstep, Phase};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

/// Most datagrams read in one call, so that a flood cannot hold up the frame.
const MAX_READS: usize = 256;

/// A UDP socket that carries one session.
#[derive(Debug)]
pub struct UdpLink {
    socket: UdpSocket,
    /// The only address listened to, once there is one.
    peer: Option<SocketAddr>,
}

impl UdpLink {
    /// Opens `address` for a guest to join, such as `0.0.0.0:7250`.
    ///
    /// # Errors
    /// Propagates the operating system's refusal, for example of a port in use.
    pub fn host(address: impl ToSocketAddrs) -> io::Result<Self> {
        Self::open(UdpSocket::bind(address)?, None)
    }

    /// Opens a socket to the host at `address`. Of a name with several addresses an IPv4 one is
    /// taken: a match is hosted on IPv4, and Windows and macOS often name an IPv6 address first.
    ///
    /// # Errors
    /// Fails when `address` names no host, or propagates the operating system's refusal.
    pub fn join(address: impl ToSocketAddrs) -> io::Result<Self> {
        let peer = address
            .to_socket_addrs()?
            .min_by_key(SocketAddr::is_ipv6)
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "the address names no host"))?;
        // A match within one machine opens nothing to the network.
        let own: IpAddr = match (peer.is_ipv4(), peer.ip().is_loopback()) {
            (true, true) => Ipv4Addr::LOCALHOST.into(),
            (true, false) => Ipv4Addr::UNSPECIFIED.into(),
            (false, true) => Ipv6Addr::LOCALHOST.into(),
            (false, false) => Ipv6Addr::UNSPECIFIED.into(),
        };
        Self::open(UdpSocket::bind((own, 0))?, Some(peer))
    }

    fn open(socket: UdpSocket, peer: Option<SocketAddr>) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self { socket, peer })
    }

    /// The local address, whose port the operating system may have chosen.
    ///
    /// # Errors
    /// Propagates the operating system's failure.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Passes everything that has arrived to `session`, then lets `elapsed` time pass there. Call
    /// [`Self::send`] after the frame's ticks.
    ///
    /// # Errors
    /// Propagates a failure of the socket itself. An unreachable peer is no failure here: the
    /// session notices the silence.
    pub fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        // One byte more than allowed, so that an overlong datagram is not mistaken for a whole one.
        let mut buffer = [0; MAX_DATAGRAM + 1];
        for _ in 0..MAX_READS {
            let (length, sender) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if is_peers_absence(&error) || is_dropped_datagram(&error) => continue,
                Err(error) => return Err(error),
            };
            if self.peer.is_some_and(|peer| peer != sender) {
                continue;
            }
            session.receive(&buffer[..length]);
            if self.peer.is_none() {
                while let Some(datagram) = session.outgoing() {
                    self.send_to(&datagram, sender)?;
                }
                if !matches!(session.phase(), Phase::Waiting) {
                    self.peer = Some(sender);
                }
            }
        }
        session.advance(elapsed);
        Ok(())
    }

    /// Sends everything `session` has to say.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn send(&self, session: &mut Lockstep) -> io::Result<()> {
        while let Some(datagram) = session.outgoing() {
            self.send_datagram(&datagram)?;
        }
        Ok(())
    }

    /// Sends one datagram that a session gave out earlier, for a caller that holds them back.
    /// Without a peer it goes nowhere.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn send_datagram(&self, datagram: &[u8]) -> io::Result<()> {
        self.peer
            .map_or(Ok(()), |peer| self.send_to(datagram, peer))
    }

    /// Sends one datagram. One that does not fit the socket's buffer is lost like any other.
    fn send_to(&self, datagram: &[u8], address: SocketAddr) -> io::Result<()> {
        match self.socket.send_to(datagram, address) {
            Err(error) if error.kind() != ErrorKind::WouldBlock && !is_peers_absence(&error) => {
                Err(error)
            }
            _ => Ok(()),
        }
    }
}

/// Whether `error` reports that an earlier datagram found nobody, or no way for now.
fn is_peers_absence(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable
            | ErrorKind::NetworkDown
            | ErrorKind::Interrupted
    )
}

/// Whether `error` is Windows telling of one datagram that is lost: one longer than the buffer
/// (`WSAEMSGSIZE`, where other systems cut it short) or one that lived too long on its way
/// (`WSAENETRESET`). Anyone may send such a datagram, so neither may end a match.
fn is_dropped_datagram(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(10040 | 10052))
}
