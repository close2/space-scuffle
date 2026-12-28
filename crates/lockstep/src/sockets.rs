//! The open ends of a [`UdpLink`](crate::UdpLink): a port in IPv4, in IPv6, or in both.
//!
//! # Responsibility
//! [`Sockets`] opens a port, reads from whichever family has something, and sends over the one the
//! other address belongs to. It also knows which errors of a socket are final ([`is_final`]).
//!
//! # Why two sockets
//! One socket could serve both families, but systems disagree about it: Windows makes an IPv6 socket
//! IPv6-only unless told otherwise, an IPv4 sender would appear as `::ffff:a.b.c.d`, and a port that
//! another program has in one family only is refused by some systems and shared by others. Two
//! sockets, each of one family, behave alike everywhere, and each says for itself whether its port
//! is free. The standard library cannot make an IPv6 socket IPv6-only, which Linux and macOS need
//! before they open the same port in IPv4, so that one call is `socket2`'s.
//!
//! # Invariants
//! - `[::]:port` stands for the port in both families ([`half`]). Every other address is itself.
//! - A computer without IPv6 opens the IPv4 half alone. A port that another program has, or that the
//!   system withholds, is an error in either family: no port is half open without a word.
//! - An address leaves here in one form ([`settled`]), so that equal ones compare equal.

use socket2::{Domain, Socket, Type};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV6, UdpSocket};

/// Most tries to find a port that is free in both families, when the system chooses it.
const PORT_TRIES: usize = 16;

/// The one form of `address`: an IPv4 address inside an IPv6 one is itself, and only a link-local
/// address keeps the number of its interface.
pub(crate) fn settled(address: SocketAddr) -> SocketAddr {
    match (address.ip().to_canonical(), address) {
        (IpAddr::V6(ip), SocketAddr::V6(given)) => {
            let scope = if ip.is_unicast_link_local() {
                given.scope_id()
            } else {
                0
            };
            SocketAddrV6::new(ip, given.port(), 0, scope).into()
        }
        (ip, _) => SocketAddr::new(ip, address.port()),
    }
}

/// Whether `address` stands for its port in both families.
fn is_both(address: SocketAddr) -> bool {
    address.is_ipv6() && address.ip().is_unspecified()
}

/// The part of `address` in one family, which is all of it unless it stands for both.
fn half(address: SocketAddr, in_ipv6: bool) -> SocketAddr {
    if is_both(address) && !in_ipv6 {
        return (Ipv4Addr::UNSPECIFIED, address.port()).into();
    }
    address
}

