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
//! - A host answers whoever writes to it until the session accepts a guest. From then on each side
//!   writes to one address only. It changes when a datagram from another one proves to be the
//!   peer's ([`Lockstep::receive_from_elsewhere`]); no other sender is answered or believed.
//! - No call blocks, and each reads a bounded number of datagrams.
//! - UDP may lose any datagram, so an error of the socket is one more loss unless the socket can
//!   never work again ([`is_final`]). The session's limits on silence judge the rest.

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
    /// Where the peer was last heard, once there is one: the only address written to.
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
    /// Propagates a failure that no later attempt can undo, such as a missing permission. An
    /// unreachable peer or a full queue is none: the session notices the silence.
    pub fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        // One byte more than allowed, so that an overlong datagram is not mistaken for a whole one.
        let mut buffer = [0; MAX_DATAGRAM + 1];
        for _ in 0..MAX_READS {
            let (length, sender) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if is_final(System::HERE, error.raw_os_error()) => return Err(error),
                Err(_) => continue,
            };
            if self.peer.is_some_and(|peer| peer != sender) {
                if session.receive_from_elsewhere(&buffer[..length]) {
                    self.peer = Some(sender);
                }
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

    /// Sends one datagram. One that the system cannot take now is lost like any other.
    fn send_to(&self, datagram: &[u8], address: SocketAddr) -> io::Result<()> {
        match self.socket.send_to(datagram, address) {
            Err(error) if is_final(System::HERE, error.raw_os_error()) => Err(error),
            _ => Ok(()),
        }
    }
}

/// A family of operating systems with the same numbers for the errors of a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Linux,
    /// macOS, and the BSDs it has its numbers from.
    Bsd,
    Windows,
}

impl System {
    /// The system this is built for.
    const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(any(target_os = "linux", target_os = "android")) {
        Self::Linux
    } else {
        Self::Bsd
    };
}

/// Whether the error `code` of `system` says that this socket, used this way, can never work:
/// - no permission: `EPERM` (a firewall on this machine), `EACCES`;
/// - an address of the wrong kind: `EINVAL`, `EDESTADDRREQ`, `EPROTONOSUPPORT`, `EOPNOTSUPP`,
///   `EPFNOSUPPORT`, `EAFNOSUPPORT`;
/// - no usable socket or memory: `EBADF`, `EFAULT`, `EPIPE`, `ENOTSOCK`, `ENOTCONN`, `ESHUTDOWN`,
///   `WSANOTINITIALISED`.
///
/// Everything else may pass: a peer asleep, a cable pulled, an address lost for a moment, a full
/// queue, a datagram too long. An error without a code is the standard library's own refusal of
/// the arguments, and final.
fn is_final(system: System, code: Option<i32>) -> bool {
    let Some(code) = code else {
        return true;
    };
    match system {
        System::Linux => matches!(
            code,
            1 | 9 | 13 | 14 | 22 | 32 | 88 | 89 | 93 | 95 | 96 | 97 | 107 | 108
        ),
        System::Bsd => matches!(
            code,
            1 | 9 | 13 | 14 | 22 | 32 | 38 | 39 | 43 | 45 | 46 | 47 | 57 | 58 | 102
        ),
        System::Windows => matches!(
            code,
            10009
                | 10013
                | 10014
                | 10022
                | 10038
                | 10039
                | 10043
                | 10045
                | 10046
                | 10047
                | 10057
                | 10058
                | 10093
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_datagram_ends_no_match_and_a_useless_socket_does() {
        // In this order: would block, message too long, address not available, network down,
        // network unreachable, reset by the network, connection reset, no buffer space,
        // connection refused, host down, host unreachable.
        let passing = [
            (
                System::Linux,
                [11, 90, 99, 100, 101, 102, 104, 105, 111, 112, 113],
            ),
            (System::Bsd, [35, 40, 49, 50, 51, 52, 54, 55, 61, 64, 65]),
            (
                System::Windows,
                [
                    10035, 10040, 10049, 10050, 10051, 10052, 10054, 10055, 10061, 10064, 10065,
                ],
            ),
        ];
        for (system, codes) in passing {
            for code in codes {
                assert!(!is_final(system, Some(code)), "{system:?} {code}");
            }
        }
        // No permission, bad socket, invalid argument, not a socket, address family.
        let last = [
            (System::Linux, [13, 9, 22, 88, 97]),
            (System::Bsd, [13, 9, 22, 38, 47]),
            (System::Windows, [10013, 10009, 10022, 10038, 10047]),
        ];
        for (system, codes) in last {
            for code in codes {
                assert!(is_final(system, Some(code)), "{system:?} {code}");
            }
        }
        assert!(is_final(System::HERE, None));
    }
}