/// Opens `address` in its own family alone.
fn open_one(address: SocketAddr) -> io::Result<UdpSocket> {
    let socket = if address.is_ipv6() {
        let socket = Socket::new(Domain::IPV6, Type::DGRAM, None)?;
        socket.set_only_v6(true)?;
        socket.bind(&address.into())?;
        socket.into()
    } else {
        UdpSocket::bind(address)?
    };
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// A UDP port of this computer, open in one family or both. No call blocks.
#[derive(Debug, Default)]
pub(crate) struct Sockets {
    v4: Option<UdpSocket>,
    v6: Option<UdpSocket>,
    /// Whether IPv6 was read last. They take turns, so a flood in one does not silence the other.
    read_v6: bool,
}

impl Sockets {
    /// Opens `address`, in both families if it stands for both.
    pub(crate) fn open(address: SocketAddr) -> io::Result<Self> {
        if !is_both(address) {
            return Self::open_towards(address, address);
        }
        let mut tries = PORT_TRIES;
        loop {
            let mut sockets = Self::default();
            tries -= 1;
            match sockets.open_rest(address) {
                Err(error)
                    if error.kind() == ErrorKind::AddrInUse && address.port() == 0 && tries > 0 => {
                }
                result => return result.map(|()| sockets),
            }
        }
    }

    /// Opens the half of `own` that speaks to `peer`. An `own` of the other family has none, which is
    /// [`ErrorKind::AddrNotAvailable`].
    pub(crate) fn open_towards(own: SocketAddr, peer: SocketAddr) -> io::Result<Self> {
        let own = half(own, peer.is_ipv6());
        if own.is_ipv6() != peer.is_ipv6() {
            return Err(ErrorKind::AddrNotAvailable.into());
        }
        let socket = open_one(own)?;
        let mut sockets = Self::default();
        if socket.local_addr()?.is_ipv6() {
            sockets.v6 = Some(socket);
        } else {
            sockets.v4 = Some(socket);
        }
        Ok(sockets)
    }

    /// Opens what is still closed of `address`, if that stands for both families.
    pub(crate) fn open_rest(&mut self, mut address: SocketAddr) -> io::Result<()> {
        if !is_both(address) {
            return Ok(());
        }
        if self.v4.is_none() {
            self.v4 = Some(open_one(half(address, false))?);
        }
        if address.port() == 0 {
            address.set_port(self.local_address()?.port());
        }
        if self.v6.is_none() {
            self.v6 = match open_one(address) {
                Ok(socket) => Some(socket),
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::AddrInUse | ErrorKind::PermissionDenied
                    ) =>
                {
                    return Err(error)
                }
                // This computer has no IPv6.
                Err(_) => None,
            };
        }
        Ok(())
    }

    /// Takes over the sockets of `other` in a family that has none here.
    pub(crate) fn absorb(&mut self, other: Self) {
        self.v4 = self.v4.take().or(other.v4);
        self.v6 = self.v6.take().or(other.v6);
    }

    fn of(&self, in_ipv6: bool) -> Option<&UdpSocket> {
        if in_ipv6 {
            self.v6.as_ref()
        } else {
            self.v4.as_ref()
        }
    }

    /// Whether a port is open here in one family.
    pub(crate) const fn has_family(&self, in_ipv6: bool) -> bool {
        if in_ipv6 {
            self.v6.is_some()
        } else {
            self.v4.is_some()
        }
    }

    /// The local address in one family: `[::]` for IPv6 also where only that is open.
    pub(crate) fn address_in(&self, in_ipv6: bool) -> Option<SocketAddr> {
        self.of(in_ipv6)?.local_addr().ok()
    }

    /// The local address, `[::]` with the port if that is open in both families.
    pub(crate) fn local_address(&self) -> io::Result<SocketAddr> {
        let socket = self.v6.as_ref().or(self.v4.as_ref());
        socket.ok_or(ErrorKind::NotConnected)?.local_addr()
    }

    /// Whether the half of `own` in one family is open here.
    pub(crate) fn has_half(&self, own: SocketAddr, in_ipv6: bool) -> bool {
        self.of(in_ipv6)
            .and_then(|socket| socket.local_addr().ok())
            .is_some_and(|address| address == half(own, in_ipv6))
    }

    /// Reads one datagram, and where it came from. [`ErrorKind::WouldBlock`] if there is none.
    pub(crate) fn receive(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        for _ in 0..2 {
            self.read_v6 = !self.read_v6;
            let Some(socket) = self.of(self.read_v6) else {
                continue;
            };
            match socket.recv_from(buffer) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                result => return result.map(|(length, sender)| (length, settled(sender))),
            }
        }
        Err(ErrorKind::WouldBlock.into())
    }

    /// Sends one datagram. One that the system cannot take now is lost like any other, and so is
    /// one to a family that is not open here.
    pub(crate) fn send(&self, datagram: &[u8], address: SocketAddr) -> io::Result<()> {
        let Some(socket) = self.of(address.is_ipv6()) else {
            return Ok(());
        };
        match socket.send_to(datagram, address) {
            Err(error) if is_final(System::HERE, error.raw_os_error()) => Err(error),
            _ => Ok(()),
        }
    }
}

/// A family of operating systems with the same numbers for the errors of a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum System {
    Linux,
    /// macOS, and the BSDs it has its numbers from.
    Bsd,
    Windows,
}

impl System {
    /// The system this is built for.
    pub(crate) const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(any(target_os = "linux", target_os = "android")) {
        Self::Linux
    } else {
        Self::Bsd
    };
}

/// Whether the error `code` of `system` says that this socket, used this way, can never work:
/// - no permission: `EPERM` (a firewall on this machine), `EACCES`, which may be missing only for
///   a moment ([`is_barred`]);
/// - an address of the wrong kind: `EINVAL`, `EDESTADDRREQ`, `EPROTONOSUPPORT`, `EOPNOTSUPP`,
///   `EPFNOSUPPORT`, `EAFNOSUPPORT`;
/// - no usable socket or memory: `EBADF`, `EFAULT`, `EPIPE`, `ENOTSOCK`, `ENOTCONN`, `ESHUTDOWN`,
///   `WSANOTINITIALISED`.
///
/// Everything else may pass: a peer asleep, a cable pulled, an address lost for a moment, a full
/// queue, a datagram too long. An error without a code is the standard library's own refusal of
/// the arguments, and final.
pub(crate) fn is_final(system: System, code: Option<i32>) -> bool {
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

/// Whether `error` says that this computer does not let the program send: a firewall, a VPN that lets
/// nothing past it, or an address that takes a special right. A firewall says so for as long as it
/// loads its rules, too.
pub(crate) fn is_barred(error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_one_form() -> Result<(), std::net::AddrParseError> {
        for (given, form) in [
            ("192.168.1.20:7250", "192.168.1.20:7250"),
            ("[::ffff:192.168.1.20]:7250", "192.168.1.20:7250"),
            ("[2001:db8::1%3]:7250", "[2001:db8::1]:7250"),
            ("[fe80::1%3]:7250", "[fe80::1%3]:7250"),
        ] {
            assert_eq!(settled(given.parse()?), form.parse()?, "{given}");
        }
        let labelled = SocketAddrV6::new("2001:db8::1".parse()?, 7250, 9, 0);
        assert_eq!(settled(labelled.into()), "[2001:db8::1]:7250".parse()?);
        Ok(())
    }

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
        let barred = if cfg!(windows) { 10013 } else { 13 };
        assert!(is_barred(&io::Error::from_raw_os_error(barred)));
    }
}
